use axum::extract::State;
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::db;
use crate::service::{AuthError, PublicUser};
use crate::web::{
    build_clear_session_cookie_header, build_session_cookie_header, extract_client_ip,
    extract_cookie, extract_user_agent, verify_same_origin, AppState, OptionalPeer,
    SESSION_COOKIE_NAME,
};

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    service: &'static str,
    database: &'static str,
    version: &'static str,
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
    has_active_recovery_code: bool,
    recovery_code_created_at: Option<DateTime<Utc>>,
}

#[derive(Serialize)]
struct LogoutResponse {
    logged_out: bool,
}

#[derive(Serialize)]
struct ApiErrorBody {
    error: &'static str,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    retry_after_seconds: Option<u64>,
}

pub async fn healthz(State(state): State<AppState>) -> Response {
    match db::check_health(state.auth.pool()).await {
        Ok(()) => (
            StatusCode::OK,
            Json(HealthResponse {
                status: "ok",
                service: "idle-hub-server",
                database: "ok",
                version: env!("CARGO_PKG_VERSION"),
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
            }),
        )
            .into_response(),
    }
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
        AuthError::InvalidCredentials | AuthError::InvalidRecoveryCode => StatusCode::UNAUTHORIZED,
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
