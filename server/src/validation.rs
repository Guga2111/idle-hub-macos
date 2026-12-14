use std::fmt;
use std::net::IpAddr;

use url::Url;

/// Comprimento mínimo alinhado às diretrizes NIST SP 800-63B (mínimo >= 8; adotamos 12
/// caracteres para contas protegidas apenas por senha e código de recuperação, sem regras
/// arbitrárias de composição).
pub const MIN_PASSWORD_CHARS: usize = 12;

/// Comprimento máximo suportado sem truncamento silencioso (NIST SP 800-63B exige >= 64).
pub const MAX_PASSWORD_CHARS: usize = 128;

pub const MAX_EMAIL_CHARS: usize = 254;
const MAX_EMAIL_LOCAL_CHARS: usize = 64;
const MAX_DOMAIN_LABEL_CHARS: usize = 63;
pub const MAX_DEVICE_NAME_CHARS: usize = 80;
pub const MIN_PKCE_VERIFIER_CHARS: usize = 43;
pub const MAX_PKCE_VERIFIER_CHARS: usize = 128;
pub const PKCE_S256_CHALLENGE_CHARS: usize = 43;
pub const MIN_LINK_STATE_CHARS: usize = 16;
pub const MAX_LINK_STATE_CHARS: usize = 128;

/// Lista compacta de senhas comuns, sequenciais ou óbvias de contexto para cumprir a
/// recomendação do NIST SP 800-63B de rejeitar segredos previsíveis/comprometidos.
const BLOCKED_PASSWORDS: &[&str] = &[
    "123456789012",
    "1234567890123",
    "12345678901234",
    "123456789012345",
    "1234567890123456",
    "012345678901",
    "0123456789012",
    "987654321098",
    "password1234",
    "password12345",
    "password123456",
    "passwordpassword",
    "qwertyuiopas",
    "qwertyuiop12",
    "qwerty123456",
    "asdfghjklzxc",
    "administrador",
    "administrator",
    "senhasecreta",
    "senhadousuario",
    "minhasenha12",
    "minhasenha123",
    "idlehubmacos",
    "idlehub12345",
    "idlehubsenha",
    "idlehubpassword",
    "letmein12345",
    "welcome12345",
    "changeme1234",
    "iloveyou1234",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidationError {
    InvalidEmail(&'static str),
    InvalidPassword(&'static str),
    PasswordConfirmationMismatch,
    InvalidRecoveryCode(&'static str),
    InvalidDeviceLink(&'static str),
}

impl ValidationError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidEmail(_) => "invalid_email",
            Self::InvalidPassword(_) => "invalid_password",
            Self::PasswordConfirmationMismatch => "password_mismatch",
            Self::InvalidRecoveryCode(_) => "invalid_recovery_code_format",
            Self::InvalidDeviceLink(_) => "invalid_device_link_request",
        }
    }

    pub fn message(&self) -> &'static str {
        match self {
            Self::InvalidEmail(msg) => msg,
            Self::InvalidPassword(msg) => msg,
            Self::PasswordConfirmationMismatch => "A confirmação de senha não confere.",
            Self::InvalidRecoveryCode(msg) => msg,
            Self::InvalidDeviceLink(msg) => msg,
        }
    }
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for ValidationError {}

/// Normaliza o e-mail (trim + lowercase) e valida sua estrutura como identificador de conta.
/// Nenhum e-mail é enviado nem confirmado.
pub fn normalize_and_validate_email(raw: &str) -> Result<String, ValidationError> {
    if raw.chars().any(|c| c.is_control()) {
        return Err(ValidationError::InvalidEmail(
            "O e-mail não pode conter caracteres de controle ou quebras de linha.",
        ));
    }
    let normalized = raw.trim().to_lowercase();
    if normalized.is_empty() {
        return Err(ValidationError::InvalidEmail("Informe um e-mail."));
    }
    if normalized.chars().count() > MAX_EMAIL_CHARS {
        return Err(ValidationError::InvalidEmail(
            "O e-mail excede o limite máximo de 254 caracteres.",
        ));
    }
    if normalized.chars().any(|c| c.is_whitespace()) {
        return Err(ValidationError::InvalidEmail(
            "O e-mail não pode conter espaços.",
        ));
    }

    let mut parts = normalized.split('@');
    let local = parts.next().unwrap_or("");
    let domain = parts.next().unwrap_or("");
    if parts.next().is_some() || local.is_empty() || domain.is_empty() {
        return Err(ValidationError::InvalidEmail(
            "Informe um e-mail válido (ex.: nome@exemplo.com).",
        ));
    }

    if local.chars().count() > MAX_EMAIL_LOCAL_CHARS
        || local.starts_with('.')
        || local.ends_with('.')
        || local.contains("..")
    {
        return Err(ValidationError::InvalidEmail(
            "Informe um e-mail válido (parte local inválida).",
        ));
    }

    if !local.bytes().all(is_valid_local_byte) {
        return Err(ValidationError::InvalidEmail(
            "O e-mail contém caracteres inválidos antes do @.",
        ));
    }

    if !is_valid_domain(domain) {
        return Err(ValidationError::InvalidEmail(
            "Informe um e-mail com domínio válido (ex.: nome@exemplo.com).",
        ));
    }

    Ok(normalized)
}

fn is_valid_local_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+' | b'%')
}

fn is_valid_domain(domain: &str) -> bool {
    if domain.starts_with('.') || domain.ends_with('.') || domain.contains("..") {
        return false;
    }
    let labels: Vec<&str> = domain.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    for label in &labels {
        if label.is_empty()
            || label.len() > MAX_DOMAIN_LABEL_CHARS
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return false;
        }
    }
    let tld = labels.last().copied().unwrap_or("");
    tld.len() >= 2 && tld.bytes().all(|b| b.is_ascii_alphabetic())
}

