pub mod api;
pub mod pages;
pub mod templates;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{ConnectInfo, FromRequestParts, Request};
use axum::http::header::{self, HeaderMap, HeaderName, HeaderValue};
use axum::http::request::Parts;
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{delete, get, post};
use axum::Router;
use cookie::{Cookie, SameSite};
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::trace::TraceLayer;

use crate::catalog::PublishedCatalog;
use crate::crypto::{constant_time_eq, generate_opaque_token};
use crate::service::AuthService;

pub const SESSION_COOKIE_NAME: &str = "idle_hub_session";
pub const CSRF_COOKIE_NAME: &str = "idle_hub_csrf";
const MAX_REQUEST_BODY_BYTES: usize = 16 * 1024; // 16 KiB

const CSP_HEADER_VALUE: &str = "default-src 'none'; style-src 'self'; script-src 'self'; img-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'";
pub const CSP_DEVICE_LINK_HEADER_VALUE: &str = "default-src 'none'; style-src 'self'; script-src 'self'; img-src 'self'; form-action 'self' http://127.0.0.1:* http://[::1]:*; frame-ancestors 'none'; base-uri 'none'";

#[derive(Clone)]
pub struct AppState {
    pub auth: AuthService,
    pub git_sha: Arc<str>,
    pub cookie_secure: bool,
    pub trust_proxy: bool,
    pub expected_origin: Option<Arc<str>>,
    pub catalog: Arc<PublishedCatalog>,
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(api::healthz))
        .route("/assets/style.css", get(pages::asset_css))
        .route("/assets/copy.js", get(pages::asset_copy_js))
        .route("/", get(pages::index))
        .route(
            "/cadastro",
            get(pages::register_page).post(pages::register_submit),
        )
        .route("/login", get(pages::login_page).post(pages::login_submit))
        .route(
            "/recuperar",
            get(pages::recover_page).post(pages::recover_submit),
        )
        .route("/conta", get(pages::account_page))
        .route(
            "/conta/dispositivos/{id}/revogar",
            post(pages::revoke_device_submit),
        )
        .route(
            "/vincular",
            get(pages::device_link_page).post(pages::device_link_submit),
        )
        .route("/logout", post(pages::logout_submit))
        .route("/api/v1/catalog", get(api::catalog))
        .route("/api/v1/auth/register", post(api::register))
        .route("/api/v1/auth/login", post(api::login))
        .route("/api/v1/auth/recover", post(api::recover))
        .route("/api/v1/auth/me", get(api::me))
        .route("/api/v1/auth/logout", post(api::logout))
        .route("/api/v1/device-links/start", post(api::start_device_link))
        .route(
            "/api/v1/device-links/exchange",
            post(api::exchange_device_link),
        )
        .route("/api/v1/devices/me", get(api::device_me))
        .route("/api/v1/devices/me/revoke", post(api::device_me_revoke))
        .route("/api/v1/devices", get(api::list_devices))
        .route("/api/v1/devices/{id}/revoke", post(api::revoke_device))
        .route("/api/v1/devices/{id}", delete(api::revoke_device))
        .layer(middleware::from_fn(apply_security_headers))
        .layer(RequestBodyLimitLayer::new(MAX_REQUEST_BODY_BYTES))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

async fn apply_security_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();

    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    );
    let csp_name = HeaderName::from_static("content-security-policy");
    if !headers.contains_key(&csp_name) {
        headers.insert(csp_name, HeaderValue::from_static(CSP_HEADER_VALUE));
    }
    if !headers.contains_key(header::CACHE_CONTROL) {
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store, max-age=0"),
        );
        headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    }

    response
}

/// Extrai o `SocketAddr` do peer quando o servidor é executado com
/// `into_make_service_with_connect_info`, ou `None` em testes `oneshot`.
#[derive(Debug, Clone, Copy)]
pub struct OptionalPeer(pub Option<SocketAddr>);

impl<S> FromRequestParts<S> for OptionalPeer
where
    S: Send + Sync,
{
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let addr = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ci| ci.0);
        Ok(Self(addr))
    }
}

