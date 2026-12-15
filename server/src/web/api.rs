use axum::extract::{Path, State};
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db;
use crate::service::{AuthError, DeviceTokenAuth, PublicDevice, PublicUser};
use crate::web::{
    build_clear_session_cookie_header, build_session_cookie_header, extract_bearer_token,
    extract_client_ip, extract_cookie, extract_user_agent, verify_same_origin, AppState,
    OptionalPeer, SESSION_COOKIE_NAME,
};

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    service: &'static str,
    database: &'static str,
    version: &'static str,
    git_sha: String,
}

#[derive(Deserialize)]
pub struct RegisterPayload {
    pub email: String,
    pub password: String,
}

#[derive(Serialize)]
struct RegisterResponse {
    user: PublicUser,
    recovery_code: String,
    warning: &'static str,
}

#[derive(Deserialize)]
pub struct LoginPayload {
    pub email: String,
    pub password: String,
}

#[derive(Serialize)]
struct LoginResponse {
    user: PublicUser,
}

#[derive(Deserialize)]
pub struct RecoverPayload {
    pub email: String,
    pub recovery_code: String,
    pub new_password: String,
}

#[derive(Serialize)]
struct RecoverResponse {
    recovered: bool,
    sessions_revoked: u64,
    recovery_code: String,
    warning: &'static str,
}

#[derive(Serialize)]
struct MeResponse {
    user: PublicUser,
    active_sessions: i64,
    active_devices: i64,
    has_active_recovery_code: bool,
    recovery_code_created_at: Option<DateTime<Utc>>,
}

#[derive(Serialize)]
struct LogoutResponse {
    logged_out: bool,
}

#[derive(Deserialize)]
pub struct StartDeviceLinkPayload {
    pub code_challenge: String,
    #[serde(default = "default_pkce_method")]
    pub code_challenge_method: String,
    pub state: String,
    pub redirect_uri: String,
    pub device_name: Option<String>,
}

fn default_pkce_method() -> String {
    "S256".to_string()
}

#[derive(Serialize)]
struct StartDeviceLinkResponse {
    request_id: Uuid,
    state: String,
    device_name: String,
    authorization_url: String,
    expires_at: DateTime<Utc>,
    expires_in_seconds: u64,
}

#[derive(Deserialize)]
pub struct ExchangeDeviceLinkPayload {
    pub request_id: Uuid,
    pub code: String,
    pub state: String,
    pub code_verifier: String,
    pub device_name: Option<String>,
}

#[derive(Serialize)]
struct ExchangeDeviceLinkResponse {
    device: PublicDevice,
    user: PublicUser,
    device_token: String,
}

#[derive(Serialize)]
struct DeviceMeActiveResponse {
    status: &'static str,
    device: PublicDevice,
    user: PublicUser,
}

#[derive(Serialize)]
struct DeviceAuthErrorResponse {
    error: &'static str,
    revoked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    device_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    revoked_at: Option<DateTime<Utc>>,
    message: &'static str,
}

#[derive(Serialize)]
struct ListDevicesResponse {
    devices: Vec<PublicDevice>,
}

#[derive(Serialize)]
struct RevokeDeviceResponse {
    revoked: bool,
    device: PublicDevice,
}

#[derive(Serialize)]
struct ApiErrorBody {
    error: &'static str,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    retry_after_seconds: Option<u64>,
}

pub async fn healthz(State(state): State<AppState>) -> Response {
    let git_sha = state.git_sha.to_string();
    match db::check_health(state.auth.pool()).await {
        Ok(()) => (
            StatusCode::OK,
            Json(HealthResponse {
                status: "ok",
                service: "idle-hub-server",
                database: "ok",
                version: env!("CARGO_PKG_VERSION"),
                git_sha,
            }),
        )
            .into_response(),
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(HealthResponse {
                status: "degraded",
                service: "idle-hub-server",
                database: "error",
                version: env!("CARGO_PKG_VERSION"),
                git_sha,
            }),
        )
            .into_response(),
    }
}

/// Cache curto para clientes e proxies; após expirar, o cliente revalida com
/// `If-None-Match` e recebe `304` enquanto o catálogo publicado não mudar.
const CATALOG_CACHE_CONTROL: &str = "public, max-age=300";

/// Catálogo curado público e somente leitura (sem autenticação).
pub async fn catalog(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let published = &state.catalog;
    let etag = HeaderValue::from_str(published.etag())
        .expect("ETag do catálogo contém apenas hex ASCII entre aspas");
    let cache_headers = [
        (header::ETAG, etag),
        (
            header::CACHE_CONTROL,
            HeaderValue::from_static(CATALOG_CACHE_CONTROL),
        ),
    ];

    if if_none_match_matches(&headers, published.etag()) {
        return (StatusCode::NOT_MODIFIED, cache_headers).into_response();
    }

    (
        StatusCode::OK,
        cache_headers,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        )],
        published.body(),
    )
        .into_response()
}