/// Valida a senha seguindo as diretrizes NIST SP 800-63B:
/// - Comprimento mínimo de 12 caracteres (aceita espaços, Unicode e frases longas).
/// - Sem regras arbitrárias de composição (não exige maiúsculas, números ou símbolos).
/// - Comprimento máximo de 128 caracteres sem truncamento silencioso.
/// - Rejeita caracteres de controle, senhas triviais repetitivas, senhas comuns conhecidas
///   e senhas iguais ao identificador de e-mail ou ao nome do serviço.
pub fn validate_password_nist(
    password: &str,
    normalized_email: &str,
) -> Result<(), ValidationError> {
    if password.chars().any(|c| c.is_control()) {
        return Err(ValidationError::InvalidPassword(
            "A senha não pode conter caracteres de controle ou quebras de linha.",
        ));
    }

    let char_count = password.chars().count();
    if char_count < MIN_PASSWORD_CHARS {
        return Err(ValidationError::InvalidPassword(
            "A senha deve ter pelo menos 12 caracteres (frases com espaços são aceitas).",
        ));
    }
    if char_count > MAX_PASSWORD_CHARS {
        return Err(ValidationError::InvalidPassword(
            "A senha deve ter no máximo 128 caracteres.",
        ));
    }

    // Rejeita senhas formadas apenas por espaços ou repetição de um único caractere.
    if password.chars().all(|c| c.is_whitespace()) {
        return Err(ValidationError::InvalidPassword(
            "A senha não pode conter apenas espaços.",
        ));
    }
    if let Some(first) = password.chars().next() {
        if password.chars().all(|c| c == first) {
            return Err(ValidationError::InvalidPassword(
                "Escolha uma senha menos previsível (evite repetir um único caractere).",
            ));
        }
    }

    let folded_compact: String = password
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-' && *c != '_')
        .flat_map(|c| c.to_lowercase())
        .collect();

    if BLOCKED_PASSWORDS.contains(&folded_compact.as_str()) {
        return Err(ValidationError::InvalidPassword(
            "Esta senha é muito comum ou previsível. Escolha uma frase ou senha mais forte.",
        ));
    }

    let email_compact: String = normalized_email
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if !email_compact.is_empty() && folded_compact == email_compact {
        return Err(ValidationError::InvalidPassword(
            "A senha não pode ser igual ao seu e-mail.",
        ));
    }
    if let Some((local, _)) = normalized_email.split_once('@') {
        if local.len() >= 4 && folded_compact == local {
            return Err(ValidationError::InvalidPassword(
                "A senha não pode ser igual ao identificador do seu e-mail.",
            ));
        }
    }

    Ok(())
}

pub fn validate_password_confirmation(
    password: &str,
    confirmation: &str,
) -> Result<(), ValidationError> {
    if password != confirmation {
        return Err(ValidationError::PasswordConfirmationMismatch);
    }
    Ok(())
}

pub fn validate_pkce_method(raw: &str) -> Result<(), ValidationError> {
    if raw != "S256" {
        return Err(ValidationError::InvalidDeviceLink(
            "Método PKCE não suportado; utilize S256.",
        ));
    }
    Ok(())
}

pub fn validate_pkce_challenge(raw: &str) -> Result<String, ValidationError> {
    if raw.len() != PKCE_S256_CHALLENGE_CHARS
        || !raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(ValidationError::InvalidDeviceLink(
            "Desafio PKCE (code_challenge) inválido.",
        ));
    }
    Ok(raw.to_string())
}

