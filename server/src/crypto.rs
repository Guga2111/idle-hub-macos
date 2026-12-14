use std::fmt;

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use rand::rngs::OsRng;
use rand::RngCore;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::config::CryptoConfig;
use crate::validation::ValidationError;

const CROCKFORD_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
pub const RECOVERY_CODE_RAW_LEN: usize = 24; // 24 * 5 bits = 120 bits de entropia
const RECOVERY_CODE_GROUP_LEN: usize = 4;
const RECOVERY_DOMAIN_PREFIX: &str = "idle-hub:recovery:v1:";
const SESSION_DOMAIN_PREFIX: &str = "idle-hub:session:v1:";
const DEVICE_AUTH_CODE_DOMAIN_PREFIX: &str = "idle-hub:device-code:v1:";
const DEVICE_TOKEN_DOMAIN_PREFIX: &str = "idle-hub:device-token:v1:";
pub const DEVICE_TOKEN_PREFIX: &str = "ihd_";
const BASE64URL_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

#[derive(Debug, Clone)]
pub struct CryptoError(String);

impl fmt::Display for CryptoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CryptoError {}

#[derive(Debug, Clone)]
pub struct CryptoService {
    params: Params,
    dummy_argon2_hash: String,
}

impl CryptoService {
    pub fn new(config: &CryptoConfig) -> Result<Self, CryptoError> {
        let params = config.argon2_params().map_err(CryptoError)?;
        let dummy_argon2_hash = hash_secret_with_params("idle-hub-dummy-timing-secret", &params)?;
        Ok(Self {
            params,
            dummy_argon2_hash,
        })
    }

    pub async fn hash_password(&self, password: String) -> Result<String, CryptoError> {
        let params = self.params.clone();
        tokio::task::spawn_blocking(move || hash_secret_with_params(&password, &params))
            .await
            .map_err(|err| CryptoError(format!("falha ao executar tarefa de hash: {err}")))?
    }

    pub async fn verify_password(
        &self,
        password: String,
        stored_hash: String,
    ) -> Result<bool, CryptoError> {
        tokio::task::spawn_blocking(move || verify_secret(&password, &stored_hash))
            .await
            .map_err(|err| CryptoError(format!("falha ao verificar hash: {err}")))?
    }

    /// Executa verificação Argon2id contra um hash dummy quando o usuário ou código não existe,
    /// reduzindo diferença de tempo de resposta contra enumeração de contas.
    pub async fn verify_dummy(&self, candidate: String) -> Result<(), CryptoError> {
        let dummy = self.dummy_argon2_hash.clone();
        let _ = tokio::task::spawn_blocking(move || verify_secret(&candidate, &dummy))
            .await
            .map_err(|err| CryptoError(format!("falha ao verificar hash dummy: {err}")))?;
        Ok(())
    }

    pub async fn hash_recovery_code(&self, canonical_code: String) -> Result<String, CryptoError> {
        let params = self.params.clone();
        tokio::task::spawn_blocking(move || {
            let input = format!("{RECOVERY_DOMAIN_PREFIX}{canonical_code}");
            hash_secret_with_params(&input, &params)
        })
        .await
        .map_err(|err| {
            CryptoError(format!(
                "falha ao executar hash de código de recuperação: {err}"
            ))
        })?
    }

    pub async fn verify_recovery_code(
        &self,
        canonical_code: String,
        stored_hash: String,
    ) -> Result<bool, CryptoError> {
        tokio::task::spawn_blocking(move || {
            let input = format!("{RECOVERY_DOMAIN_PREFIX}{canonical_code}");
            verify_secret(&input, &stored_hash)
        })
        .await
        .map_err(|err| CryptoError(format!("falha ao verificar código de recuperação: {err}")))?
    }
}

fn hash_secret_with_params(secret: &str, params: &Params) -> Result<String, CryptoError> {
    let salt = SaltString::generate(&mut OsRng);
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params.clone());
    argon2
        .hash_password(secret.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|err| CryptoError(format!("erro ao gerar hash Argon2id: {err}")))
}

fn verify_secret(secret: &str, stored_hash: &str) -> Result<bool, CryptoError> {
    let parsed = PasswordHash::new(stored_hash)
        .map_err(|err| CryptoError(format!("hash Argon2id armazenado inválido: {err}")))?;
    Ok(Argon2::default()
        .verify_password(secret.as_bytes(), &parsed)
        .is_ok())
}

/// Gera um par `(exibicao_formatada, canonico)` para código de recuperação de uso único
/// com 120 bits de entropia em Crockford Base32 (ex.: `XXXX-XXXX-XXXX-XXXX-XXXX-XXXX`).
pub fn generate_recovery_code() -> (String, String) {
    let mut random_bytes = [0u8; RECOVERY_CODE_RAW_LEN];
    OsRng.fill_bytes(&mut random_bytes);

    let mut canonical = String::with_capacity(RECOVERY_CODE_RAW_LEN);
    for byte in random_bytes {
        // 256 é múltiplo exato de 32, portanto `byte & 0x1F` é uniforme sem viés de módulo.
        let idx = (byte & 0x1F) as usize;
        canonical.push(CROCKFORD_ALPHABET[idx] as char);
    }

    let display = format_recovery_code(&canonical);
    (display, canonical)
}

