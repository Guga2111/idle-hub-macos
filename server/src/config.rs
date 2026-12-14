use std::env;
use std::net::SocketAddr;
use std::time::Duration;

use argon2::Params;

pub const DEFAULT_BIND_ADDR: &str = "127.0.0.1:3000";
pub const DEFAULT_PUBLIC_BASE_URL: &str = "http://127.0.0.1:3000";
pub const DEFAULT_GIT_SHA: &str = "unknown";
pub const DEFAULT_SESSION_TTL_SECS: u64 = 60 * 60 * 24 * 7; // 7 dias
pub const DEFAULT_DEVICE_LINK_REQUEST_TTL_SECS: u64 = 60 * 5; // 5 minutos
pub const DEFAULT_DEVICE_LINK_CODE_TTL_SECS: u64 = 60 * 2; // 2 minutos
pub const DEFAULT_RATE_LIMIT_WINDOW_SECS: u64 = 60 * 15; // 15 minutos
pub const DEFAULT_LOGIN_MAX_PER_EMAIL: u32 = 5;
pub const DEFAULT_LOGIN_MAX_PER_IP: u32 = 15;
pub const DEFAULT_RECOVERY_MAX_PER_EMAIL: u32 = 5;
pub const DEFAULT_RECOVERY_MAX_PER_IP: u32 = 10;
pub const DEFAULT_REGISTER_MAX_PER_IP: u32 = 10;
pub const DEFAULT_DEVICE_LINK_START_MAX_PER_IP: u32 = 20;
pub const DEFAULT_DEVICE_LINK_EXCHANGE_MAX_PER_IP: u32 = 30;
pub const DEFAULT_DEVICE_LINK_EXCHANGE_MAX_PER_REQUEST: u32 = 10;
pub const DEFAULT_MAX_DB_CONNECTIONS: u32 = 20;

// Parâmetros mínimos recomendados pela OWASP para Argon2id.
pub const DEFAULT_ARGON2_M_COST_KIB: u32 = 19_456; // 19 MiB
pub const DEFAULT_ARGON2_T_COST: u32 = 2;
pub const DEFAULT_ARGON2_P_COST: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CryptoConfig {
    pub argon2_m_cost_kib: u32,
    pub argon2_t_cost: u32,
    pub argon2_p_cost: u32,
}

impl Default for CryptoConfig {
    fn default() -> Self {
        Self {
            argon2_m_cost_kib: DEFAULT_ARGON2_M_COST_KIB,
            argon2_t_cost: DEFAULT_ARGON2_T_COST,
            argon2_p_cost: DEFAULT_ARGON2_P_COST,
        }
    }
}