pub fn extract_client_ip(headers: &HeaderMap, peer: OptionalPeer, trust_proxy: bool) -> IpAddr {
    if trust_proxy {
        if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
            if let Some(first) = xff.split(',').next() {
                if let Ok(ip) = first.trim().parse::<IpAddr>() {
                    return ip;
                }
            }
        }
        if let Some(real_ip) = headers.get("x-real-ip").and_then(|v| v.to_str().ok()) {
            if let Ok(ip) = real_ip.trim().parse::<IpAddr>() {
                return ip;
            }
        }
    }

    peer.0
        .map(|addr| addr.ip())
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST))
}

pub fn extract_user_agent(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
}

pub fn extract_bearer_token(headers: &HeaderMap) -> Option<&str> {
    let raw = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())?
        .trim();
    let (scheme, token) = raw.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = token.trim();
    if token.is_empty() {
        None
    } else {
        Some(token)
    }
}

pub fn percent_encode_query_value(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            use std::fmt::Write;
            let _ = write!(&mut out, "%{byte:02X}");
        }
    }
    out
}

pub fn extract_cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    for value in headers.get_all(header::COOKIE) {
        let Ok(raw) = value.to_str() else {
            continue;
        };
        for pair in raw.split(';') {
            let trimmed = pair.trim();
            if let Ok(parsed) = Cookie::parse(trimmed) {
                if parsed.name() == name {
                    return Some(parsed.value().to_string());
                }
            }
        }
    }
    None
}

pub fn build_session_cookie_header(token: &str, ttl: Duration, secure: bool) -> HeaderValue {
    let mut cookie = Cookie::build((SESSION_COOKIE_NAME, token.to_string()))
        .path("/")
        .http_only(true)
        .same_site(SameSite::Lax)
        .max_age(cookie::time::Duration::seconds(
            ttl.as_secs().try_into().unwrap_or(i64::MAX),
        ));
    if secure {
        cookie = cookie.secure(true);
    }
    HeaderValue::from_str(&cookie.build().to_string())
        .expect("cookie de sessão sempre contém apenas ASCII válido")
}

pub fn build_clear_session_cookie_header(secure: bool) -> HeaderValue {
    let mut cookie = Cookie::build((SESSION_COOKIE_NAME, String::new()))
        .path("/")
        .http_only(true)
        .same_site(SameSite::Lax)
        .max_age(cookie::time::Duration::ZERO);
    if secure {
        cookie = cookie.secure(true);
    }
    HeaderValue::from_str(&cookie.build().to_string())
        .expect("cookie de limpeza sempre contém apenas ASCII válido")
}

pub fn ensure_csrf_token(headers: &HeaderMap, secure: bool) -> (String, Option<HeaderValue>) {
    if let Some(existing) = extract_cookie(headers, CSRF_COOKIE_NAME) {
        if existing.len() == 64 && existing.bytes().all(|b| b.is_ascii_hexdigit()) {
            return (existing, None);
        }
    }
    let token = generate_opaque_token();
    let mut cookie = Cookie::build((CSRF_COOKIE_NAME, token.clone()))
        .path("/")
        .http_only(true)
        .same_site(SameSite::Lax);
    if secure {
        cookie = cookie.secure(true);
    }
    let header_value = HeaderValue::from_str(&cookie.build().to_string())
        .expect("cookie CSRF sempre contém apenas ASCII válido");
    (token, Some(header_value))
}

pub fn verify_csrf_token(headers: &HeaderMap, submitted_token: &str) -> bool {
    let Some(cookie_token) = extract_cookie(headers, CSRF_COOKIE_NAME) else {
        return false;
    };
    if cookie_token.len() != 64 || submitted_token.len() != 64 {
        return false;
    }
    constant_time_eq(&cookie_token, submitted_token)
}