/// `If-None-Match` usa comparação fraca (RFC 9110 §13.1.2): `W/"x"` casa com `"x"`.
fn if_none_match_matches(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .any(|tag| tag == "*" || tag.strip_prefix("W/").unwrap_or(tag) == etag)
}

pub async fn register(
    State(state): State<AppState>,
    peer: OptionalPeer,
    headers: HeaderMap,
    Json(payload): Json<RegisterPayload>,
) -> Response {
    if let Err(status) = verify_same_origin(&headers, state.expected_origin.as_deref()) {
        return forbidden_origin_response(status);
    }

    let ip = extract_client_ip(&headers, peer, state.trust_proxy);
    let user_agent = extract_user_agent(&headers);

    match state
        .auth
        .register(ip, &payload.email, &payload.password, None, user_agent)
        .await
    {
        Ok(outcome) => {
            let mut response = (
                StatusCode::CREATED,
                Json(RegisterResponse {
                    user: outcome.user,
                    recovery_code: outcome.recovery_code,
                    warning: "Guarde este código de recuperação agora. Ele é exibido uma única vez e não é enviado por e-mail.",
                }),
            )
                .into_response();
            response.headers_mut().append(
                header::SET_COOKIE,
                build_session_cookie_header(
                    &outcome.session_token,
                    state.auth.session_ttl(),
                    state.cookie_secure,
                ),
            );
            response
        }
        Err(err) => auth_error_to_json(err),
    }
}

pub async fn login(
    State(state): State<AppState>,
    peer: OptionalPeer,
    headers: HeaderMap,
    Json(payload): Json<LoginPayload>,
) -> Response {
    if let Err(status) = verify_same_origin(&headers, state.expected_origin.as_deref()) {
        return forbidden_origin_response(status);
    }

    let ip = extract_client_ip(&headers, peer, state.trust_proxy);
    let user_agent = extract_user_agent(&headers);

    match state
        .auth
        .login(ip, &payload.email, &payload.password, user_agent)
        .await
    {
        Ok(outcome) => {
            let mut response =
                (StatusCode::OK, Json(LoginResponse { user: outcome.user })).into_response();
            response.headers_mut().append(
                header::SET_COOKIE,
                build_session_cookie_header(
                    &outcome.session_token,
                    state.auth.session_ttl(),
                    state.cookie_secure,
                ),
            );
            response
        }
        Err(err) => auth_error_to_json(err),
    }
}

pub async fn recover(
    State(state): State<AppState>,
    peer: OptionalPeer,
    headers: HeaderMap,
    Json(payload): Json<RecoverPayload>,
) -> Response {
    if let Err(status) = verify_same_origin(&headers, state.expected_origin.as_deref()) {
        return forbidden_origin_response(status);
    }

    let ip = extract_client_ip(&headers, peer, state.trust_proxy);

    match state
        .auth
        .recover(
            ip,
            &payload.email,
            &payload.recovery_code,
            &payload.new_password,
            None,
        )
        .await
    {
        Ok(outcome) => {
            let mut response = (
                StatusCode::OK,
                Json(RecoverResponse {
                    recovered: true,
                    sessions_revoked: outcome.sessions_revoked,
                    recovery_code: outcome.new_recovery_code,
                    warning: "Código anterior invalidado e sessões anteriores encerradas. Guarde este novo código de recuperação.",
                }),
            )
                .into_response();
            response.headers_mut().append(
                header::SET_COOKIE,
                build_clear_session_cookie_header(state.cookie_secure),
            );
            response
        }
        Err(err) => auth_error_to_json(err),
    }
}

pub async fn me(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(raw_token) = extract_cookie(&headers, SESSION_COOKIE_NAME) else {
        return unauthorized_response();
    };

    let session = match state.auth.authenticate_session(&raw_token).await {
        Ok(Some(session)) => session,
        Ok(None) => return unauthorized_response(),
        Err(err) => return auth_error_to_json(err),
    };

    let overview = match state.auth.account_overview(session.user_id).await {
        Ok(overview) => overview,
        Err(err) => return auth_error_to_json(err),
    };

    (
        StatusCode::OK,
        Json(MeResponse {
            user: PublicUser {
                id: session.user_id,
                email: session.email,
                created_at: session.user_created_at,
            },
            active_sessions: overview.active_sessions,
            active_devices: overview.active_devices,
            has_active_recovery_code: overview.recovery_code_created_at.is_some(),
            recovery_code_created_at: overview.recovery_code_created_at,
        }),
    )
        .into_response()
}

pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(status) = verify_same_origin(&headers, state.expected_origin.as_deref()) {
        return forbidden_origin_response(status);
    }

    if let Some(raw_token) = extract_cookie(&headers, SESSION_COOKIE_NAME) {
        if let Err(err) = state.auth.logout(&raw_token).await {
            return auth_error_to_json(err);
        }
    }

    let mut response = (StatusCode::OK, Json(LogoutResponse { logged_out: true })).into_response();
    response.headers_mut().append(
        header::SET_COOKIE,
        build_clear_session_cookie_header(state.cookie_secure),
    );
    response
}

pub async fn start_device_link(
    State(state): State<AppState>,
    peer: OptionalPeer,
    headers: HeaderMap,
    Json(payload): Json<StartDeviceLinkPayload>,
) -> Response {
    if let Err(status) = verify_same_origin(&headers, state.expected_origin.as_deref()) {
        return forbidden_origin_response(status);
    }

    let ip = extract_client_ip(&headers, peer, state.trust_proxy);
    match state
        .auth
        .start_device_link(
            ip,
            &payload.code_challenge,
            &payload.code_challenge_method,
            &payload.state,
            &payload.redirect_uri,
            payload.device_name.as_deref(),
        )
        .await
    {
        Ok(outcome) => (
            StatusCode::CREATED,
            Json(StartDeviceLinkResponse {
                request_id: outcome.request_id,
                state: outcome.state,
                device_name: outcome.device_name,
                authorization_url: outcome.authorization_url,
                expires_at: outcome.expires_at,
                expires_in_seconds: outcome.expires_in_seconds,
            }),
        )
            .into_response(),
        Err(err) => auth_error_to_json(err),
    }
}

pub async fn exchange_device_link(
    State(state): State<AppState>,
    peer: OptionalPeer,
    headers: HeaderMap,
    Json(payload): Json<ExchangeDeviceLinkPayload>,
) -> Response {
    if let Err(status) = verify_same_origin(&headers, state.expected_origin.as_deref()) {
        return forbidden_origin_response(status);
    }

    let ip = extract_client_ip(&headers, peer, state.trust_proxy);
    match state
        .auth
        .exchange_device_link(
            ip,
            payload.request_id,
            &payload.code,
            &payload.state,
            &payload.code_verifier,
            payload.device_name.as_deref(),
        )
        .await
    {
        Ok(outcome) => (
            StatusCode::OK,
            Json(ExchangeDeviceLinkResponse {
                device: outcome.device,
                user: outcome.user,
                device_token: outcome.device_token,
            }),
        )
            .into_response(),
        Err(err) => auth_error_to_json(err),
    }
}

pub async fn device_me(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(raw_token) = extract_bearer_token(&headers) else {
        return invalid_device_token_response();
    };

    match state.auth.authenticate_device_token(raw_token).await {
        Ok(DeviceTokenAuth::Active { device, user }) => (
            StatusCode::OK,
            Json(DeviceMeActiveResponse {
                status: "active",
                device,
                user,
            }),
        )
            .into_response(),
        Ok(DeviceTokenAuth::Revoked {
            device_id,
            revoked_at,
        }) => (
            StatusCode::UNAUTHORIZED,
            Json(DeviceAuthErrorResponse {
                error: "device_revoked",
                revoked: true,
                device_id: Some(device_id),
                revoked_at: Some(revoked_at),
                message: "O vínculo deste Mac foi revogado na sua conta do Idle Hub. Vincule o dispositivo novamente para reativar.",
            }),
        )
            .into_response(),
        Ok(DeviceTokenAuth::Invalid) => invalid_device_token_response(),
        Err(err) => auth_error_to_json(err),
    }
}

pub async fn device_me_revoke(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(status) = verify_same_origin(&headers, state.expected_origin.as_deref()) {
        return forbidden_origin_response(status);
    }

    let Some(raw_token) = extract_bearer_token(&headers) else {
        return invalid_device_token_response();
    };

    match state.auth.revoke_self_device_token(raw_token).await {
        Ok(Some(device)) => (
            StatusCode::OK,
            Json(RevokeDeviceResponse {
                revoked: true,
                device,
            }),
        )
            .into_response(),
        Ok(None) => invalid_device_token_response(),
        Err(err) => auth_error_to_json(err),
    }
}

