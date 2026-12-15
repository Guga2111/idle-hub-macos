use axum::extract::{Path, Query, State};
use axum::http::header::{self, HeaderMap, HeaderName, HeaderValue};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Form;
use serde::Deserialize;
use uuid::Uuid;

use crate::db::SessionUser;
use crate::service::AuthError;
use crate::validation::{validate_link_state, validate_safe_next_path};
use crate::web::templates::{self, AccountPageData, DeviceLinkPageData};
use crate::web::{
    build_clear_session_cookie_header, build_session_cookie_header, ensure_csrf_token,
    extract_client_ip, extract_cookie, extract_user_agent, percent_encode_query_value,
    verify_csrf_token, verify_same_origin, AppState, OptionalPeer, CSP_DEVICE_LINK_HEADER_VALUE,
    CSRF_COOKIE_NAME, SESSION_COOKIE_NAME,
};

fn verify_form_submission(
    route: &str,
    headers: &HeaderMap,
    expected_origin: Option<&str>,
    submitted_csrf: &str,
) -> bool {
    let same_origin_ok = verify_same_origin(headers, expected_origin).is_ok();
    let csrf_ok = verify_csrf_token(headers, submitted_csrf);
    if !same_origin_ok || !csrf_ok {
        let cookie_present = extract_cookie(headers, CSRF_COOKIE_NAME).is_some();
        let cookie_header_present = headers.get(header::COOKIE).is_some();
        let sec_fetch_site = headers
            .get("sec-fetch-site")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("<missing>");
        let origin = headers
            .get(header::ORIGIN)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("<missing>");
        let host = headers
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("<missing>");
        tracing::warn!(
            route,
            same_origin_ok,
            csrf_ok,
            cookie_header_present,
            cookie_present,
            submitted_csrf_len = submitted_csrf.len(),
            sec_fetch_site,
            origin,
            host,
            "Rejeição CSRF/origem em formulário web"
        );
        return false;
    }
    true
}

const STYLE_CSS: &str = include_str!("../../assets/style.css");
const COPY_JS: &str = include_str!("../../assets/copy.js");

#[derive(Deserialize)]
pub struct LoginQuery {
    pub logged_out: Option<String>,
    pub recovered: Option<String>,
    pub next: Option<String>,
}

#[derive(Deserialize)]
pub struct NextQuery {
    pub next: Option<String>,
}

#[derive(Deserialize)]
pub struct AccountQuery {
    pub device_revoked: Option<String>,
}

#[derive(Deserialize)]
pub struct DeviceLinkQuery {
    pub request_id: Option<String>,
    pub state: Option<String>,
}

#[derive(Deserialize)]
pub struct RegisterForm {
    pub csrf_token: String,
    pub email: String,
    pub password: String,
    pub password_confirm: String,
    #[serde(default)]
    pub next: Option<String>,
}

#[derive(Deserialize)]
pub struct LoginForm {
    pub csrf_token: String,
    pub email: String,
    pub password: String,
    #[serde(default)]
    pub next: Option<String>,
}

#[derive(Deserialize)]
pub struct RecoverForm {
    pub csrf_token: String,
    pub email: String,
    pub recovery_code: String,
    pub new_password: String,
    pub new_password_confirm: String,
    #[serde(default)]
    pub next: Option<String>,
}

#[derive(Deserialize)]
pub struct LogoutForm {
    pub csrf_token: String,
    #[serde(default)]
    pub next: Option<String>,
}

#[derive(Deserialize)]
pub struct DeviceLinkDecisionForm {
    pub csrf_token: String,
    pub request_id: String,
    pub state: String,
    pub action: String,
    #[serde(default)]
    pub device_name: Option<String>,
}