pub fn validate_pkce_verifier(raw: &str) -> Result<String, ValidationError> {
    if !(MIN_PKCE_VERIFIER_CHARS..=MAX_PKCE_VERIFIER_CHARS).contains(&raw.len())
        || !raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'))
    {
        return Err(ValidationError::InvalidDeviceLink(
            "Verificador PKCE (code_verifier) inválido.",
        ));
    }
    Ok(raw.to_string())
}

pub fn validate_link_state(raw: &str) -> Result<String, ValidationError> {
    if !(MIN_LINK_STATE_CHARS..=MAX_LINK_STATE_CHARS).contains(&raw.len())
        || !raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(ValidationError::InvalidDeviceLink(
            "Parâmetro state da tentativa de vínculo inválido.",
        ));
    }
    Ok(raw.to_string())
}

pub fn validate_device_auth_code(raw: &str) -> Result<String, ValidationError> {
    if !(32..=128).contains(&raw.len())
        || !raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(ValidationError::InvalidDeviceLink(
            "Código de autorização de dispositivo inválido.",
        ));
    }
    Ok(raw.to_string())
}

/// Valida o `redirect_uri` loopback conforme RFC 8252 §7.3 (Native Apps):
/// aceita exclusivamente `http://127.0.0.1:<porta>/callback` ou `http://[::1]:<porta>/callback`
/// com porta não privilegiada (`>= 1024`), sem credenciais, query ou fragmento.
pub fn validate_loopback_redirect_uri(raw: &str) -> Result<String, ValidationError> {
    if raw.chars().any(|c| c.is_control()) {
        return Err(ValidationError::InvalidDeviceLink(
            "URL de retorno loopback inválida.",
        ));
    }
    let parsed = Url::parse(raw.trim())
        .map_err(|_| ValidationError::InvalidDeviceLink("URL de retorno loopback malformada."))?;

    if parsed.scheme() != "http" {
        return Err(ValidationError::InvalidDeviceLink(
            "A URL de retorno do app deve usar http:// em endereço loopback local.",
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(ValidationError::InvalidDeviceLink(
            "A URL de retorno não pode conter credenciais.",
        ));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(ValidationError::InvalidDeviceLink(
            "A URL de retorno não pode conter parâmetros query ou fragmento.",
        ));
    }

    let host_str = parsed.host_str().unwrap_or("");
    let ip_str = host_str
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host_str);
    let Ok(ip) = ip_str.parse::<IpAddr>() else {
        return Err(ValidationError::InvalidDeviceLink(
            "A URL de retorno deve apontar exclusivamente para 127.0.0.1 ou [::1].",
        ));
    };
    if !ip.is_loopback() {
        return Err(ValidationError::InvalidDeviceLink(
            "A URL de retorno deve apontar exclusivamente para endereço loopback local.",
        ));
    }

    let Some(port) = parsed.port() else {
        return Err(ValidationError::InvalidDeviceLink(
            "A URL de retorno loopback precisa informar uma porta explícita.",
        ));
    };
    if port < 1024 {
        return Err(ValidationError::InvalidDeviceLink(
            "A porta de retorno loopback deve ser >= 1024.",
        ));
    }

    if parsed.path() != "/callback" {
        return Err(ValidationError::InvalidDeviceLink(
            "O caminho da URL de retorno loopback deve ser /callback.",
        ));
    }

    let canonical = match ip {
        IpAddr::V4(v4) => format!("http://{v4}:{port}/callback"),
        IpAddr::V6(v6) => format!("http://[{v6}]:{port}/callback"),
    };
    Ok(canonical)
}

pub fn sanitize_device_name(raw: Option<&str>) -> String {
    let cleaned = raw
        .map(|s| {
            s.trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(MAX_DEVICE_NAME_CHARS)
                .collect::<String>()
        })
        .unwrap_or_default();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "Mac".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Valida um parâmetro `next` para redirecionamento pós-login/cadastro, permitindo
/// exclusivamente o caminho interno `/vincular?...` sem risco de Open Redirect.
pub fn validate_safe_next_path(raw: Option<&str>) -> Option<String> {
    let candidate = raw?.trim();
    if candidate.is_empty() || candidate.len() > 512 {
        return None;
    }
    if !candidate.starts_with("/vincular?") {
        return None;
    }
    if candidate.starts_with("//") || candidate.contains('\\') || candidate.contains("..") {
        return None;
    }
    if !candidate.bytes().all(|b| {
        b.is_ascii_alphanumeric()
            || matches!(b, b'/' | b'?' | b'&' | b'=' | b'-' | b'_' | b'%' | b'.')
    }) {
        return None;
    }
    Some(candidate.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_email_trim_and_lowercase() {
        let email = normalize_and_validate_email("  Alice.Test+hub@Example.COM  ").unwrap();
        assert_eq!(email, "alice.test+hub@example.com");
    }

    #[test]
    fn rejects_invalid_emails() {
        for invalid in [
            "",
            "   ",
            "sem-arroba.com",
            "a@b",
            "@example.com",
            "user@.com",
            "user@example.",
            "user@exam..ple.com",
            "user name@example.com",
            "user@example.c",
            "user@sub@example.com",
            "user@example.com\n",
        ] {
            assert!(
                normalize_and_validate_email(invalid).is_err(),
                "esperava rejeição para '{invalid}'"
            );
        }
    }

    #[test]
    fn accepts_nist_passphrases_without_composition_rules() {
        // Apenas minúsculas e espaços, sem números, maiúsculas ou símbolos
        assert!(validate_password_nist("cafe com leite", "alice@example.com").is_ok());
        // Unicode com acentuação e espaços
        assert!(validate_password_nist("pão de queijo quentinho", "alice@example.com").is_ok());
        // Exatamente 12 caracteres
        assert!(validate_password_nist("sol na praia", "alice@example.com").is_ok());
        // Exatamente 128 caracteres
        let max_len = "ab".repeat(64);
        assert_eq!(max_len.chars().count(), 128);
        assert!(validate_password_nist(&max_len, "alice@example.com").is_ok());
    }

    #[test]
    fn enforces_nist_length_and_blocklist_without_truncation() {
        // 11 caracteres -> rejeitada
        assert!(validate_password_nist("onze letras", "alice@example.com").is_err());
        // 129 caracteres -> rejeitada (nunca trunca silenciosamente)
        let too_long = format!("{}a", "ab".repeat(64));
        assert_eq!(too_long.chars().count(), 129);
        assert!(validate_password_nist(&too_long, "alice@example.com").is_err());
        // Repetitiva
        assert!(validate_password_nist("aaaaaaaaaaaa", "alice@example.com").is_err());
        // Apenas espaços
        assert!(validate_password_nist("            ", "alice@example.com").is_err());
        // Comum / sequencial
        assert!(validate_password_nist("123456789012", "alice@example.com").is_err());
        assert!(validate_password_nist("idle hub macos", "alice@example.com").is_err());
        // Igual ao e-mail ou parte local
        assert!(validate_password_nist("alice@example.com", "alice@example.com").is_err());
        assert!(validate_password_nist("usuario.longo", "usuario.longo@example.com").is_err());
        // Caractere de controle
        assert!(validate_password_nist("minha senha\nvalida", "alice@example.com").is_err());
    }

    #[test]
    fn validates_loopback_redirect_uri_strictly() {
        assert_eq!(
            validate_loopback_redirect_uri("http://127.0.0.1:49152/callback").unwrap(),
            "http://127.0.0.1:49152/callback"
        );
        assert_eq!(
            validate_loopback_redirect_uri("http://[::1]:55123/callback").unwrap(),
            "http://[::1]:55123/callback"
        );

        for bad in [
            "https://127.0.0.1:49152/callback",
            "http://evil.example:49152/callback",
            "http://localhost:49152/callback",
            "http://127.0.0.1:80/callback",
            "http://127.0.0.1/callback",
            "http://127.0.0.1:49152/outro",
            "http://127.0.0.1:49152/callback?foo=bar",
            "http://127.0.0.1:49152/callback#frag",
            "http://user:pass@127.0.0.1:49152/callback",
            "javascript:alert(1)",
        ] {
            assert!(
                validate_loopback_redirect_uri(bad).is_err(),
                "esperava rejeição para '{bad}'"
            );
        }
    }

    #[test]
    fn validates_safe_next_path_preventing_open_redirect() {
        let valid = "/vincular?request_id=550e8400-e29b-41d4-a716-446655440000&state=abc_123-XYZ";
        assert_eq!(validate_safe_next_path(Some(valid)).as_deref(), Some(valid));

        for bad in [
            "https://evil.example",
            "//evil.example/vincular?a=1",
            "/vincular\\@evil.example",
            "/conta",
            "/vincular?x=1\r\nSet-Cookie: a=b",
            "/vincular?x=../../etc",
        ] {
            assert!(
                validate_safe_next_path(Some(bad)).is_none(),
                "esperava bloqueio para next='{bad}'"
            );
        }
    }
}