pub fn verify_same_origin(
    headers: &HeaderMap,
    expected_origin: Option<&str>,
) -> Result<(), StatusCode> {
    let fetch_site = headers
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
        .map(str::trim);
    if let Some(site) = fetch_site {
        if site.eq_ignore_ascii_case("cross-site") {
            return Err(StatusCode::FORBIDDEN);
        }
    }

    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        let origin_trimmed = origin.trim();
        if origin_trimmed.eq_ignore_ascii_case("null") {
            // Navegadores baseados em Chromium enviam `Origin: null` junto com
            // `Sec-Fetch-Site: same-origin` em POSTs de formulário sob políticas
            // restritivas de referrer/privacidade.
            if fetch_site.is_some_and(|s| s.eq_ignore_ascii_case("same-origin")) {
                return Ok(());
            }
            return Err(StatusCode::FORBIDDEN);
        }

        let matches_expected = expected_origin
            .map(|exp| origin_trimmed.eq_ignore_ascii_case(exp))
            .unwrap_or(false);
        let matches_host = headers
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .map(|host| {
                let host = host.trim();
                origin_trimmed.eq_ignore_ascii_case(&format!("http://{host}"))
                    || origin_trimmed.eq_ignore_ascii_case(&format!("https://{host}"))
            })
            .unwrap_or(false);

        if !matches_expected && !matches_host {
            return Err(StatusCode::FORBIDDEN);
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_cookie_sets_httponly_samesite_and_optional_secure() {
        let dev = build_session_cookie_header("abc", Duration::from_secs(3600), false);
        let dev_str = dev.to_str().unwrap();
        assert!(dev_str.contains("idle_hub_session=abc"));
        assert!(dev_str.contains("HttpOnly"));
        assert!(dev_str.contains("SameSite=Lax"));
        assert!(dev_str.contains("Path=/"));
        assert!(dev_str.contains("Max-Age=3600"));
        assert!(!dev_str.contains("Secure"));

        let prod = build_session_cookie_header("abc", Duration::from_secs(3600), true);
        let prod_str = prod.to_str().unwrap();
        assert!(prod_str.contains("Secure"));
        assert!(prod_str.contains("HttpOnly"));
        assert!(prod_str.contains("SameSite=Lax"));
    }

    #[test]
    fn client_ip_ignores_xff_unless_trust_proxy_enabled() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("203.0.113.9, 10.0.0.1"),
        );
        let peer = OptionalPeer(Some(SocketAddr::from(([127, 0, 0, 1], 45678))));

        assert_eq!(
            extract_client_ip(&headers, peer, false),
            IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1))
        );
        assert_eq!(
            extract_client_ip(&headers, peer, true),
            IpAddr::V4(Ipv4Addr::new(203, 0, 113, 9))
        );
    }

    #[test]
    fn same_origin_blocks_cross_site_and_mismatched_origin() {
        let mut bad_fetch = HeaderMap::new();
        bad_fetch.insert("sec-fetch-site", HeaderValue::from_static("cross-site"));
        assert_eq!(
            verify_same_origin(&bad_fetch, Some("http://127.0.0.1:3000")),
            Err(StatusCode::FORBIDDEN)
        );

        let mut bad_origin = HeaderMap::new();
        bad_origin.insert(header::HOST, HeaderValue::from_static("127.0.0.1:3000"));
        bad_origin.insert(
            header::ORIGIN,
            HeaderValue::from_static("https://evil.example"),
        );
        assert_eq!(
            verify_same_origin(&bad_origin, Some("http://127.0.0.1:3000")),
            Err(StatusCode::FORBIDDEN)
        );

        let mut ok_origin = HeaderMap::new();
        ok_origin.insert(header::HOST, HeaderValue::from_static("127.0.0.1:3000"));
        ok_origin.insert(
            header::ORIGIN,
            HeaderValue::from_static("http://127.0.0.1:3000"),
        );
        assert_eq!(
            verify_same_origin(&ok_origin, Some("http://127.0.0.1:3000")),
            Ok(())
        );

        let mut null_origin_same_site = HeaderMap::new();
        null_origin_same_site.insert("sec-fetch-site", HeaderValue::from_static("same-origin"));
        null_origin_same_site.insert(header::ORIGIN, HeaderValue::from_static("null"));
        assert_eq!(
            verify_same_origin(&null_origin_same_site, Some("https://idlehub.example.com")),
            Ok(())
        );

        let mut null_origin_without_same_site = HeaderMap::new();
        null_origin_without_same_site.insert(header::ORIGIN, HeaderValue::from_static("null"));
        assert_eq!(
            verify_same_origin(
                &null_origin_without_same_site,
                Some("https://idlehub.example.com")
            ),
            Err(StatusCode::FORBIDDEN)
        );
    }
}