impl CryptoConfig {
    pub fn argon2_params(&self) -> Result<Params, String> {
        Params::new(
            self.argon2_m_cost_kib,
            self.argon2_t_cost,
            self.argon2_p_cost,
            Some(32),
        )
        .map_err(|err| format!("parâmetros Argon2id inválidos: {err}"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RateLimitConfig {
    pub window: Duration,
    pub login_max_per_email: u32,
    pub login_max_per_ip: u32,
    pub recovery_max_per_email: u32,
    pub recovery_max_per_ip: u32,
    pub register_max_per_ip: u32,
    pub device_link_start_max_per_ip: u32,
    pub device_link_exchange_max_per_ip: u32,
    pub device_link_exchange_max_per_request: u32,
}

impl Default for RateLimitConfig {
    fn default() -> Self {
        Self {
            window: Duration::from_secs(DEFAULT_RATE_LIMIT_WINDOW_SECS),
            login_max_per_email: DEFAULT_LOGIN_MAX_PER_EMAIL,
            login_max_per_ip: DEFAULT_LOGIN_MAX_PER_IP,
            recovery_max_per_email: DEFAULT_RECOVERY_MAX_PER_EMAIL,
            recovery_max_per_ip: DEFAULT_RECOVERY_MAX_PER_IP,
            register_max_per_ip: DEFAULT_REGISTER_MAX_PER_IP,
            device_link_start_max_per_ip: DEFAULT_DEVICE_LINK_START_MAX_PER_IP,
            device_link_exchange_max_per_ip: DEFAULT_DEVICE_LINK_EXCHANGE_MAX_PER_IP,
            device_link_exchange_max_per_request: DEFAULT_DEVICE_LINK_EXCHANGE_MAX_PER_REQUEST,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerConfig {
    pub database_url: String,
    pub bind_addr: SocketAddr,
    pub public_base_url: String,
    pub git_sha: String,
    pub cookie_secure: bool,
    pub trust_proxy: bool,
    pub session_ttl: Duration,
    pub device_link_request_ttl: Duration,
    pub device_link_code_ttl: Duration,
    pub max_db_connections: u32,
    pub crypto: CryptoConfig,
    pub rate_limits: RateLimitConfig,
}

pub fn compile_time_git_sha() -> &'static str {
    option_env!("IDLE_HUB_GIT_SHA")
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or(DEFAULT_GIT_SHA)
}

impl ServerConfig {
    pub fn from_env() -> Result<Self, String> {
        Self::from_lookup(|key| env::var(key).ok())
    }

    pub fn from_lookup<F>(lookup: F) -> Result<Self, String>
    where
        F: Fn(&str) -> Option<String>,
    {
        let database_url = lookup("DATABASE_URL")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .ok_or_else(|| {
                "variável DATABASE_URL é obrigatória (ex.: postgres://usuario:senha@127.0.0.1:5432/idlehub)"
                    .to_string()
            })?;

        let bind_addr_raw = lookup("IDLE_HUB_BIND_ADDR")
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_BIND_ADDR.to_string());
        let bind_addr: SocketAddr = bind_addr_raw
            .trim()
            .parse()
            .map_err(|err| format!("IDLE_HUB_BIND_ADDR inválido '{bind_addr_raw}': {err}"))?;

        let public_base_url_raw = lookup("IDLE_HUB_PUBLIC_BASE_URL")
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_PUBLIC_BASE_URL.to_string());
        let public_base_url = normalize_base_url(&public_base_url_raw)?;

        let git_sha_raw = lookup("IDLE_HUB_GIT_SHA")
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| compile_time_git_sha().to_string());
        let git_sha = validate_git_sha(&git_sha_raw)?;

        let cookie_secure = match lookup("IDLE_HUB_COOKIE_SECURE") {
            Some(raw) if !raw.trim().is_empty() => parse_bool("IDLE_HUB_COOKIE_SECURE", &raw)?,
            _ => public_base_url.starts_with("https://"),
        };

        let trust_proxy = match lookup("IDLE_HUB_TRUST_PROXY") {
            Some(raw) if !raw.trim().is_empty() => parse_bool("IDLE_HUB_TRUST_PROXY", &raw)?,
            _ => false,
        };

        let session_ttl_secs = parse_u64_or(
            &lookup,
            "IDLE_HUB_SESSION_TTL_SECS",
            DEFAULT_SESSION_TTL_SECS,
            60,
        )?;
        let device_link_request_ttl_secs = parse_u64_or(
            &lookup,
            "IDLE_HUB_DEVICE_LINK_TTL_SECS",
            DEFAULT_DEVICE_LINK_REQUEST_TTL_SECS,
            1,
        )?;
        let device_link_code_ttl_secs = parse_u64_or(
            &lookup,
            "IDLE_HUB_DEVICE_LINK_CODE_TTL_SECS",
            DEFAULT_DEVICE_LINK_CODE_TTL_SECS,
            1,
        )?;
        let max_db_connections = parse_u32_or(
            &lookup,
            "IDLE_HUB_MAX_DB_CONNECTIONS",
            DEFAULT_MAX_DB_CONNECTIONS,
            2,
        )?;

        let rate_limit_window_secs = parse_u64_or(
            &lookup,
            "IDLE_HUB_RATE_LIMIT_WINDOW_SECS",
            DEFAULT_RATE_LIMIT_WINDOW_SECS,
            1,
        )?;
        let login_max_per_email = parse_u32_or(
            &lookup,
            "IDLE_HUB_LOGIN_MAX_PER_EMAIL",
            DEFAULT_LOGIN_MAX_PER_EMAIL,
            1,
        )?;
        let login_max_per_ip = parse_u32_or(
            &lookup,
            "IDLE_HUB_LOGIN_MAX_PER_IP",
            DEFAULT_LOGIN_MAX_PER_IP,
            1,
        )?;
        let recovery_max_per_email = parse_u32_or(
            &lookup,
            "IDLE_HUB_RECOVERY_MAX_PER_EMAIL",
            DEFAULT_RECOVERY_MAX_PER_EMAIL,
            1,
        )?;
        let recovery_max_per_ip = parse_u32_or(
            &lookup,
            "IDLE_HUB_RECOVERY_MAX_PER_IP",
            DEFAULT_RECOVERY_MAX_PER_IP,
            1,
        )?;
        let register_max_per_ip = parse_u32_or(
            &lookup,
            "IDLE_HUB_REGISTER_MAX_PER_IP",
            DEFAULT_REGISTER_MAX_PER_IP,
            1,
        )?;
        let device_link_start_max_per_ip = parse_u32_or(
            &lookup,
            "IDLE_HUB_DEVICE_LINK_START_MAX_PER_IP",
            DEFAULT_DEVICE_LINK_START_MAX_PER_IP,
            1,
        )?;
        let device_link_exchange_max_per_ip = parse_u32_or(
            &lookup,
            "IDLE_HUB_DEVICE_LINK_EXCHANGE_MAX_PER_IP",
            DEFAULT_DEVICE_LINK_EXCHANGE_MAX_PER_IP,
            1,
        )?;
        let device_link_exchange_max_per_request = parse_u32_or(
            &lookup,
            "IDLE_HUB_DEVICE_LINK_EXCHANGE_MAX_PER_REQUEST",
            DEFAULT_DEVICE_LINK_EXCHANGE_MAX_PER_REQUEST,
            1,
        )?;

        let crypto = CryptoConfig {
            argon2_m_cost_kib: parse_u32_or(
                &lookup,
                "IDLE_HUB_ARGON2_M_COST_KIB",
                DEFAULT_ARGON2_M_COST_KIB,
                8_192,
            )?,
            argon2_t_cost: parse_u32_or(
                &lookup,
                "IDLE_HUB_ARGON2_T_COST",
                DEFAULT_ARGON2_T_COST,
                1,
            )?,
            argon2_p_cost: parse_u32_or(
                &lookup,
                "IDLE_HUB_ARGON2_P_COST",
                DEFAULT_ARGON2_P_COST,
                1,
            )?,
        };
        crypto.argon2_params()?;

        Ok(Self {
            database_url,
            bind_addr,
            public_base_url,
            git_sha,
            cookie_secure,
            trust_proxy,
            session_ttl: Duration::from_secs(session_ttl_secs),
            device_link_request_ttl: Duration::from_secs(device_link_request_ttl_secs),
            device_link_code_ttl: Duration::from_secs(device_link_code_ttl_secs),
            max_db_connections,
            crypto,
            rate_limits: RateLimitConfig {
                window: Duration::from_secs(rate_limit_window_secs),
                login_max_per_email,
                login_max_per_ip,
                recovery_max_per_email,
                recovery_max_per_ip,
                register_max_per_ip,
                device_link_start_max_per_ip,
                device_link_exchange_max_per_ip,
                device_link_exchange_max_per_request,
            },
        })
    }

    pub fn expected_origin(&self) -> Option<&str> {
        let rest = self
            .public_base_url
            .strip_prefix("https://")
            .or_else(|| self.public_base_url.strip_prefix("http://"))?;
        let host_end = rest.find('/').unwrap_or(rest.len());
        let prefix_len = self.public_base_url.len() - rest.len();
        Some(&self.public_base_url[..prefix_len + host_end])
    }
}

fn normalize_base_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return Err(format!(
            "IDLE_HUB_PUBLIC_BASE_URL inválido '{raw}': deve iniciar com http:// ou https://"
        ));
    }
    let after_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or("");
    if after_scheme.is_empty() || after_scheme.starts_with('/') {
        return Err(format!(
            "IDLE_HUB_PUBLIC_BASE_URL inválido '{raw}': host ausente"
        ));
    }
    Ok(trimmed.to_string())
}

fn validate_git_sha(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err(format!(
            "IDLE_HUB_GIT_SHA inválido '{raw}': precisa ter entre 1 e 64 caracteres"
        ));
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(format!(
            "IDLE_HUB_GIT_SHA inválido '{raw}': use apenas caracteres ASCII alfanuméricos, '-', '_' ou '.'"
        ));
    }
    Ok(trimmed.to_string())
}