#[derive(Deserialize)]
pub struct RevokeDeviceForm {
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

pub async fn register_page(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<NextQuery>,
) -> Response {
    let safe_next = validate_safe_next_path(query.next.as_deref());
    if current_session(&state, &headers).await.is_some() {
        return Redirect::to(safe_next.as_deref().unwrap_or("/conta")).into_response();
    }

    let (csrf_token, maybe_cookie) = ensure_csrf_token(&headers, state.cookie_secure);
    let html = templates::render_register_page("", &csrf_token, None, safe_next.as_deref());
    with_optional_cookie((StatusCode::OK, Html(html)).into_response(), maybe_cookie)
}

pub async fn register_submit(
    State(state): State<AppState>,
    peer: OptionalPeer,
    headers: HeaderMap,
    Form(form): Form<RegisterForm>,
) -> Response {
    let safe_next = validate_safe_next_path(form.next.as_deref());
    let (csrf_token, maybe_csrf_cookie) = ensure_csrf_token(&headers, state.cookie_secure);
    if !verify_form_submission(
        "POST /cadastro",
        &headers,
        state.expected_origin.as_deref(),
        &form.csrf_token,
    ) {
        let html = templates::render_register_page(
            &form.email,
            &csrf_token,
            Some(
                "Sessão do formulário inválida ou expirada. Recarregue a página e tente novamente.",
            ),
            safe_next.as_deref(),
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
                safe_next.as_deref(),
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
            let html = templates::render_register_page(
                &form.email,
                &csrf_token,
                Some(&message),
                safe_next.as_deref(),
            );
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
    let safe_next = validate_safe_next_path(query.next.as_deref());
    if current_session(&state, &headers).await.is_some() {
        return Redirect::to(safe_next.as_deref().unwrap_or("/conta")).into_response();
    }

    let notice = if query.logged_out.as_deref() == Some("1") {
        Some("Sessão encerrada com segurança.")
    } else if query.recovered.as_deref() == Some("1") {
        Some("Senha redefinida. Entre agora com a sua nova senha.")
    } else if safe_next.is_some() {
        Some("Entre ou crie sua conta para continuar o vínculo do seu Mac no Idle Hub.")
    } else {
        None
    };

    let (csrf_token, maybe_cookie) = ensure_csrf_token(&headers, state.cookie_secure);
    let html = templates::render_login_page("", &csrf_token, None, notice, safe_next.as_deref());
    with_optional_cookie((StatusCode::OK, Html(html)).into_response(), maybe_cookie)
}

pub async fn login_submit(
    State(state): State<AppState>,
    peer: OptionalPeer,
    headers: HeaderMap,
    Form(form): Form<LoginForm>,
) -> Response {
    let safe_next = validate_safe_next_path(form.next.as_deref());
    let (csrf_token, maybe_csrf_cookie) = ensure_csrf_token(&headers, state.cookie_secure);
    if !verify_form_submission(
        "POST /login",
        &headers,
        state.expected_origin.as_deref(),
        &form.csrf_token,
    ) {
        let html = templates::render_login_page(
            &form.email,
            &csrf_token,
            Some(
                "Sessão do formulário inválida ou expirada. Recarregue a página e tente novamente.",
            ),
            None,
            safe_next.as_deref(),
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
            let target = safe_next.as_deref().unwrap_or("/conta");
            let mut response = Redirect::to(target).into_response();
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
            let html = templates::render_login_page(
                &form.email,
                &csrf_token,
                Some(&message),
                None,
                safe_next.as_deref(),
            );
            let response =
                with_optional_retry_after((status, Html(html)).into_response(), retry_after);
            with_optional_cookie(response, maybe_csrf_cookie)
        }
    }
}

pub async fn recover_page(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<NextQuery>,
) -> Response {
    let safe_next = validate_safe_next_path(query.next.as_deref());
    let session = current_session(&state, &headers).await;
    let logged_in_email = session.as_ref().map(|s| s.email.as_str());
    let prefill_email = logged_in_email.unwrap_or("");

    let (csrf_token, maybe_cookie) = ensure_csrf_token(&headers, state.cookie_secure);
    let html = templates::render_recover_page(
        prefill_email,
        &csrf_token,
        None,
        logged_in_email,
        safe_next.as_deref(),
    );
    with_optional_cookie((StatusCode::OK, Html(html)).into_response(), maybe_cookie)
}

pub async fn recover_submit(
    State(state): State<AppState>,
    peer: OptionalPeer,
    headers: HeaderMap,
    Form(form): Form<RecoverForm>,
) -> Response {
    let safe_next = validate_safe_next_path(form.next.as_deref());
    let session = current_session(&state, &headers).await;
    let logged_in_email = session.as_ref().map(|s| s.email.as_str());
    let (csrf_token, maybe_csrf_cookie) = ensure_csrf_token(&headers, state.cookie_secure);

    if !verify_form_submission(
        "POST /recuperar",
        &headers,
        state.expected_origin.as_deref(),
        &form.csrf_token,
    ) {
        let html = templates::render_recover_page(
            &form.email,
            &csrf_token,
            Some(
                "Sessão do formulário inválida ou expirada. Recarregue a página e tente novamente.",
            ),
            logged_in_email,
            safe_next.as_deref(),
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
                safe_next.as_deref(),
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
                safe_next.as_deref(),
            );
            let response =
                with_optional_retry_after((status, Html(html)).into_response(), retry_after);
            with_optional_cookie(response, maybe_csrf_cookie)
        }
    }
}

pub async fn device_link_page(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<DeviceLinkQuery>,
) -> Response {
    let Some(raw_request_id) = query.request_id.as_deref() else {
        let html = templates::render_device_link_error_page(
            "Solicitação de vínculo incompleta. Inicie a ativação novamente pelo Idle Hub no Mac.",
            None,
        );
        return (StatusCode::BAD_REQUEST, Html(html)).into_response();
    };
    let Ok(request_id) = Uuid::parse_str(raw_request_id.trim()) else {
        let html = templates::render_device_link_error_page(
            "Identificador de solicitação de vínculo inválido.",
            None,
        );
        return (StatusCode::BAD_REQUEST, Html(html)).into_response();
    };
    let Some(raw_state) = query.state.as_deref() else {
        let html = templates::render_device_link_error_page(
            "Parâmetro de segurança (state) ausente na URL de vínculo.",
            None,
        );
        return (StatusCode::BAD_REQUEST, Html(html)).into_response();
    };
    let Ok(validated_state) = validate_link_state(raw_state.trim()) else {
        let html = templates::render_device_link_error_page(
            "Parâmetro de segurança (state) inválido na URL de vínculo.",
            None,
        );
        return (StatusCode::BAD_REQUEST, Html(html)).into_response();
    };

    let current_path = format!("/vincular?request_id={request_id}&state={validated_state}");
    let Some(session) = current_session(&state, &headers).await else {
        let encoded_next = percent_encode_query_value(&current_path);
        let mut response = Redirect::to(&format!("/login?next={encoded_next}")).into_response();
        if extract_cookie(&headers, SESSION_COOKIE_NAME).is_some() {
            response.headers_mut().append(
                header::SET_COOKIE,
                build_clear_session_cookie_header(state.cookie_secure),
            );
        }
        return response;
    };

    match state
        .auth
        .inspect_pending_device_link(request_id, &validated_state)
        .await
    {
        Ok(pending) => {
            let (csrf_token, maybe_cookie) = ensure_csrf_token(&headers, state.cookie_secure);
            let html = templates::render_device_link_approve_page(&DeviceLinkPageData {
                email: &session.email,
                request_id: pending.request_id,
                state: &pending.state,
                device_name: &pending.device_name,
                redirect_uri: &pending.redirect_uri,
                expires_at: pending.expires_at,
                csrf_token: &csrf_token,
                current_link_path: &current_path,
                error_message: None,
            });
            let resp = with_device_link_csp((StatusCode::OK, Html(html)).into_response());
            with_optional_cookie(resp, maybe_cookie)
        }
        Err(err) => {
            let status = device_link_page_error_status(&err);
            let html =
                templates::render_device_link_error_page(&err.user_message(), Some(&session.email));
            (status, Html(html)).into_response()
        }
    }
}

pub async fn device_link_submit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(form): Form<DeviceLinkDecisionForm>,
) -> Response {
    let Ok(request_id) = Uuid::parse_str(form.request_id.trim()) else {
        let html = templates::render_device_link_error_page(
            "Identificador de solicitação de vínculo inválido.",
            None,
        );
        return (StatusCode::BAD_REQUEST, Html(html)).into_response();
    };
    let Ok(validated_state) = validate_link_state(form.state.trim()) else {
        let html = templates::render_device_link_error_page(
            "Parâmetro de segurança (state) inválido.",
            None,
        );
        return (StatusCode::BAD_REQUEST, Html(html)).into_response();
    };

    let current_path = format!("/vincular?request_id={request_id}&state={validated_state}");
    let Some(session) = current_session(&state, &headers).await else {
        let encoded_next = percent_encode_query_value(&current_path);
        return Redirect::to(&format!("/login?next={encoded_next}")).into_response();
    };

    let (csrf_token, maybe_csrf_cookie) = ensure_csrf_token(&headers, state.cookie_secure);
    if !verify_form_submission(
        "POST /vincular",
        &headers,
        state.expected_origin.as_deref(),
        &form.csrf_token,
    ) {
        if let Ok(pending) = state
            .auth
            .inspect_pending_device_link(request_id, &validated_state)
            .await
        {
            let html = templates::render_device_link_approve_page(&DeviceLinkPageData {
                email: &session.email,
                request_id: pending.request_id,
                state: &pending.state,
                device_name: &pending.device_name,
                redirect_uri: &pending.redirect_uri,
                expires_at: pending.expires_at,
                csrf_token: &csrf_token,
                current_link_path: &current_path,
                error_message: Some(
                    "Sessão do formulário inválida ou expirada. Recarregue a página e tente novamente.",
                ),
            });
            let resp = with_device_link_csp((StatusCode::FORBIDDEN, Html(html)).into_response());
            return with_optional_cookie(resp, maybe_csrf_cookie);
        }
        let html = templates::render_device_link_error_page(
            "Sessão do formulário inválida ou expirada. Inicie uma nova tentativa pelo app.",
            Some(&session.email),
        );
        return with_optional_cookie(
            (StatusCode::FORBIDDEN, Html(html)).into_response(),
            maybe_csrf_cookie,
        );
    }

    let decision = if form.action.trim().eq_ignore_ascii_case("deny") {
        state
            .auth
            .deny_device_link(request_id, &validated_state)
            .await
    } else if form.action.trim().eq_ignore_ascii_case("approve") {
        state
            .auth
            .approve_device_link(
                session.user_id,
                request_id,
                &validated_state,
                form.device_name.as_deref(),
            )
            .await
    } else {
        let html = templates::render_device_link_error_page(
            "Ação de autorização desconhecida.",
            Some(&session.email),
        );
        return (StatusCode::BAD_REQUEST, Html(html)).into_response();
    };

    match decision {
        Ok(outcome) => with_device_link_csp(Redirect::to(&outcome.redirect_url).into_response()),
        Err(err) => {
            let status = device_link_page_error_status(&err);
            let html =
                templates::render_device_link_error_page(&err.user_message(), Some(&session.email));
            (status, Html(html)).into_response()
        }
    }
}

pub async fn account_page(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AccountQuery>,
) -> Response {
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

    let devices = match state.auth.list_user_devices(session.user_id).await {
        Ok(devices) => devices,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Html("<h1>Erro ao carregar dispositivos vinculados.</h1>".to_string()),
            )
                .into_response();
        }
    };

    let notice = if query.device_revoked.as_deref() == Some("1") {
        Some("Vínculo do dispositivo revogado. O Mac precisará ser vinculado novamente quando consultar o servidor.")
    } else {
        None
    };

    let (csrf_token, maybe_cookie) = ensure_csrf_token(&headers, state.cookie_secure);
    let html = templates::render_account_page(&AccountPageData {
        email: &session.email,
        user_created_at: session.user_created_at,
        active_sessions: overview.active_sessions,
        active_devices: overview.active_devices,
        recovery_code_created_at: overview.recovery_code_created_at,
        devices: &devices,
        notice_message: notice,
        csrf_token: &csrf_token,
    });
    with_optional_cookie((StatusCode::OK, Html(html)).into_response(), maybe_cookie)
}

