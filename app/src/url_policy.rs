use std::fmt;

use url::{ParseError, Url};

pub const MAX_URL_LEN: usize = 2048;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedGameUrl {
    pub canonical_url: String,
    pub group_key: String,
    pub origin_display: String,
    pub default_game_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UrlValidationError {
    Empty,
    TooLong,
    MissingScheme,
    InsecureHttp,
    UnsupportedScheme(String),
    InvalidFormat,
    MissingHost,
    EmbeddedCredentials,
}

impl fmt::Display for UrlValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => {
                write!(
                    f,
                    "Informe a URL HTTPS do jogo (ex.: https://jogo.exemplo.com)."
                )
            }
            Self::TooLong => {
                write!(
                    f,
                    "A URL informada excede o limite de {MAX_URL_LEN} caracteres."
                )
            }
            Self::MissingScheme => {
                write!(
                    f,
                    "A URL precisa começar com https:// (ex.: https://jogo.exemplo.com)."
                )
            }
            Self::InsecureHttp => {
                write!(
                    f,
                    "URLs HTTP não são permitidas por segurança. Informe um endereço com https://."
                )
            }
            Self::UnsupportedScheme(scheme) => {
                write!(
                    f,
                    "O protocolo \"{scheme}://\" não é suportado. Informe uma URL web segura começando com https://."
                )
            }
            Self::InvalidFormat => {
                write!(
                    f,
                    "Endereço inválido. Informe uma URL HTTPS completa (ex.: https://jogo.exemplo.com)."
                )
            }
            Self::MissingHost => {
                write!(
                    f,
                    "A URL HTTPS precisa conter um domínio válido (ex.: https://jogo.exemplo.com)."
                )
            }
            Self::EmbeddedCredentials => {
                write!(
                    f,
                    "Não inclua usuário ou senha na URL. Faça login diretamente dentro da aba do jogo."
                )
            }
        }
    }
}

impl std::error::Error for UrlValidationError {}

pub fn validate_game_url(raw: &str) -> Result<ValidatedGameUrl, UrlValidationError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(UrlValidationError::Empty);
    }
    if trimmed.len() > MAX_URL_LEN {
        return Err(UrlValidationError::TooLong);
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(UrlValidationError::InvalidFormat);
    }

    let parsed = match Url::parse(trimmed) {
        Ok(url) => url,
        Err(ParseError::RelativeUrlWithoutBase) => {
            return Err(UrlValidationError::MissingScheme);
        }
        Err(_) => {
            if let Some(scheme) = extract_raw_scheme(trimmed) {
                if scheme.eq_ignore_ascii_case("http") {
                    return Err(UrlValidationError::InsecureHttp);
                }
                if !scheme.eq_ignore_ascii_case("https") {
                    return Err(UrlValidationError::UnsupportedScheme(
                        scheme.to_ascii_lowercase(),
                    ));
                }
            }
            return Err(UrlValidationError::InvalidFormat);
        }
    };

    match parsed.scheme() {
        "https" => {}
        "http" => return Err(UrlValidationError::InsecureHttp),
        other => return Err(UrlValidationError::UnsupportedScheme(other.to_string())),
    }

    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(UrlValidationError::EmbeddedCredentials);
    }

    let raw_host = parsed
        .host_str()
        .filter(|h| !h.is_empty())
        .ok_or(UrlValidationError::MissingHost)?;

    let normalized_host = normalize_group_host(raw_host);
    if normalized_host.is_empty() {
        return Err(UrlValidationError::MissingHost);
    }

    let group_key = match parsed.port() {
        Some(port) => format!("{normalized_host}:{port}"),
        None => normalized_host,
    };

    Ok(ValidatedGameUrl {
        canonical_url: parsed.to_string(),
        origin_display: group_key.clone(),
        default_game_name: group_key.clone(),
        group_key,
    })
}

/// Host normalizado (minúsculas, sem ponto final) de um endereço que um painel web
/// do hub pode carregar: somente `https://`, sem usuário/senha e na porta padrão.
/// As políticas de navegação dos painéis (lives e TopIdle) comparam este host com
/// as listas oficiais delas; qualquer outra forma devolve `None`.
pub fn secure_web_host(url: &str) -> Option<String> {
    let parsed = Url::parse(url).ok()?;
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
    {
        return None;
    }
    normalized_host(&parsed)
}

