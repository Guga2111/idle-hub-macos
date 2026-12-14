use axum::extract::{Query, State};
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Form;
use serde::Deserialize;

use crate::db::SessionUser;
use crate::service::AuthError;
use crate::web::templates::{self, AccountPageData};
use crate::web::{
    build_clear_session_cookie_header, build_session_cookie_header, ensure_csrf_token,
    extract_client_ip, extract_cookie, extract_user_agent, verify_csrf_token, verify_same_origin,
    AppState, OptionalPeer, SESSION_COOKIE_NAME,
};

const STYLE_CSS: &str = include_str!("../../assets/style.css");
const COPY_JS: &str = include_str!("../../assets/copy.js");

#[derive(Deserialize)]
pub struct LoginQuery {
    pub logged_out: Option<String>,
    pub recovered: Option<String>,
}

#[derive(Deserialize)]
pub struct RegisterForm {
    pub csrf_token: String,
    pub email: String,
    pub password: String,
    pub password_confirm: String,
}

#[derive(Deserialize)]
pub struct LoginForm {
    pub csrf_token: String,
    pub email: String,
    pub password: String,
}

#[derive(Deserialize)]
pub struct RecoverForm {
    pub csrf_token: String,
    pub email: String,
    pub recovery_code: String,
    pub new_password: String,
    pub new_password_confirm: String,
}

#[derive(Deserialize)]
pub struct LogoutForm {
    pub csrf_token: String,
}

pub async fn asset_css() -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=300"),
        ],
        STYLE_CSS,
    )
        .into_response()
}

pub async fn asset_copy_js() -> Response {
    (
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                "application/javascript; charset=utf-8",
            ),
            (header::CACHE_CONTROL, "public, max-age=300"),
        ],
        COPY_JS,
    )
        .into_response()
}

pub async fn index(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if current_session(&state, &headers).await.is_some() {
        Redirect::to("/conta").into_response()
    } else {
        Redirect::to("/login").into_response()
    }
}

pub async fn register_page(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if current_session(&state, &headers).await.is_some() {
        return Redirect::to("/conta").into_response();
    }

    let (csrf_token, maybe_cookie) = ensure_csrf_token(&headers, state.cookie_secure);
    let html = templates::render_register_page("", &csrf_token, None);
    with_optional_cookie((StatusCode::OK, Html(html)).into_response(), maybe_cookie)
}