fn parse_bool(name: &str, raw: &str) -> Result<bool, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "sim" => Ok(true),
        "0" | "false" | "no" | "nao" | "não" => Ok(false),
        other => Err(format!("{name} inválido '{other}': use true ou false")),
    }
}

fn parse_u32_or<F>(lookup: &F, name: &str, default: u32, min: u32) -> Result<u32, String>
where
    F: Fn(&str) -> Option<String>,
{
    match lookup(name) {
        Some(raw) if !raw.trim().is_empty() => {
            let value: u32 = raw
                .trim()
                .parse()
                .map_err(|err| format!("{name} inválido '{raw}': {err}"))?;
            if value < min {
                return Err(format!(
                    "{name} deve ser pelo menos {min}, recebido {value}"
                ));
            }
            Ok(value)
        }
        _ => Ok(default),
    }
}

fn parse_u64_or<F>(lookup: &F, name: &str, default: u64, min: u64) -> Result<u64, String>
where
    F: Fn(&str) -> Option<String>,
{
    match lookup(name) {
        Some(raw) if !raw.trim().is_empty() => {
            let value: u64 = raw
                .trim()
                .parse()
                .map_err(|err| format!("{name} inválido '{raw}': {err}"))?;
            if value < min {
                return Err(format!(
                    "{name} deve ser pelo menos {min}, recebido {value}"
                ));
            }
            Ok(value)
        }
        _ => Ok(default),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn lookup_from(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        move |key| map.get(key).cloned()
    }

    #[test]
    fn requires_database_url() {
        let err = ServerConfig::from_lookup(lookup_from(&[])).unwrap_err();
        assert!(err.contains("DATABASE_URL"));
    }

    #[test]
    fn infers_cookie_secure_from_public_base_url() {
        let http_cfg = ServerConfig::from_lookup(lookup_from(&[
            ("DATABASE_URL", "postgres://u:p@127.0.0.1:5432/db"),
            ("IDLE_HUB_PUBLIC_BASE_URL", "http://127.0.0.1:3000/"),
        ]))
        .unwrap();
        assert!(!http_cfg.cookie_secure);
        assert_eq!(http_cfg.public_base_url, "http://127.0.0.1:3000");
        assert_eq!(http_cfg.expected_origin(), Some("http://127.0.0.1:3000"));

        let https_cfg = ServerConfig::from_lookup(lookup_from(&[
            ("DATABASE_URL", "postgres://u:p@127.0.0.1:5432/db"),
            ("IDLE_HUB_PUBLIC_BASE_URL", "https://hub.example.com/auth"),
        ]))
        .unwrap();
        assert!(https_cfg.cookie_secure);
        assert_eq!(https_cfg.expected_origin(), Some("https://hub.example.com"));
    }

    #[test]
    fn allows_explicit_cookie_secure_override() {
        let cfg = ServerConfig::from_lookup(lookup_from(&[
            ("DATABASE_URL", "postgres://u:p@127.0.0.1:5432/db"),
            ("IDLE_HUB_PUBLIC_BASE_URL", "http://127.0.0.1:3000"),
            ("IDLE_HUB_COOKIE_SECURE", "true"),
            ("IDLE_HUB_TRUST_PROXY", "true"),
        ]))
        .unwrap();
        assert!(cfg.cookie_secure);
        assert!(cfg.trust_proxy);
    }

    #[test]
    fn rejects_invalid_argon2_memory_below_minimum() {
        let err = ServerConfig::from_lookup(lookup_from(&[
            ("DATABASE_URL", "postgres://u:p@127.0.0.1:5432/db"),
            ("IDLE_HUB_ARGON2_M_COST_KIB", "1024"),
        ]))
        .unwrap_err();
        assert!(err.contains("IDLE_HUB_ARGON2_M_COST_KIB"));
    }

    #[test]
    fn resolves_and_validates_git_sha() {
        let fallback_cfg = ServerConfig::from_lookup(lookup_from(&[
            ("DATABASE_URL", "postgres://u:p@127.0.0.1:5432/db"),
            ("IDLE_HUB_GIT_SHA", "   "),
        ]))
        .unwrap();
        assert_eq!(fallback_cfg.git_sha, compile_time_git_sha());

        let explicit_sha = "2f59986abcdef1234567890abcdef1234567890a";
        let explicit_cfg = ServerConfig::from_lookup(lookup_from(&[
            ("DATABASE_URL", "postgres://u:p@127.0.0.1:5432/db"),
            ("IDLE_HUB_GIT_SHA", explicit_sha),
        ]))
        .unwrap();
        assert_eq!(explicit_cfg.git_sha, explicit_sha);

        let err = ServerConfig::from_lookup(lookup_from(&[
            ("DATABASE_URL", "postgres://u:p@127.0.0.1:5432/db"),
            ("IDLE_HUB_GIT_SHA", "bad sha\nwith newline"),
        ]))
        .unwrap_err();
        assert!(err.contains("IDLE_HUB_GIT_SHA"));
    }
}