pub async fn revoke_device_submit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(device_id): Path<Uuid>,
    Form(form): Form<RevokeDeviceForm>,
) -> Response {
    let Some(session) = current_session(&state, &headers).await else {
        return Redirect::to("/login").into_response();
    };

    if !verify_form_submission(
        "POST /conta/dispositivos/revogar",
        &headers,
        state.expected_origin.as_deref(),
        &form.csrf_token,
    ) {
        return (
            StatusCode::FORBIDDEN,
            Html("<h1>Token CSRF inválido para revogar dispositivo.</h1>".to_string()),
        )
            .into_response();
    }

    match state
        .auth
        .revoke_user_device(session.user_id, device_id)
        .await
    {
        Ok(_) => Redirect::to("/conta?device_revoked=1").into_response(),
        Err(AuthError::DeviceNotFound) => (
            StatusCode::NOT_FOUND,
            Html("<h1>Dispositivo não encontrado nesta conta.</h1>".to_string()),
        )
            .into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Html("<h1>Erro ao revogar vínculo do dispositivo.</h1>".to_string()),
        )
            .into_response(),
    }
}

pub async fn logout_submit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(form): Form<LogoutForm>,
) -> Response {
    if !verify_form_submission(
        "POST /logout",
        &headers,
        state.expected_origin.as_deref(),
        &form.csrf_token,
    ) {
        return (
            StatusCode::FORBIDDEN,
            Html("<h1>Token CSRF inválido para encerrar sessão.</h1>".to_string()),
        )
            .into_response();
    }

    if let Some(raw_token) = extract_cookie(&headers, SESSION_COOKIE_NAME) {
        let _ = state.auth.logout(&raw_token).await;
    }

    let safe_next = validate_safe_next_path(form.next.as_deref());
    let redirect_target = match safe_next {
        Some(next) => format!(
            "/login?logged_out=1&next={}",
            percent_encode_query_value(&next)
        ),
        None => "/login?logged_out=1".to_string(),
    };
    let mut response = Redirect::to(&redirect_target).into_response();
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
        AuthError::InvalidCredentials
        | AuthError::InvalidRecoveryCode
        | AuthError::DeviceLinkNotFoundOrInvalid
        | AuthError::DeviceLinkExpired
        | AuthError::DeviceLinkAlreadyUsed
        | AuthError::DeviceLinkDenied => (StatusCode::UNAUTHORIZED, None),
        AuthError::DeviceNotFound => (StatusCode::NOT_FOUND, None),
        AuthError::RateLimited(exceeded) => (
            StatusCode::TOO_MANY_REQUESTS,
            Some(exceeded.retry_after_secs),
        ),
        AuthError::Internal => (StatusCode::INTERNAL_SERVER_ERROR, None),
    }
}

fn device_link_page_error_status(err: &AuthError) -> StatusCode {
    match err {
        AuthError::DeviceLinkExpired
        | AuthError::DeviceLinkAlreadyUsed
        | AuthError::DeviceLinkDenied => StatusCode::GONE,
        AuthError::DeviceLinkNotFoundOrInvalid | AuthError::Validation(_) => {
            StatusCode::BAD_REQUEST
        }
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

fn with_device_link_csp(mut response: Response) -> Response {
    response.headers_mut().insert(
        HeaderName::from_static("content-security-policy"),
        HeaderValue::from_static(CSP_DEVICE_LINK_HEADER_VALUE),
    );
    response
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