pub async fn register_submit(
    State(state): State<AppState>,
    peer: OptionalPeer,
    headers: HeaderMap,
    Form(form): Form<RegisterForm>,
) -> Response {
    let (csrf_token, maybe_csrf_cookie) = ensure_csrf_token(&headers, state.cookie_secure);
    if verify_same_origin(&headers, state.expected_origin.as_deref()).is_err()
        || !verify_csrf_token(&headers, &form.csrf_token)
    {
        let html = templates::render_register_page(
            &form.email,
            &csrf_token,
            Some(
                "Sessão do formulário inválida ou expirada. Recarregue a página e tente novamente.",
            ),
        );
        return with_optional_cookie(
            (StatusCode::FORBIDDEN, Html(html)).into_response(),
            maybe_csrf_cookie,
        );
    }

    let ip = extract_client_ip(&headers, peer, state.trust_proxy);
    let user_agent = extract_user_agent(&headers);

    match state
        .auth
        .register(
            ip,
            &form.email,
            &form.password,
            Some(&form.password_confirm),
            user_agent,
        )
        .await
    {
        Ok(outcome) => {
            let html = templates::render_register_success_page(
                &outcome.user.email,
                &outcome.recovery_code,
            );
            let mut response = (StatusCode::CREATED, Html(html)).into_response();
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
        Err(err) => {
            let (status, retry_after) = auth_error_status(&err);
            let message = err.user_message();
            let html = templates::render_register_page(&form.email, &csrf_token, Some(&message));
            let response =
                with_optional_retry_after((status, Html(html)).into_response(), retry_after);
            with_optional_cookie(response, maybe_csrf_cookie)
        }
    }
}

pub async fn login_page(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<LoginQuery>,
) -> Response {
    if current_session(&state, &headers).await.is_some() {
        return Redirect::to("/conta").into_response();
    }

    let notice = if query.logged_out.as_deref() == Some("1") {
        Some("Sessão encerrada com segurança.")
    } else if query.recovered.as_deref() == Some("1") {
        Some("Senha redefinida. Entre agora com a sua nova senha.")
    } else {
        None
    };

    let (csrf_token, maybe_cookie) = ensure_csrf_token(&headers, state.cookie_secure);
    let html = templates::render_login_page("", &csrf_token, None, notice);
    with_optional_cookie((StatusCode::OK, Html(html)).into_response(), maybe_cookie)
}

pub async fn login_submit(
    State(state): State<AppState>,
    peer: OptionalPeer,
    headers: HeaderMap,
    Form(form): Form<LoginForm>,
) -> Response {
    let (csrf_token, maybe_csrf_cookie) = ensure_csrf_token(&headers, state.cookie_secure);
    if verify_same_origin(&headers, state.expected_origin.as_deref()).is_err()
        || !verify_csrf_token(&headers, &form.csrf_token)
    {
        let html = templates::render_login_page(
            &form.email,
            &csrf_token,
            Some(
                "Sessão do formulário inválida ou expirada. Recarregue a página e tente novamente.",
            ),
            None,
        );
        return with_optional_cookie(
            (StatusCode::FORBIDDEN, Html(html)).into_response(),
            maybe_csrf_cookie,
        );
    }

    let ip = extract_client_ip(&headers, peer, state.trust_proxy);
    let user_agent = extract_user_agent(&headers);

    match state
        .auth
        .login(ip, &form.email, &form.password, user_agent)
        .await
    {
        Ok(outcome) => {
            let mut response = Redirect::to("/conta").into_response();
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
        Err(err) => {
            let (status, retry_after) = auth_error_status(&err);
            let message = err.user_message();
            let html = templates::render_login_page(&form.email, &csrf_token, Some(&message), None);
            let response =
                with_optional_retry_after((status, Html(html)).into_response(), retry_after);
            with_optional_cookie(response, maybe_csrf_cookie)
        }
    }
}

pub async fn recover_page(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let session = current_session(&state, &headers).await;
    let logged_in_email = session.as_ref().map(|s| s.email.as_str());
    let prefill_email = logged_in_email.unwrap_or("");

    let (csrf_token, maybe_cookie) = ensure_csrf_token(&headers, state.cookie_secure);
    let html = templates::render_recover_page(prefill_email, &csrf_token, None, logged_in_email);
    with_optional_cookie((StatusCode::OK, Html(html)).into_response(), maybe_cookie)
}

pub async fn recover_submit(
    State(state): State<AppState>,
    peer: OptionalPeer,
    headers: HeaderMap,
    Form(form): Form<RecoverForm>,
) -> Response {
    let session = current_session(&state, &headers).await;
    let logged_in_email = session.as_ref().map(|s| s.email.as_str());
    let (csrf_token, maybe_csrf_cookie) = ensure_csrf_token(&headers, state.cookie_secure);

    if verify_same_origin(&headers, state.expected_origin.as_deref()).is_err()
        || !verify_csrf_token(&headers, &form.csrf_token)
    {
        let html = templates::render_recover_page(
            &form.email,
            &csrf_token,
            Some(
                "Sessão do formulário inválida ou expirada. Recarregue a página e tente novamente.",
            ),
            logged_in_email,
        );
        return with_optional_cookie(
            (StatusCode::FORBIDDEN, Html(html)).into_response(),
            maybe_csrf_cookie,
        );
    }

    let ip = extract_client_ip(&headers, peer, state.trust_proxy);

    match state
        .auth
        .recover(
            ip,
            &form.email,
            &form.recovery_code,
            &form.new_password,
            Some(&form.new_password_confirm),
        )
        .await
    {
        Ok(outcome) => {
            let display_email = form.email.trim().to_lowercase();
            let html = templates::render_recover_success_page(
                &display_email,
                &outcome.new_recovery_code,
                outcome.sessions_revoked,
            );
            let mut response = (StatusCode::OK, Html(html)).into_response();
            response.headers_mut().append(
                header::SET_COOKIE,
                build_clear_session_cookie_header(state.cookie_secure),
            );
            response
        }
        Err(err) => {
            let (status, retry_after) = auth_error_status(&err);
            let message = err.user_message();
            let html = templates::render_recover_page(
                &form.email,
                &csrf_token,
                Some(&message),
                logged_in_email,
            );
            let response =
                with_optional_retry_after((status, Html(html)).into_response(), retry_after);
            with_optional_cookie(response, maybe_csrf_cookie)
        }
    }
}

pub async fn account_page(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(session) = current_session(&state, &headers).await else {
        let mut response = Redirect::to("/login").into_response();
        if extract_cookie(&headers, SESSION_COOKIE_NAME).is_some() {
            response.headers_mut().append(
                header::SET_COOKIE,
                build_clear_session_cookie_header(state.cookie_secure),
            );
        }
        return response;
    };

    let overview = match state.auth.account_overview(session.user_id).await {
        Ok(overview) => overview,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Html("<h1>Erro ao carregar dados da conta.</h1>".to_string()),
            )
                .into_response();
        }
    };

    let (csrf_token, maybe_cookie) = ensure_csrf_token(&headers, state.cookie_secure);
    let html = templates::render_account_page(&AccountPageData {
        email: &session.email,
        user_created_at: session.user_created_at,
        active_sessions: overview.active_sessions,
        recovery_code_created_at: overview.recovery_code_created_at,
        csrf_token: &csrf_token,
    });
    with_optional_cookie((StatusCode::OK, Html(html)).into_response(), maybe_cookie)
}