pub fn format_recovery_code(canonical: &str) -> String {
    let mut formatted = String::with_capacity(canonical.len() + canonical.len() / 4);
    for (idx, ch) in canonical.chars().enumerate() {
        if idx > 0 && idx % RECOVERY_CODE_GROUP_LEN == 0 {
            formatted.push('-');
        }
        formatted.push(ch);
    }
    formatted
}

/// Normaliza o código de recuperação digitado pelo usuário:
/// remove espaços e hífens, converte para maiúsculas e aplica equivalências Crockford
/// (`I`/`L` -> `1`, `O` -> `0`).
pub fn canonicalize_recovery_code(raw: &str) -> Result<String, ValidationError> {
    let mut canonical = String::with_capacity(RECOVERY_CODE_RAW_LEN);
    for ch in raw.chars() {
        if ch.is_whitespace() || ch == '-' {
            continue;
        }
        if !ch.is_ascii_alphanumeric() {
            return Err(ValidationError::InvalidRecoveryCode(
                "Formato de código de recuperação inválido.",
            ));
        }
        let mapped = match ch.to_ascii_uppercase() {
            'I' | 'L' => '1',
            'O' => '0',
            other => other,
        };
        if !CROCKFORD_ALPHABET.contains(&(mapped as u8)) {
            return Err(ValidationError::InvalidRecoveryCode(
                "Formato de código de recuperação inválido.",
            ));
        }
        canonical.push(mapped);
    }

    if canonical.len() != RECOVERY_CODE_RAW_LEN {
        return Err(ValidationError::InvalidRecoveryCode(
            "O código de recuperação deve conter 24 caracteres válidos.",
        ));
    }

    Ok(canonical)
}

/// Gera token opaco de alta entropia (256 bits em hexadecimal) para sessões web ou CSRF.
pub fn generate_opaque_token() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

/// Gera hash SHA-256 com separação de domínio para tokens de sessão de 256 bits.
pub fn hash_session_token(raw_token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(SESSION_DOMAIN_PREFIX.as_bytes());
    hasher.update(raw_token.as_bytes());
    hex::encode(hasher.finalize())
}

/// Gera código de autorização de vínculo de uso único (256 bits em base64url sem padding).
pub fn generate_device_auth_code() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    base64url_encode_no_pad(&bytes)
}

/// Gera hash SHA-256 com separação de domínio para códigos de autorização de dispositivo.
pub fn hash_device_auth_code(raw_code: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(DEVICE_AUTH_CODE_DOMAIN_PREFIX.as_bytes());
    hasher.update(raw_code.as_bytes());
    hex::encode(hasher.finalize())
}

/// Gera credencial opaca de dispositivo macOS (256 bits com prefixo `ihd_`).
pub fn generate_device_token() -> String {
    format!("{DEVICE_TOKEN_PREFIX}{}", generate_opaque_token())
}

/// Verifica se o formato do token de dispositivo corresponde ao emitido pelo servidor.
pub fn is_valid_device_token_format(raw_token: &str) -> bool {
    let Some(hex_part) = raw_token.strip_prefix(DEVICE_TOKEN_PREFIX) else {
        return false;
    };
    hex_part.len() == 64 && hex_part.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Gera hash SHA-256 com separação de domínio para tokens de dispositivo vinculados.
pub fn hash_device_token(raw_token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(DEVICE_TOKEN_DOMAIN_PREFIX.as_bytes());
    hasher.update(raw_token.as_bytes());
    hex::encode(hasher.finalize())
}

/// Calcula `BASE64URL-ENCODE(SHA256(ASCII(code_verifier)))` sem padding conforme RFC 7636 §4.6.
pub fn compute_pkce_s256_challenge(code_verifier: &str) -> String {
    let digest = Sha256::digest(code_verifier.as_bytes());
    base64url_encode_no_pad(&digest)
}

pub fn base64url_encode_no_pad(input: &[u8]) -> String {
    let mut out = String::with_capacity((input.len() * 4).div_ceil(3));
    let mut idx = 0;
    while idx < input.len() {
        let b0 = input[idx];
        let b1 = if idx + 1 < input.len() {
            input[idx + 1]
        } else {
            0
        };
        let b2 = if idx + 2 < input.len() {
            input[idx + 2]
        } else {
            0
        };

        let triple = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);
        out.push(BASE64URL_ALPHABET[((triple >> 18) & 0x3F) as usize] as char);
        out.push(BASE64URL_ALPHABET[((triple >> 12) & 0x3F) as usize] as char);
        if idx + 1 < input.len() {
            out.push(BASE64URL_ALPHABET[((triple >> 6) & 0x3F) as usize] as char);
        }
        if idx + 2 < input.len() {
            out.push(BASE64URL_ALPHABET[(triple & 0x3F) as usize] as char);
        }
        idx += 3;
    }
    out
}