pub async fn list_devices(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(raw_token) = extract_cookie(&headers, SESSION_COOKIE_NAME) else {
        return unauthorized_response();
    };

    let session = match state.auth.authenticate_session(&raw_token).await {
        Ok(Some(session)) => session,
        Ok(None) => return unauthorized_response(),
        Err(err) => return auth_error_to_json(err),
    };

    match state.auth.list_user_devices(session.user_id).await {
        Ok(devices) => (StatusCode::OK, Json(ListDevicesResponse { devices })).into_response(),
        Err(err) => auth_error_to_json(err),
    }
}

pub async fn revoke_device(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(device_id): Path<Uuid>,
) -> Response {
    if let Err(status) = verify_same_origin(&headers, state.expected_origin.as_deref()) {
        return forbidden_origin_response(status);
    }

    let Some(raw_token) = extract_cookie(&headers, SESSION_COOKIE_NAME) else {
        return unauthorized_response();
    };

    let session = match state.auth.authenticate_session(&raw_token).await {
        Ok(Some(session)) => session,
        Ok(None) => return unauthorized_response(),
        Err(err) => return auth_error_to_json(err),
    };

    match state
        .auth
        .revoke_user_device(session.user_id, device_id)
        .await
    {
        Ok(device) => (
            StatusCode::OK,
            Json(RevokeDeviceResponse {
                revoked: true,
                device,
            }),
        )
            .into_response(),
        Err(err) => auth_error_to_json(err),
    }
}

fn invalid_device_token_response() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(DeviceAuthErrorResponse {
            error: "invalid_device_token",
            revoked: false,
            device_id: None,
            revoked_at: None,
            message: "Credencial de dispositivo ausente ou inválida.",
        }),
    )
        .into_response()
}

fn unauthorized_response() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(ApiErrorBody {
            error: "unauthenticated",
            message: "Sessão ausente, expirada ou revogada.".to_string(),
            retry_after_seconds: None,
        }),
    )
        .into_response()
}

fn forbidden_origin_response(status: StatusCode) -> Response {
    (
        status,
        Json(ApiErrorBody {
            error: "forbidden_origin",
            message: "Origem da requisição não permitida.".to_string(),
            retry_after_seconds: None,
        }),
    )
        .into_response()
}

fn auth_error_to_json(err: AuthError) -> Response {
    let status = match &err {
        AuthError::Validation(_) => StatusCode::BAD_REQUEST,
        AuthError::EmailAlreadyExists => StatusCode::CONFLICT,
        AuthError::InvalidCredentials
        | AuthError::InvalidRecoveryCode
        | AuthError::DeviceLinkNotFoundOrInvalid
        | AuthError::DeviceLinkExpired
        | AuthError::DeviceLinkAlreadyUsed
        | AuthError::DeviceLinkDenied => StatusCode::UNAUTHORIZED,
        AuthError::DeviceNotFound => StatusCode::NOT_FOUND,
        AuthError::RateLimited(_) => StatusCode::TOO_MANY_REQUESTS,
        AuthError::Internal => StatusCode::INTERNAL_SERVER_ERROR,
    };

    let retry_after = match &err {
        AuthError::RateLimited(exceeded) => Some(exceeded.retry_after_secs),
        _ => None,
    };

    let mut response = (
        status,
        Json(ApiErrorBody {
            error: err.code(),
            message: err.user_message(),
            retry_after_seconds: retry_after,
        }),
    )
        .into_response();

    if let Some(secs) = retry_after {
        if let Ok(val) = HeaderValue::from_str(&secs.to_string()) {
            response.headers_mut().insert(header::RETRY_AFTER, val);
        }
    }

    response
}

#[cfg(test)]
mod tests {
    use super::*;

    const ETAG: &str = "\"abc123\"";

    fn with_if_none_match(values: &[&'static str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append(header::IF_NONE_MATCH, HeaderValue::from_static(value));
        }
        headers
    }

    #[test]
    fn if_none_match_uses_weak_comparison_lists_and_wildcard() {
        assert!(if_none_match_matches(&with_if_none_match(&[ETAG]), ETAG));
        assert!(if_none_match_matches(
            &with_if_none_match(&["W/\"abc123\""]),
            ETAG
        ));
        assert!(if_none_match_matches(
            &with_if_none_match(&["\"old\", \"abc123\""]),
            ETAG
        ));
        assert!(if_none_match_matches(
            &with_if_none_match(&["\"old\"", "\"abc123\""]),
            ETAG
        ));
        assert!(if_none_match_matches(&with_if_none_match(&["*"]), ETAG));

        assert!(!if_none_match_matches(&HeaderMap::new(), ETAG));
        assert!(!if_none_match_matches(
            &with_if_none_match(&["\"old\""]),
            ETAG
        ));
        assert!(!if_none_match_matches(
            &with_if_none_match(&["abc123"]),
            ETAG
        ));
    }
}