/// Host em minúsculas e sem o ponto final de FQDN (`twitch.tv.` → `twitch.tv`).
pub fn normalized_host(url: &Url) -> Option<String> {
    let host = url.host_str()?.trim_end_matches('.');
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

fn normalize_group_host(host: &str) -> String {
    let lower = host.to_ascii_lowercase();
    let trimmed_dot = lower.trim_end_matches('.');
    if let Some(without_www) = trimmed_dot.strip_prefix("www.") {
        if without_www.contains('.') && !without_www.starts_with('.') {
            return without_www.to_string();
        }
    }
    trimmed_dot.to_string()
}

fn extract_raw_scheme(input: &str) -> Option<&str> {
    let (scheme, _) = input.split_once(':')?;
    if !scheme.is_empty()
        && scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        Some(scheme)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid_https_urls_and_normalizes_group_key() {
        let a = validate_game_url("  https://pmotschmann.github.io/Evolve/  ").unwrap();
        assert_eq!(a.canonical_url, "https://pmotschmann.github.io/Evolve/");
        assert_eq!(a.group_key, "pmotschmann.github.io");
        assert_eq!(a.default_game_name, "pmotschmann.github.io");

        let b = validate_game_url("HTTPS://WWW.MelvorIdle.COM:443/play?server=1").unwrap();
        assert_eq!(b.canonical_url, "https://www.melvoridle.com/play?server=1");
        assert_eq!(b.group_key, "melvoridle.com");

        let c = validate_game_url("https://melvoridle.com/login").unwrap();
        assert_eq!(c.group_key, b.group_key);

        let d = validate_game_url("https://game.example.com:8443/world").unwrap();
        assert_eq!(d.group_key, "game.example.com:8443");

        let e = validate_game_url("https://game.example.com/world").unwrap();
        assert_ne!(d.group_key, e.group_key);
    }

    #[test]
    fn rejects_http_and_non_https_urls_with_clear_guidance() {
        let empty_err = validate_game_url("   ").unwrap_err();
        assert_eq!(empty_err, UrlValidationError::Empty);
        assert!(empty_err.to_string().contains("https://"));

        let missing_scheme = validate_game_url("pmotschmann.github.io/Evolve").unwrap_err();
        assert_eq!(missing_scheme, UrlValidationError::MissingScheme);
        assert!(missing_scheme.to_string().contains("https://"));

        let http_err = validate_game_url("http://pmotschmann.github.io/Evolve/").unwrap_err();
        assert_eq!(http_err, UrlValidationError::InsecureHttp);
        assert!(http_err.to_string().contains("HTTP"));
        assert!(http_err.to_string().contains("https://"));

        let upper_http = validate_game_url("HTTP://example.com").unwrap_err();
        assert_eq!(upper_http, UrlValidationError::InsecureHttp);

        let file_err = validate_game_url("file:///etc/passwd").unwrap_err();
        assert_eq!(
            file_err,
            UrlValidationError::UnsupportedScheme("file".into())
        );
        assert!(file_err.to_string().contains("file://"));

        let js_err = validate_game_url("javascript:alert(1)").unwrap_err();
        assert_eq!(
            js_err,
            UrlValidationError::UnsupportedScheme("javascript".into())
        );

        let ftp_err = validate_game_url("ftp://example.com/game").unwrap_err();
        assert_eq!(ftp_err, UrlValidationError::UnsupportedScheme("ftp".into()));
    }

    #[test]
    fn secure_web_host_accepts_only_plain_https() {
        assert_eq!(
            secure_web_host("https://TopIdle.com./jogo/x?votar=1").as_deref(),
            Some("topidle.com")
        );
        assert_eq!(
            secure_web_host("https://topidle.com:443/").as_deref(),
            Some("topidle.com")
        );
        for bad in [
            "http://topidle.com/",
            "https://topidle.com:8443/",
            "https://u:p@topidle.com/",
            "https://user@topidle.com/",
            "javascript:alert(1)",
            "about:blank",
            "data:text/html,oi",
            "file:///etc/passwd",
            "not a url",
            "",
        ] {
            assert_eq!(secure_web_host(bad), None, "{bad}");
        }
    }

    #[test]
    fn rejects_embedded_credentials_missing_host_and_control_chars() {
        let cred = validate_game_url("https://user:secret@example.com/play").unwrap_err();
        assert_eq!(cred, UrlValidationError::EmbeddedCredentials);
        assert!(cred.to_string().contains("login"));

        let no_host = validate_game_url("https://").unwrap_err();
        assert!(matches!(
            no_host,
            UrlValidationError::InvalidFormat | UrlValidationError::MissingHost
        ));

        let ctrl = validate_game_url("https://example.com/\nplay").unwrap_err();
        assert_eq!(ctrl, UrlValidationError::InvalidFormat);
    }
}