/// Gera chave anônima SHA-256 para indexação em memória (ex.: rate limiter por e-mail).
pub fn hash_identifier_for_bucket(scope: &str, value: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(scope.as_bytes());
    hasher.update(b":");
    hasher.update(value.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn constant_time_eq(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fast_crypto_for_unit_test() -> CryptoService {
        CryptoService::new(&CryptoConfig {
            argon2_m_cost_kib: 8_192,
            argon2_t_cost: 1,
            argon2_p_cost: 1,
        })
        .unwrap()
    }

    #[tokio::test]
    async fn password_hash_is_argon2id_salted_and_verifiable() {
        let crypto = fast_crypto_for_unit_test();
        let password = "minha frase longa de teste".to_string();
        let hash_a = crypto.hash_password(password.clone()).await.unwrap();
        let hash_b = crypto.hash_password(password.clone()).await.unwrap();

        assert!(hash_a.starts_with("$argon2id$v=19$"));
        assert_ne!(hash_a, hash_b, "cada hash deve usar um salt distinto");
        assert!(!hash_a.contains(&password));
        assert!(crypto
            .verify_password(password.clone(), hash_a.clone())
            .await
            .unwrap());
        assert!(!crypto
            .verify_password("outra frase longa qualquer".to_string(), hash_a)
            .await
            .unwrap());
    }

    #[tokio::test]
    async fn recovery_code_generation_canonicalization_and_argon2_hash() {
        let crypto = fast_crypto_for_unit_test();
        let (display, canonical) = generate_recovery_code();
        assert_eq!(canonical.len(), 24);
        assert_eq!(display.len(), 29); // 24 + 5 hífens
        assert_eq!(canonicalize_recovery_code(&display).unwrap(), canonical);
        assert_eq!(
            canonicalize_recovery_code(&display.to_lowercase().replace('-', " ")).unwrap(),
            canonical
        );

        let hash = crypto.hash_recovery_code(canonical.clone()).await.unwrap();
        assert!(hash.starts_with("$argon2id$v=19$"));
        assert!(!hash.contains(&canonical));
        assert!(!hash.contains(&display));
        assert!(crypto
            .verify_recovery_code(canonical, hash.clone())
            .await
            .unwrap());
        assert!(!crypto
            .verify_recovery_code("000000000000000000000000".to_string(), hash)
            .await
            .unwrap());
    }

    #[test]
    fn crockford_aliases_and_rejections() {
        let parsed = canonicalize_recovery_code("iilo-0123-4567-89ab-cdef-ghjk").unwrap();
        assert_eq!(parsed, "11100123456789ABCDEFGHJK");
        assert!(canonicalize_recovery_code("curto").is_err());
        assert!(canonicalize_recovery_code("UUUU-0123-4567-89AB-CDEF-GHJK").is_err());
        assert!(canonicalize_recovery_code("0123-4567-89AB-CDEF-GHJK-!!!!").is_err());
    }

    #[test]
    fn session_token_hash_is_deterministic_and_distinct_from_raw() {
        let raw = generate_opaque_token();
        assert_eq!(raw.len(), 64);
        let hashed = hash_session_token(&raw);
        assert_eq!(hashed.len(), 64);
        assert_ne!(hashed, raw);
        assert_eq!(hashed, hash_session_token(&raw));
    }

    #[test]
    fn constant_time_equality_works() {
        assert!(constant_time_eq("abc123", "abc123"));
        assert!(!constant_time_eq("abc123", "abc124"));
        assert!(!constant_time_eq("abc123", "abc1234"));
    }

    #[test]
    fn pkce_s256_matches_rfc7636_appendix_b_vector() {
        // Vetor oficial da RFC 7636 Appendix B.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let expected_challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert_eq!(compute_pkce_s256_challenge(verifier), expected_challenge);
    }

    #[test]
    fn device_auth_code_and_token_hashes_are_domain_separated() {
        let code = generate_device_auth_code();
        assert_eq!(code.len(), 43);
        let code_hash = hash_device_auth_code(&code);
        assert_eq!(code_hash.len(), 64);
        assert_ne!(code_hash, code);
        assert_ne!(code_hash, hash_session_token(&code));

        let token = generate_device_token();
        assert!(is_valid_device_token_format(&token));
        assert!(!is_valid_device_token_format("invalid_token"));
        let token_hash = hash_device_token(&token);
        assert_eq!(token_hash.len(), 64);
        assert_ne!(token_hash, token);
        assert_ne!(token_hash, hash_session_token(&token));
    }
}