pub async fn logout_submit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(form): Form<LogoutForm>,
) -> Response {
    if verify_same_origin(&headers, state.expected_origin.as_deref()).is_err()
        || !verify_csrf_token(&headers, &form.csrf_token)
    {
        return (
            StatusCode::FORBIDDEN,
            Html("<h1>Token CSRF inválido para encerrar sessão.</h1>".to_string()),
        )
            .into_response();
    }

    if let Some(raw_token) = extract_cookie(&headers, SESSION_COOKIE_NAME) {
        let _ = state.auth.logout(&raw_token).await;
    }

    let mut response = Redirect::to("/login?logged_out=1").into_response();
    response.headers_mut().append(
        header::SET_COOKIE,
        build_clear_session_cookie_header(state.cookie_secure),
    );
    response
}

async fn current_session(state: &AppState, headers: &HeaderMap) -> Option<SessionUser> {
    let raw_token = extract_cookie(headers, SESSION_COOKIE_NAME)?;
    state.auth.authenticate_session(&raw_token).await.ok()?
}

fn auth_error_status(err: &AuthError) -> (StatusCode, Option<u64>) {
    match err {
        AuthError::Validation(_) => (StatusCode::BAD_REQUEST, None),
        AuthError::EmailAlreadyExists => (StatusCode::CONFLICT, None),
        AuthError::InvalidCredentials | AuthError::InvalidRecoveryCode => {
            (StatusCode::UNAUTHORIZED, None)
        }
        AuthError::RateLimited(exceeded) => (
            StatusCode::TOO_MANY_REQUESTS,
            Some(exceeded.retry_after_secs),
        ),
        AuthError::Internal => (StatusCode::INTERNAL_SERVER_ERROR, None),
    }
}

fn with_optional_cookie(mut response: Response, maybe_cookie: Option<HeaderValue>) -> Response {
    if let Some(cookie_val) = maybe_cookie {
        response
            .headers_mut()
            .append(header::SET_COOKIE, cookie_val);
    }
    response
}

fn with_optional_retry_after(mut response: Response, retry_after: Option<u64>) -> Response {
    if let Some(secs) = retry_after {
        if let Ok(val) = HeaderValue::from_str(&secs.to_string()) {
            response.headers_mut().insert(header::RETRY_AFTER, val);
        }
    }
    response
}
