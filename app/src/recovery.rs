use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use url::Url;
use uuid::Uuid;

use crate::config::DEFAULT_RECONNECT_BACKOFF_MS;
use crate::model::{
    AccountProfile, AttentionKind, NewSessionEvent, SessionEventKind, SessionHealthState,
};
use crate::notifications::{AlertSoundKind, NotificationKind, NotificationRequest};
use crate::settings::{
    clamp_disconnect_reopen_secs, clamp_freeze_timeout_secs, DEFAULT_DISCONNECT_REOPEN_SECS,
    DEFAULT_FREEZE_TIMEOUT_SECS,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryConfig {
    pub backoff_schedule_ms: Vec<u64>,
    pub auto_reopen_enabled: bool,
    pub freeze_timeout_secs: u64,
    pub disconnect_reopen_secs: u64,
}

impl Default for RecoveryConfig {
    fn default() -> Self {
        Self {
            backoff_schedule_ms: DEFAULT_RECONNECT_BACKOFF_MS.to_vec(),
            auto_reopen_enabled: true,
            freeze_timeout_secs: DEFAULT_FREEZE_TIMEOUT_SECS,
            disconnect_reopen_secs: DEFAULT_DISCONNECT_REOPEN_SECS,
        }
    }
}

impl RecoveryConfig {
    pub fn new(backoff_schedule_ms: Vec<u64>) -> Self {
        if backoff_schedule_ms.is_empty() {
            Self::default()
        } else {
            Self {
                backoff_schedule_ms,
                ..Self::default()
            }
        }
    }

    pub fn max_attempts(&self) -> u32 {
        self.backoff_schedule_ms.len() as u32
    }

    /// Retorna o atraso em ms para uma tentativa 1-based (`attempt = 1..=max_attempts`).
    pub fn delay_for_attempt(&self, attempt: u32) -> Option<u64> {
        let idx = attempt.checked_sub(1)? as usize;
        self.backoff_schedule_ms.get(idx).copied()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavigationErrorClass {
    Ignored,
    Recoverable(String),
}

/// Classifica erros do `WKNavigationDelegate` (`didFailProvisionalNavigation` / `didFailNavigation`).
///
/// Erros de cancelamento normal (`NSURLErrorCancelled = -999` e
/// `WebKitErrorFrameLoadInterruptedByPolicyChange = 102`) não representam quedas da sessão.
pub fn classify_wk_navigation_error(
    domain: &str,
    code: i64,
    description: &str,
) -> NavigationErrorClass {
    if domain == "NSURLErrorDomain" && code == -999 {
        return NavigationErrorClass::Ignored;
    }
    if domain == "WebKitErrorDomain" && code == 102 {
        return NavigationErrorClass::Ignored;
    }
    let trimmed = description.trim();
    let summary = if trimmed.is_empty() {
        format!("{domain} ({code})")
    } else {
        format!("{trimmed} ({domain} {code})")
    };
    NavigationErrorClass::Recoverable(summary)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    ProvisionalNavigation,
    Navigation,
    WebContentProcessTerminated,
    HttpServerError(u16),
    WakeCheckFailed,
    FreezeDetected,
    ProlongedDisconnect,
}

impl FailureKind {
    pub fn prefix(self) -> &'static str {
        match self {
            Self::ProvisionalNavigation => "Falha ao iniciar carregamento",
            Self::Navigation => "Falha durante carregamento",
            Self::WebContentProcessTerminated => "Processo WebContent encerrado inesperadamente",
            Self::HttpServerError(_) => "Erro HTTP do servidor",
            Self::WakeCheckFailed => "Falha detectada ao acordar da suspensão",
            Self::FreezeDetected => "Página congelada (sem resposta ao heartbeat)",
            Self::ProlongedDisconnect => "Desconexão prolongada detectada",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginRequiredReason {
    HttpUnauthorized,
    LoginRouteRedirect { sanitized_path: String },
    ExpiredSessionPage { indicator: String },
    PasswordFormAppeared,
}

impl LoginRequiredReason {
    pub fn describe(&self) -> String {
        match self {
            Self::HttpUnauthorized => "Servidor retornou HTTP 401 — login necessário.".to_string(),
            Self::LoginRouteRedirect { sanitized_path } => {
                format!("Redirecionado para rota de login ({sanitized_path}).")
            }
            Self::ExpiredSessionPage { indicator } => {
                format!("Sessão expirada detectada na página ({indicator}).")
            }
            Self::PasswordFormAppeared => {
                "Formulário de login/senha exibido — é preciso entrar novamente.".to_string()
            }
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageAuthSnapshot {
    pub current_url: String,
    pub http_status: Option<u16>,
    pub has_visible_password_input: bool,
    pub has_login_form_context: bool,
    pub page_title: String,
    pub visible_alert_text: String,
    pub explicit_session_state: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WakeProbeResult {
    Healthy,
    LoginRequired(LoginRequiredReason),
    Failed(String),
}

/// Remove query string e fragmento de uma URL antes de gravá-la em histórico local ou notificações.
pub fn sanitize_url_for_history(raw_url: &str) -> String {
    match Url::parse(raw_url) {
        Ok(url) => {
            let path = url.path();
            if path.is_empty() {
                "/".to_string()
            } else {
                path.to_string()
            }
        }
        Err(_) => "/".to_string(),
    }
}

pub fn is_recoverable_http_status(status: u16) -> bool {
    status == 408 || status == 429 || (500..=599).contains(&status)
}

pub fn is_login_route_url(raw_url: &str) -> bool {
    let Ok(url) = Url::parse(raw_url) else {
        return false;
    };
    let path_lower = url.path().to_ascii_lowercase();
    let segments: Vec<&str> = path_lower
        .split('/')
        .filter(|seg| !seg.is_empty())
        .collect();

    if segments.iter().any(|seg| {
        matches!(
            *seg,
            "login" | "signin" | "sign-in" | "log-in" | "reauth" | "session-expired"
        )
    }) {
        return true;
    }

    if path_lower.contains("/auth/login")
        || path_lower.contains("/session/expired")
        || path_lower.contains("/oauth/authorize")
        || path_lower.contains("/sso/login")
    {
        return true;
    }

    if let Some(query) = url.query() {
        let q = query.to_ascii_lowercase();
        if q.contains("session_expired")
            || q.contains("login_required")
            || q.contains("reauth=1")
            || q.contains("reauth=true")
            || q.contains("expired=1")
            || q.contains("expired=true")
            || q.contains("reason=session_expired")
            || q.contains("reason=expired")
        {
            return true;
        }
    }

    false
}

/// Detecta se a página atual indica necessidade de novo login sem causar falsos positivos
/// em jogos públicos (ex.: Evolve Idle, Trimps) nem expor comandos internos do hub.
pub fn detect_login_required(
    original_url: &str,
    had_healthy_load: bool,
    snapshot: &PageAuthSnapshot,
) -> Option<LoginRequiredReason> {
    if snapshot.http_status == Some(401) {
        return Some(LoginRequiredReason::HttpUnauthorized);
    }

    if let Some(explicit) = snapshot.explicit_session_state.as_deref() {
        if explicit.trim().eq_ignore_ascii_case("login_required")
            || explicit.trim().eq_ignore_ascii_case("session_expired")
        {
            return Some(LoginRequiredReason::ExpiredSessionPage {
                indicator: explicit.trim().to_string(),
            });
        }
    }

    let combined_text = format!(
        "{} {}",
        snapshot.page_title.to_ascii_lowercase(),
        snapshot.visible_alert_text.to_ascii_lowercase()
    );
    const EXPIRED_PHRASES: &[&str] = &[
        "session expired",
        "sessão expirada",
        "sessao expirada",
        "login required",
        "faça login novamente",
        "faca login novamente",
        "entrar novamente",
        "please sign in again",
        "your session has expired",
        "sua sessão expirou",
        "sua sessao expirou",
    ];
    for phrase in EXPIRED_PHRASES {
        if combined_text.contains(phrase) {
            return Some(LoginRequiredReason::ExpiredSessionPage {
                indicator: (*phrase).to_string(),
            });
        }
    }

    let current_is_login_route = is_login_route_url(&snapshot.current_url);
    let original_is_login_route = is_login_route_url(original_url);

    if current_is_login_route && (!original_is_login_route || had_healthy_load) {
        return Some(LoginRequiredReason::LoginRouteRedirect {
            sanitized_path: sanitize_url_for_history(&snapshot.current_url),
        });
    }

    if snapshot.has_visible_password_input
        && snapshot.has_login_form_context
        && (had_healthy_load || !original_is_login_route)
    {
        return Some(LoginRequiredReason::PasswordFormAppeared);
    }

    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryAction {
    ScheduleRetry {
        account_id: Uuid,
        token: u64,
        attempt: u32,
        max_attempts: u32,
        delay_ms: u64,
    },
    CancelTimer {
        account_id: Uuid,
    },
    ReloadSession {
        account_id: Uuid,
        attempt: u32,
        max_attempts: u32,
    },
    /// Recria a WebView limpa no mesmo perfil (ex.: após desconexão prolongada).
    ReopenSession {
        account_id: Uuid,
    },
    ProbeSessionHealth {
        account_id: Uuid,
    },
    RecordEvent(NewSessionEvent),
    EmitNotification(NotificationRequest),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionHealthSnapshot {
    pub account_id: Uuid,
    pub state: SessionHealthState,
    pub status_key: String,
    pub display_label: String,
    pub needs_attention: bool,
    pub is_reconnecting: bool,
    pub attempt: u32,
    pub max_attempts: u32,
    pub next_retry_delay_ms: Option<u64>,
    pub last_error: Option<String>,
    pub last_http_status: Option<u16>,
    pub had_healthy_load: bool,
}

#[derive(Debug, Clone)]
struct SessionRuntime {
    account_id: Uuid,
    game_name: String,
    account_name: String,
    original_url: String,
    data_store_uuid: Uuid,
    state: SessionHealthState,
    attempt_count: u32,
    waiting_for_timer: bool,
    in_flight_attempt: bool,
    timer_token: u64,
    had_healthy_load: bool,
    last_error: Option<String>,
    last_http_status: Option<u16>,
    next_retry_delay_ms: Option<u64>,
    /// Quando a sessão foi aberta nesta execução (segundos Unix); `None` com ela encerrada.
    /// Reconexões automáticas e o despertar do Mac não mexem aqui: é a mesma sessão.
    opened_at: Option<i64>,
    /// Última recarga para liberar RAM, manual ou automática.
    ram_reloaded_at: Option<i64>,
    /// Último heartbeat JS respondido com sucesso (segundos Unix).
    last_heartbeat_ok_at: Option<i64>,
    /// Início da falha contínua atual (segundos Unix), para detectar queda prolongada.
    disconnected_since: Option<i64>,
    /// Evita disparar reabertura por queda prolongada repetidamente no mesmo incidente.
    prolonged_reopen_triggered: bool,
}

impl SessionRuntime {
    fn make_event(
        &self,
        event_kind: SessionEventKind,
        detail: impl Into<String>,
        attempt_number: Option<u32>,
        max_attempts: Option<u32>,
        backoff_ms: Option<u64>,
        now: i64,
    ) -> NewSessionEvent {
        NewSessionEvent {
            account_id: self.account_id,
            game_name: self.game_name.clone(),
            account_name: self.account_name.clone(),
            data_store_uuid: self.data_store_uuid,
            event_kind,
            detail: detail.into(),
            attempt_number,
            max_attempts,
            backoff_ms,
            created_at: now,
        }
    }

    fn snapshot(&self, max_attempts: u32) -> SessionHealthSnapshot {
        SessionHealthSnapshot {
            account_id: self.account_id,
            state: self.state.clone(),
            status_key: self.state.status_key().to_string(),
            display_label: self.state.display_label(),
            needs_attention: self.state.needs_attention(),
            is_reconnecting: self.state.is_reconnecting(),
            attempt: self.attempt_count,
            max_attempts,
            next_retry_delay_ms: self.next_retry_delay_ms,
            last_error: self.last_error.clone(),
            last_http_status: self.last_http_status,
            had_healthy_load: self.had_healthy_load,
        }
    }
}

pub struct RecoveryManager {
    config: RecoveryConfig,
    sessions: HashMap<Uuid, SessionRuntime>,
    cancelled_retries_count: u64,
    wake_reevaluations_count: u64,
    last_wake_at: Option<i64>,
}

impl RecoveryManager {
    pub fn new(config: RecoveryConfig) -> Self {
        Self {
            config,
            sessions: HashMap::new(),
            cancelled_retries_count: 0,
            wake_reevaluations_count: 0,
            last_wake_at: None,
        }
    }

    pub fn config(&self) -> &RecoveryConfig {
        &self.config
    }

    pub fn update_policy(
        &mut self,
        auto_reopen_enabled: bool,
        freeze_timeout_secs: u64,
        disconnect_reopen_secs: u64,
    ) {
        self.config.auto_reopen_enabled = auto_reopen_enabled;
        self.config.freeze_timeout_secs = clamp_freeze_timeout_secs(freeze_timeout_secs);
        self.config.disconnect_reopen_secs = clamp_disconnect_reopen_secs(disconnect_reopen_secs);
    }

    pub fn cancelled_retries_count(&self) -> u64 {
        self.cancelled_retries_count
    }

    pub fn wake_reevaluations_count(&self) -> u64 {
        self.wake_reevaluations_count
    }

    pub fn last_wake_at(&self) -> Option<i64> {
        self.last_wake_at
    }

    /// Abre a sessão (ou atualiza os nomes de uma já aberta). Só uma sessão nova ou reaberta
    /// depois de encerrada marca `now` como abertura.
    pub fn register_active_session(&mut self, account: &AccountProfile, game_name: &str, now: i64) {
        if let Some(existing) = self.sessions.get_mut(&account.id) {
            existing.game_name = game_name.to_string();
            existing.account_name = account.account_name.clone();
            existing.original_url = account.url.clone();
            existing.data_store_uuid = account.data_store_uuid;
            if existing.state == SessionHealthState::Closed {
                existing.opened_at = Some(now);
                existing.state = SessionHealthState::Connecting;
                existing.attempt_count = 0;
                existing.waiting_for_timer = false;
                existing.in_flight_attempt = false;
                existing.had_healthy_load = false;
                existing.last_error = None;
                existing.last_http_status = None;
                existing.next_retry_delay_ms = None;
                existing.last_heartbeat_ok_at = Some(now);
                existing.disconnected_since = None;
                existing.prolonged_reopen_triggered = false;
                existing.timer_token = existing.timer_token.wrapping_add(1);
            }
            return;
        }

        self.sessions.insert(
            account.id,
            SessionRuntime {
                account_id: account.id,
                game_name: game_name.to_string(),
                account_name: account.account_name.clone(),
                original_url: account.url.clone(),
                data_store_uuid: account.data_store_uuid,
                state: SessionHealthState::Connecting,
                attempt_count: 0,
                waiting_for_timer: false,
                in_flight_attempt: false,
                timer_token: 0,
                had_healthy_load: false,
                last_error: None,
                last_http_status: None,
                next_retry_delay_ms: None,
                opened_at: Some(now),
                ram_reloaded_at: None,
                last_heartbeat_ok_at: Some(now),
                disconnected_since: None,
                prolonged_reopen_triggered: false,
            },
        );
    }

    /// Abertura da sessão nesta execução (segundos Unix), se ela está aberta.
    pub fn session_opened_at(&self, account_id: Uuid) -> Option<i64> {
        self.sessions
            .get(&account_id)
            .filter(|rt| rt.state != SessionHealthState::Closed)
            .and_then(|rt| rt.opened_at)
    }

    pub fn note_ram_reload(&mut self, account_id: Uuid, now: i64) {
        if let Some(rt) = self.sessions.get_mut(&account_id) {
            rt.ram_reloaded_at = Some(now);
        }
    }

    /// A recarga automática de RAM espera `min_age_secs` desde a abertura **e** desde a última
    /// recarga: há jogos que continuam acima do limite logo depois de recarregar.
    pub fn ram_reload_due(&self, account_id: Uuid, now: i64, min_age_secs: i64) -> bool {
        let Some(opened_at) = self.session_opened_at(account_id) else {
            return false;
        };
        let last_reload = self
            .sessions
            .get(&account_id)
            .and_then(|rt| rt.ram_reloaded_at)
            .unwrap_or(opened_at);
        now - opened_at.max(last_reload) >= min_age_secs
    }

    pub fn set_last_http_status(&mut self, account_id: Uuid, status: Option<u16>) {
        if let Some(rt) = self.sessions.get_mut(&account_id) {
            rt.last_http_status = status;
        }
    }

    pub fn last_http_status(&self, account_id: Uuid) -> Option<u16> {
        self.sessions
            .get(&account_id)
            .and_then(|rt| rt.last_http_status)
    }

    pub fn had_healthy_load(&self, account_id: Uuid) -> bool {
        self.sessions
            .get(&account_id)
            .is_some_and(|rt| rt.had_healthy_load)
    }

    pub fn original_url(&self, account_id: Uuid) -> Option<&str> {
        self.sessions
            .get(&account_id)
            .map(|rt| rt.original_url.as_str())
    }

    pub fn is_session_active(&self, account_id: Uuid) -> bool {
        self.sessions
            .get(&account_id)
            .is_some_and(|rt| rt.state != SessionHealthState::Closed)
    }

    pub fn health_snapshot(&self, account_id: Uuid) -> SessionHealthSnapshot {
        let max_attempts = self.config.max_attempts();
        match self.sessions.get(&account_id) {
            Some(rt) => rt.snapshot(max_attempts),
            None => SessionHealthSnapshot {
                account_id,
                state: SessionHealthState::Closed,
                status_key: "closed".to_string(),
                display_label: "Encerrada".to_string(),
                needs_attention: false,
                is_reconnecting: false,
                attempt: 0,
                max_attempts,
                next_retry_delay_ms: None,
                last_error: None,
                last_http_status: None,
                had_healthy_load: false,
            },
        }
    }

    pub fn attention_count(&self) -> usize {
        self.sessions
            .values()
            .filter(|rt| rt.state.needs_attention())
            .count()
    }

    pub fn reconnecting_count(&self) -> usize {
        self.sessions
            .values()
            .filter(|rt| rt.state.is_reconnecting())
            .count()
    }

    pub fn on_navigation_finished(
        &mut self,
        account_id: Uuid,
        snapshot: &PageAuthSnapshot,
        now: i64,
    ) -> Vec<RecoveryAction> {
        let Some(rt) = self.sessions.get(&account_id) else {
            return Vec::new();
        };
        if rt.state == SessionHealthState::Closed {
            return Vec::new();
        }

        if let Some(status) = snapshot.http_status {
            if is_recoverable_http_status(status) {
                return self.on_recoverable_failure(
                    account_id,
                    FailureKind::HttpServerError(status),
                    format!("HTTP {status}"),
                    now,
                );
            }
        }

        if let Some(reason) = detect_login_required(&rt.original_url, rt.had_healthy_load, snapshot)
        {
            return self.on_login_required(account_id, reason, now);
        }

        let max_attempts = self.config.max_attempts();
        let rt = self.sessions.get_mut(&account_id).expect("checked above");
        let prev_state = rt.state.clone();
        let prev_attempt = rt.attempt_count;
        let had_timer = rt.waiting_for_timer;

        rt.state = SessionHealthState::Active;
        rt.had_healthy_load = true;
        rt.attempt_count = 0;
        rt.waiting_for_timer = false;
        rt.in_flight_attempt = false;
        rt.next_retry_delay_ms = None;
        rt.last_error = None;
        rt.last_heartbeat_ok_at = Some(now);
        rt.disconnected_since = None;
        rt.prolonged_reopen_triggered = false;
        if let Some(status) = snapshot.http_status {
            rt.last_http_status = Some(status);
        }

        let mut actions = Vec::new();
        if had_timer {
            rt.timer_token = rt.timer_token.wrapping_add(1);
            actions.push(RecoveryAction::CancelTimer { account_id });
        }

        match prev_state {
            SessionHealthState::Reconnecting { .. } => {
                let attempt_num = prev_attempt.max(1);
                actions.push(RecoveryAction::RecordEvent(rt.make_event(
                    SessionEventKind::Recovered,
                    format!(
                        "Sessão recuperada automaticamente na tentativa {attempt_num}/{max_attempts} no mesmo perfil."
                    ),
                    Some(attempt_num),
                    Some(max_attempts),
                    None,
                    now,
                )));
            }
            SessionHealthState::AttentionRequired {
                kind: AttentionKind::LoginRequired,
                ..
            } => {
                actions.push(RecoveryAction::RecordEvent(rt.make_event(
                    SessionEventKind::Recovered,
                    "Sessão restabelecida após novo login no mesmo perfil.",
                    None,
                    None,
                    None,
                    now,
                )));
            }
            SessionHealthState::AttentionRequired {
                kind: AttentionKind::ReconnectExhausted,
                ..
            } => {
                actions.push(RecoveryAction::RecordEvent(rt.make_event(
                    SessionEventKind::Recovered,
                    "Sessão restabelecida após intervenção manual ou retomada.",
                    None,
                    None,
                    None,
                    now,
                )));
            }
            _ => {}
        }

        actions
    }

    pub fn on_recoverable_failure(
        &mut self,
        account_id: Uuid,
        failure_kind: FailureKind,
        detail: impl Into<String>,
        now: i64,
    ) -> Vec<RecoveryAction> {
        let Some(rt) = self.sessions.get_mut(&account_id) else {
            return Vec::new();
        };

        if rt.state == SessionHealthState::Closed {
            return Vec::new();
        }

        // Se já estamos aguardando um timer agendado para uma tentativa, ignora erros secundários
        // até a tentativa disparar (evita avançar duas vezes pelo mesmo incidente).
        if rt.waiting_for_timer {
            return Vec::new();
        }

        // Não reinicia loop automático se a sessão já esgotou tentativas ou exige login manual.
        if matches!(rt.state, SessionHealthState::AttentionRequired { .. }) {
            return Vec::new();
        }

        let raw_detail = detail.into();
        let reason = if raw_detail.trim().is_empty() {
            failure_kind.prefix().to_string()
        } else {
            format!("{}: {}", failure_kind.prefix(), raw_detail.trim())
        };

        let mut actions = Vec::new();
        let max_attempts = self.config.max_attempts();
        let is_initial_drop = !rt.in_flight_attempt && rt.attempt_count == 0;
        rt.in_flight_attempt = false;
        rt.last_error = Some(reason.clone());
        if rt.disconnected_since.is_none() {
            rt.disconnected_since = Some(now);
            rt.prolonged_reopen_triggered = false;
        }

        if is_initial_drop {
            actions.push(RecoveryAction::RecordEvent(rt.make_event(
                SessionEventKind::Disconnected,
                reason.clone(),
                None,
                Some(max_attempts),
                None,
                now,
            )));
        }

        let next_attempt = rt.attempt_count + 1;
        if let Some(delay_ms) = self.config.delay_for_attempt(next_attempt) {
            rt.attempt_count = next_attempt;
            rt.waiting_for_timer = true;
            rt.next_retry_delay_ms = Some(delay_ms);
            rt.timer_token = rt.timer_token.wrapping_add(1);
            let token = rt.timer_token;
            rt.state = SessionHealthState::Reconnecting {
                attempt: next_attempt,
                max_attempts,
                delay_ms,
                reason,
            };
            actions.push(RecoveryAction::ScheduleRetry {
                account_id,
                token,
                attempt: next_attempt,
                max_attempts,
                delay_ms,
            });
        } else {
            rt.waiting_for_timer = false;
            rt.next_retry_delay_ms = None;
            rt.timer_token = rt.timer_token.wrapping_add(1);
            rt.state = SessionHealthState::AttentionRequired {
                kind: AttentionKind::ReconnectExhausted,
                reason: reason.clone(),
            };
            let exhausted_msg = format!(
                "Tentativas automáticas esgotadas ({max_attempts}/{max_attempts}): {reason}"
            );
            actions.push(RecoveryAction::RecordEvent(rt.make_event(
                SessionEventKind::ReconnectExhausted,
                exhausted_msg.clone(),
                Some(max_attempts),
                Some(max_attempts),
                None,
                now,
            )));
            actions.push(RecoveryAction::EmitNotification(NotificationRequest {
                account_id: Some(rt.account_id),
                game_name: rt.game_name.clone(),
                account_name: rt.account_name.clone(),
                data_store_uuid: Some(rt.data_store_uuid),
                kind: NotificationKind::ReconnectExhausted,
                sound_kind: AlertSoundKind::Default,
                title: "Idle Hub — Atenção necessária".to_string(),
                subtitle: format!("{} · {}", rt.game_name, rt.account_name),
                body: format!(
                    "Não foi possível reconectar após {max_attempts} tentativas automáticas. Abra a conta para verificar."
                ),
                created_at: now,
            }));
        }

        actions
    }

    pub fn on_retry_timer_fired(
        &mut self,
        account_id: Uuid,
        token: u64,
        now: i64,
    ) -> Vec<RecoveryAction> {
        let Some(rt) = self.sessions.get_mut(&account_id) else {
            return Vec::new();
        };

        // Cancela silenciosamente se a sessão foi encerrada ou o token ficou obsoleto.
        if rt.state == SessionHealthState::Closed
            || !rt.waiting_for_timer
            || rt.timer_token != token
        {
            return Vec::new();
        }

        let max_attempts = self.config.max_attempts();
        let attempt = rt.attempt_count;
        let delay_ms = rt.next_retry_delay_ms;

        rt.waiting_for_timer = false;
        rt.in_flight_attempt = true;
        rt.next_retry_delay_ms = None;

        let detail = match delay_ms {
            Some(ms) => format!(
                "Tentativa automática {attempt}/{max_attempts} após espera de {} no mesmo perfil.",
                format_backoff_duration(ms)
            ),
            None => format!("Tentativa automática {attempt}/{max_attempts} no mesmo perfil."),
        };

        vec![
            RecoveryAction::RecordEvent(rt.make_event(
                SessionEventKind::ReconnectAttempt,
                detail,
                Some(attempt),
                Some(max_attempts),
                delay_ms,
                now,
            )),
            RecoveryAction::ReloadSession {
                account_id,
                attempt,
                max_attempts,
            },
        ]
    }

    pub fn on_login_required(
        &mut self,
        account_id: Uuid,
        reason: LoginRequiredReason,
        now: i64,
    ) -> Vec<RecoveryAction> {
        let Some(rt) = self.sessions.get_mut(&account_id) else {
            return Vec::new();
        };
        if rt.state == SessionHealthState::Closed {
            return Vec::new();
        }

        let already_login_required = matches!(
            rt.state,
            SessionHealthState::AttentionRequired {
                kind: AttentionKind::LoginRequired,
                ..
            }
        );

        let had_timer = rt.waiting_for_timer;
        let reason_text = reason.describe();

        rt.waiting_for_timer = false;
        rt.in_flight_attempt = false;
        rt.attempt_count = 0;
        rt.next_retry_delay_ms = None;
        rt.timer_token = rt.timer_token.wrapping_add(1);
        rt.last_error = Some(reason_text.clone());
        rt.state = SessionHealthState::AttentionRequired {
            kind: AttentionKind::LoginRequired,
            reason: reason_text.clone(),
        };

        let mut actions = Vec::new();
        if had_timer {
            actions.push(RecoveryAction::CancelTimer { account_id });
        }

        if !already_login_required {
            actions.push(RecoveryAction::RecordEvent(rt.make_event(
                SessionEventKind::LoginRequired,
                reason_text.clone(),
                None,
                None,
                None,
                now,
            )));
            actions.push(RecoveryAction::EmitNotification(NotificationRequest {
                account_id: Some(rt.account_id),
                game_name: rt.game_name.clone(),
                account_name: rt.account_name.clone(),
                data_store_uuid: Some(rt.data_store_uuid),
                kind: NotificationKind::LoginRequired,
                sound_kind: AlertSoundKind::Default,
                title: "Idle Hub — Login necessário".to_string(),
                subtitle: format!("{} · {}", rt.game_name, rt.account_name),
                body: format!("É preciso entrar novamente nesta conta. {reason_text}"),
                created_at: now,
            }));
        }

        actions
    }

    pub fn on_manual_retry(&mut self, account_id: Uuid, now: i64) -> Vec<RecoveryAction> {
        let Some(rt) = self.sessions.get_mut(&account_id) else {
            return Vec::new();
        };
        if rt.state == SessionHealthState::Closed {
            return Vec::new();
        }

        let max_attempts = self.config.max_attempts();
        let had_timer = rt.waiting_for_timer;
        rt.waiting_for_timer = false;
        rt.in_flight_attempt = true;
        rt.attempt_count = 0;
        rt.next_retry_delay_ms = None;
        rt.timer_token = rt.timer_token.wrapping_add(1);
        rt.state = SessionHealthState::Connecting;

        let mut actions = Vec::new();
        if had_timer {
            actions.push(RecoveryAction::CancelTimer { account_id });
        }
        actions.push(RecoveryAction::RecordEvent(rt.make_event(
            SessionEventKind::ReconnectAttempt,
            "Reconexão manual solicitada pelo usuário no mesmo perfil.",
            Some(1),
            Some(max_attempts),
            Some(0),
            now,
        )));
        actions.push(RecoveryAction::ReloadSession {
            account_id,
            attempt: 1,
            max_attempts,
        });
        actions
    }

    pub fn on_session_closed(&mut self, account_id: Uuid, now: i64) -> Vec<RecoveryAction> {
        let Some(rt) = self.sessions.get_mut(&account_id) else {
            return Vec::new();
        };

        let had_pending_retry =
            rt.waiting_for_timer || matches!(rt.state, SessionHealthState::Reconnecting { .. });
        let pending_attempt = rt.attempt_count;
        let max_attempts = self.config.max_attempts();

        rt.state = SessionHealthState::Closed;
        rt.opened_at = None;
        rt.last_heartbeat_ok_at = None;
        rt.disconnected_since = None;
        rt.prolonged_reopen_triggered = false;
        rt.waiting_for_timer = false;
        rt.in_flight_attempt = false;
        rt.attempt_count = 0;
        rt.next_retry_delay_ms = None;
        rt.timer_token = rt.timer_token.wrapping_add(1);

        let mut actions = Vec::new();
        if had_pending_retry {
            self.cancelled_retries_count += 1;
            actions.push(RecoveryAction::CancelTimer { account_id });
            actions.push(RecoveryAction::RecordEvent(rt.make_event(
                SessionEventKind::ReconnectCancelled,
                format!(
                    "Tentativa pendente ({pending_attempt}/{max_attempts}) cancelada ao encerrar a sessão."
                ),
                Some(pending_attempt),
                Some(max_attempts),
                None,
                now,
            )));
        }
        actions
    }

    pub fn on_session_deleted(&mut self, account_id: Uuid) -> Vec<RecoveryAction> {
        if let Some(rt) = self.sessions.remove(&account_id) {
            if rt.waiting_for_timer || matches!(rt.state, SessionHealthState::Reconnecting { .. }) {
                self.cancelled_retries_count += 1;
                return vec![RecoveryAction::CancelTimer { account_id }];
            }
        }
        Vec::new()
    }

    pub fn on_app_shutdown(&mut self) -> Vec<RecoveryAction> {
        let mut actions = Vec::new();
        for rt in self.sessions.values_mut() {
            let had_pending =
                rt.waiting_for_timer || matches!(rt.state, SessionHealthState::Reconnecting { .. });
            rt.state = SessionHealthState::Closed;
            rt.opened_at = None;
            rt.waiting_for_timer = false;
            rt.in_flight_attempt = false;
            rt.next_retry_delay_ms = None;
            rt.timer_token = rt.timer_token.wrapping_add(1);
            if had_pending {
                self.cancelled_retries_count += 1;
                actions.push(RecoveryAction::CancelTimer {
                    account_id: rt.account_id,
                });
            }
        }
        actions
    }

    /// Reavalia todas as sessões ativas ao acordar da suspensão (`NSWorkspaceDidWakeNotification`).
    pub fn on_system_wake(&mut self, now: i64) -> Vec<RecoveryAction> {
        self.wake_reevaluations_count += 1;
        self.last_wake_at = Some(now);

        let max_attempts = self.config.max_attempts();
        let mut active_ids: Vec<Uuid> = self
            .sessions
            .values()
            .filter(|rt| rt.state != SessionHealthState::Closed)
            .map(|rt| rt.account_id)
            .collect();
        active_ids.sort();

        let mut actions = Vec::new();
        for account_id in active_ids {
            let Some(rt) = self.sessions.get_mut(&account_id) else {
                continue;
            };

            actions.push(RecoveryAction::RecordEvent(rt.make_event(
                SessionEventKind::WakeReevaluation,
                "Mac acordou da suspensão — reavaliando saúde da sessão ativa.",
                None,
                None,
                None,
                now,
            )));

            match rt.state {
                SessionHealthState::Reconnecting { .. } => {
                    rt.waiting_for_timer = false;
                    rt.in_flight_attempt = true;
                    rt.next_retry_delay_ms = None;
                    rt.timer_token = rt.timer_token.wrapping_add(1);
                    let attempt = rt.attempt_count.max(1);
                    actions.push(RecoveryAction::CancelTimer { account_id });
                    actions.push(RecoveryAction::RecordEvent(rt.make_event(
                        SessionEventKind::ReconnectAttempt,
                        format!(
                            "Tentativa {attempt}/{max_attempts} disparada imediatamente após retomada da suspensão."
                        ),
                        Some(attempt),
                        Some(max_attempts),
                        Some(0),
                        now,
                    )));
                    actions.push(RecoveryAction::ReloadSession {
                        account_id,
                        attempt,
                        max_attempts,
                    });
                }
                SessionHealthState::AttentionRequired {
                    kind: AttentionKind::ReconnectExhausted,
                    ..
                } => {
                    // Após suspensão, a rede pode ter voltado: reinicia verificação limpa.
                    rt.state = SessionHealthState::Connecting;
                    rt.attempt_count = 0;
                    rt.waiting_for_timer = false;
                    rt.in_flight_attempt = true;
                    rt.next_retry_delay_ms = None;
                    rt.timer_token = rt.timer_token.wrapping_add(1);
                    actions.push(RecoveryAction::RecordEvent(rt.make_event(
                        SessionEventKind::ReconnectAttempt,
                        "Reavaliando sessão esgotada após retomada da suspensão.",
                        Some(1),
                        Some(max_attempts),
                        Some(0),
                        now,
                    )));
                    actions.push(RecoveryAction::ReloadSession {
                        account_id,
                        attempt: 1,
                        max_attempts,
                    });
                }
                SessionHealthState::Active
                | SessionHealthState::Connecting
                | SessionHealthState::AttentionRequired {
                    kind: AttentionKind::LoginRequired,
                    ..
                } => {
                    actions.push(RecoveryAction::ProbeSessionHealth { account_id });
                }
                SessionHealthState::Closed => {}
            }
        }

        actions
    }

    pub fn on_wake_probe_result(
        &mut self,
        account_id: Uuid,
        result: WakeProbeResult,
        now: i64,
    ) -> Vec<RecoveryAction> {
        let Some(rt) = self.sessions.get_mut(&account_id) else {
            return Vec::new();
        };
        if rt.state == SessionHealthState::Closed {
            return Vec::new();
        }

        match result {
            WakeProbeResult::Healthy => {
                let was_attention =
                    matches!(rt.state, SessionHealthState::AttentionRequired { .. });
                rt.state = SessionHealthState::Active;
                rt.had_healthy_load = true;
                rt.last_error = None;
                if was_attention {
                    vec![RecoveryAction::RecordEvent(rt.make_event(
                        SessionEventKind::Recovered,
                        "Sessão confirmada saudável após retomada da suspensão.",
                        None,
                        None,
                        None,
                        now,
                    ))]
                } else {
                    Vec::new()
                }
            }
            WakeProbeResult::LoginRequired(reason) => {
                self.on_login_required(account_id, reason, now)
            }
            WakeProbeResult::Failed(detail) => {
                self.on_recoverable_failure(account_id, FailureKind::WakeCheckFailed, detail, now)
            }
        }
    }

    /// Registra resposta bem-sucedida do heartbeat JS de uma aba ativa.
    pub fn on_heartbeat_ok(&mut self, account_id: Uuid, now: i64) {
        if let Some(rt) = self.sessions.get_mut(&account_id) {
            if rt.state != SessionHealthState::Closed {
                rt.last_heartbeat_ok_at = Some(now);
            }
        }
    }

    /// Trata detecção de página congelada (sem resposta ao heartbeat por `stalled_secs`).
    pub fn on_freeze_detected(
        &mut self,
        account_id: Uuid,
        stalled_secs: u64,
        now: i64,
    ) -> Vec<RecoveryAction> {
        let Some(rt) = self.sessions.get_mut(&account_id) else {
            return Vec::new();
        };
        if rt.state == SessionHealthState::Closed
            || matches!(
                rt.state,
                SessionHealthState::AttentionRequired {
                    kind: AttentionKind::LoginRequired,
                    ..
                }
            )
        {
            return Vec::new();
        }

        let max_attempts = self.config.max_attempts();
        let detail = format!(
            "Página sem resposta ao heartbeat por {stalled_secs}s (limiar configurado: {}s).",
            self.config.freeze_timeout_secs
        );
        rt.last_heartbeat_ok_at = Some(now);
        rt.last_error = Some(detail.clone());

        let mut actions = vec![RecoveryAction::RecordEvent(rt.make_event(
            SessionEventKind::FreezeDetected,
            detail,
            None,
            Some(max_attempts),
            None,
            now,
        ))];

        if self.config.auto_reopen_enabled {
            let had_timer = rt.waiting_for_timer;
            rt.waiting_for_timer = false;
            rt.in_flight_attempt = true;
            rt.attempt_count = 0;
            rt.next_retry_delay_ms = None;
            rt.timer_token = rt.timer_token.wrapping_add(1);
            rt.state = SessionHealthState::Connecting;
            if had_timer {
                actions.push(RecoveryAction::CancelTimer { account_id });
            }
            actions.push(RecoveryAction::ReloadSession {
                account_id,
                attempt: 1,
                max_attempts,
            });
        }

        actions
    }

    /// Verifica periodicamente congelamento (heartbeat) e queda prolongada em todas as sessões ativas.
    pub fn check_heartbeat_and_disconnect_timeouts(
        &mut self,
        now: i64,
        heartbeat_ok_at: &HashMap<Uuid, i64>,
    ) -> Vec<RecoveryAction> {
        let freeze_limit = self.config.freeze_timeout_secs as i64;
        let disconnect_limit = self.config.disconnect_reopen_secs as i64;
        let auto_reopen = self.config.auto_reopen_enabled;

        let mut account_ids: Vec<Uuid> = self.sessions.keys().copied().collect();
        account_ids.sort();

        let mut actions = Vec::new();
        for account_id in account_ids {
            let Some(rt) = self.sessions.get_mut(&account_id) else {
                continue;
            };
            if rt.state == SessionHealthState::Closed {
                continue;
            }

            // 1. Freeze por falta de resposta ao heartbeat em sessões ativas.
            if rt.state == SessionHealthState::Active {
                let last_ok = heartbeat_ok_at
                    .get(&account_id)
                    .copied()
                    .or(rt.last_heartbeat_ok_at)
                    .or(rt.opened_at)
                    .unwrap_or(now);
                let elapsed = now.saturating_sub(last_ok);
                if elapsed >= freeze_limit {
                    actions.extend(self.on_freeze_detected(account_id, elapsed as u64, now));
                    continue;
                }
            }

            // 2. Desconexão prolongada: reabertura limpa da WebView quando habilitada.
            let is_disconnected = matches!(
                rt.state,
                SessionHealthState::Reconnecting { .. }
                    | SessionHealthState::AttentionRequired {
                        kind: AttentionKind::ReconnectExhausted,
                        ..
                    }
            );
            if is_disconnected && auto_reopen && !rt.prolonged_reopen_triggered {
                if let Some(since) = rt.disconnected_since {
                    let down_secs = now.saturating_sub(since);
                    if down_secs >= disconnect_limit {
                        let had_timer = rt.waiting_for_timer;
                        rt.prolonged_reopen_triggered = true;
                        rt.waiting_for_timer = false;
                        rt.in_flight_attempt = true;
                        rt.attempt_count = 0;
                        rt.next_retry_delay_ms = None;
                        rt.timer_token = rt.timer_token.wrapping_add(1);
                        rt.disconnected_since = Some(now);
                        rt.last_heartbeat_ok_at = Some(now);
                        rt.state = SessionHealthState::Connecting;
                        if had_timer {
                            actions.push(RecoveryAction::CancelTimer { account_id });
                        }
                        actions.push(RecoveryAction::RecordEvent(rt.make_event(
                            SessionEventKind::ProlongedDisconnect,
                            format!(
                                "Sessão desconectada por {down_secs}s (limiar {}s) — reabrindo sessão limpa no mesmo perfil.",
                                self.config.disconnect_reopen_secs
                            ),
                            None,
                            None,
                            None,
                            now,
                        )));
                        actions.push(RecoveryAction::ReopenSession { account_id });
                    }
                }
            }
        }

        actions
    }
}

pub fn format_backoff_duration(ms: u64) -> String {
    if ms >= 1_000 && ms.is_multiple_of(1_000) {
        format!("{}s", ms / 1_000)
    } else if ms >= 1_000 {
        format!("{:.1}s", ms as f64 / 1_000.0)
    } else {
        format!("{ms}ms")
    }
}

/// Tempo de sessão curto, em minutos inteiros: `< 1 min`, `12 min`, `2 h 05`, `3 d 04`.
/// Muda no máximo uma vez por minuto, então a interface só reescreve o texto quando ele muda.
pub fn format_session_elapsed(secs: i64) -> String {
    let minutes = secs.max(0) / 60;
    match minutes {
        0 => "< 1 min".to_string(),
        1..=59 => format!("{minutes} min"),
        60..=1_439 => format!("{} h {:02}", minutes / 60, minutes % 60),
        _ => format!("{} d {:02}", minutes / 1_440, minutes / 60 % 24),
    }
}

/// O mesmo tempo por extenso, para leitores de tela: `sessão aberta há 2 horas e 5 minutos`.
pub fn spoken_session_elapsed(secs: i64) -> String {
    fn unit(n: i64, one: &str, many: &str) -> String {
        format!("{n} {}", if n == 1 { one } else { many })
    }
    fn pair(big: String, n: i64, one: &str, many: &str) -> String {
        match n {
            0 => big,
            n => format!("{big} e {}", unit(n, one, many)),
        }
    }
    let minutes = secs.max(0) / 60;
    let text = match minutes {
        0 => "menos de 1 minuto".to_string(),
        1..=59 => unit(minutes, "minuto", "minutos"),
        60..=1_439 => pair(
            unit(minutes / 60, "hora", "horas"),
            minutes % 60,
            "minuto",
            "minutos",
        ),
        _ => pair(
            unit(minutes / 1_440, "dia", "dias"),
            minutes / 60 % 24,
            "hora",
            "horas",
        ),
    };
    format!("sessão aberta há {text}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notifications::{NotificationSink, RecordingNotificationSink};
    use crate::storage::HubStorage;
    use crate::url_policy::validate_game_url;

    fn make_test_account(url: &str, name: &str) -> AccountProfile {
        AccountProfile {
            id: Uuid::new_v4(),
            group_id: Uuid::new_v4(),
            account_name: name.to_string(),
            url: url.to_string(),
            data_store_uuid: Uuid::new_v4(),
            is_active: true,
            sort_order: 0,
            zoom_percent: crate::settings::DEFAULT_ZOOM_PERCENT,
            is_muted: false,
            custom_tag: None,
            accent_color_idx: None,
            last_voted_at: None,
            created_at: 1_700_000_000,
            updated_at: 1_700_000_000,
        }
    }

    fn healthy_snapshot(url: &str) -> PageAuthSnapshot {
        PageAuthSnapshot {
            current_url: url.to_string(),
            http_status: Some(200),
            has_visible_password_input: false,
            has_login_form_context: false,
            page_title: "Evolve Idle".to_string(),
            visible_alert_text: String::new(),
            explicit_session_state: None,
        }
    }

    #[test]
    fn spaced_backoff_retries_and_recovers_reusing_same_profile() {
        let mut mgr = RecoveryManager::new(RecoveryConfig::new(vec![2_000, 5_000, 15_000]));
        let acc = make_test_account("https://game.example.com/play", "Conta 1");
        mgr.register_active_session(&acc, "Jogo Teste", 0);

        // Carga inicial saudável
        let init = mgr.on_navigation_finished(acc.id, &healthy_snapshot(&acc.url), 100);
        assert!(init.is_empty());
        assert_eq!(
            mgr.health_snapshot(acc.id).state,
            SessionHealthState::Active
        );

        // Queda controlada -> registra disconnected e agenda tentativa 1 após 2000ms
        let fail0 = mgr.on_recoverable_failure(
            acc.id,
            FailureKind::WebContentProcessTerminated,
            "processo encerrado",
            110,
        );
        assert_eq!(fail0.len(), 2);
        assert!(matches!(
            &fail0[0],
            RecoveryAction::RecordEvent(ev)
                if ev.event_kind == SessionEventKind::Disconnected
                    && ev.data_store_uuid == acc.data_store_uuid
        ));
        let token1 = match &fail0[1] {
            RecoveryAction::ScheduleRetry {
                account_id,
                token,
                attempt,
                max_attempts,
                delay_ms,
            } => {
                assert_eq!(*account_id, acc.id);
                assert_eq!(*attempt, 1);
                assert_eq!(*max_attempts, 3);
                assert_eq!(*delay_ms, 2_000);
                *token
            }
            other => panic!("esperado ScheduleRetry, obtido {other:?}"),
        };

        // Erro duplicado enquanto timer 1 ainda aguarda deve ser ignorado
        assert!(mgr
            .on_recoverable_failure(acc.id, FailureKind::Navigation, "duplicado", 111)
            .is_empty());

        // Timer 1 dispara -> registra reconnect_attempt 1/3 e recarrega mesma sessão
        let fire1 = mgr.on_retry_timer_fired(acc.id, token1, 112);
        assert!(matches!(
            &fire1[0],
            RecoveryAction::RecordEvent(ev)
                if ev.event_kind == SessionEventKind::ReconnectAttempt
                    && ev.attempt_number == Some(1)
                    && ev.backoff_ms == Some(2_000)
        ));
        assert!(matches!(
            &fire1[1],
            RecoveryAction::ReloadSession {
                account_id,
                attempt: 1,
                max_attempts: 3
            } if *account_id == acc.id
        ));

        // Tentativa 1 falha -> agenda tentativa 2 após 5000ms (sem duplicar disconnected)
        let fail1 =
            mgr.on_recoverable_failure(acc.id, FailureKind::HttpServerError(503), "HTTP 503", 113);
        assert_eq!(fail1.len(), 1);
        let token2 = match &fail1[0] {
            RecoveryAction::ScheduleRetry {
                attempt: 2,
                delay_ms: 5_000,
                token,
                ..
            } => *token,
            other => panic!("esperado ScheduleRetry 2/5000ms, obtido {other:?}"),
        };

        // Timer 2 dispara e página responde HTTP 200 -> recupera!
        let fire2 = mgr.on_retry_timer_fired(acc.id, token2, 118);
        assert!(matches!(
            &fire2[1],
            RecoveryAction::ReloadSession { attempt: 2, .. }
        ));

        let recovered = mgr.on_navigation_finished(acc.id, &healthy_snapshot(&acc.url), 119);
        assert_eq!(recovered.len(), 1);
        assert!(matches!(
            &recovered[0],
            RecoveryAction::RecordEvent(ev)
                if ev.event_kind == SessionEventKind::Recovered
                    && ev.attempt_number == Some(2)
                    && ev.data_store_uuid == acc.data_store_uuid
        ));
        assert_eq!(
            mgr.health_snapshot(acc.id).state,
            SessionHealthState::Active
        );
    }

    #[test]
    fn exhausting_retries_marks_attention_required_and_emits_notification() {
        let mut mgr = RecoveryManager::new(RecoveryConfig::new(vec![2_000, 5_000, 15_000]));
        let mut sink = RecordingNotificationSink::new();
        let acc = make_test_account("https://game.example.com/play", "Conta 1");
        mgr.register_active_session(&acc, "Jogo Teste", 0);

        let mut actions = mgr.on_recoverable_failure(
            acc.id,
            FailureKind::ProvisionalNavigation,
            "servidor offline",
            200,
        );

        let expected_delays = [2_000u64, 5_000, 15_000];
        for (idx, expected_delay) in expected_delays.iter().enumerate() {
            let sched = actions
                .iter()
                .find_map(|a| match a {
                    RecoveryAction::ScheduleRetry {
                        token,
                        attempt,
                        delay_ms,
                        ..
                    } => Some((*token, *attempt, *delay_ms)),
                    _ => None,
                })
                .expect("deveria agendar tentativa");
            assert_eq!(sched.1, (idx + 1) as u32);
            assert_eq!(sched.2, *expected_delay);

            let _ = mgr.on_retry_timer_fired(acc.id, sched.0, 200 + (idx as i64 + 1) * 10);
            actions = mgr.on_recoverable_failure(
                acc.id,
                FailureKind::ProvisionalNavigation,
                "servidor continua offline",
                201 + (idx as i64 + 1) * 10,
            );
        }

        // Após a 3a tentativa falhar, deve esgotar tentativas e disparar notificação (sem 4a tentativa)
        assert!(
            !actions
                .iter()
                .any(|a| matches!(a, RecoveryAction::ScheduleRetry { .. })),
            "não deve agendar tentativa extra após esgotamento"
        );
        assert!(actions.iter().any(|a| matches!(
            a,
            RecoveryAction::RecordEvent(ev)
                if ev.event_kind == SessionEventKind::ReconnectExhausted
        )));

        for action in &actions {
            if let RecoveryAction::EmitNotification(req) = action {
                sink.dispatch(req);
            }
        }
        assert_eq!(sink.records().len(), 1);
        assert_eq!(sink.records()[0].kind, NotificationKind::ReconnectExhausted);

        let snap = mgr.health_snapshot(acc.id);
        assert!(snap.needs_attention);
        assert_eq!(
            snap.state.attention_kind(),
            Some(AttentionKind::ReconnectExhausted)
        );
        assert_eq!(mgr.attention_count(), 1);
    }

    #[test]
    fn closing_session_cancels_pending_retries_and_ignores_stale_timer() {
        let mut mgr = RecoveryManager::new(RecoveryConfig::new(vec![2_000, 5_000, 15_000]));
        let acc = make_test_account("https://game.example.com/play", "Conta 1");
        mgr.register_active_session(&acc, "Jogo Teste", 0);

        let fail = mgr.on_recoverable_failure(
            acc.id,
            FailureKind::ProvisionalNavigation,
            "queda controlada",
            300,
        );
        let token = fail
            .iter()
            .find_map(|a| match a {
                RecoveryAction::ScheduleRetry { token, .. } => Some(*token),
                _ => None,
            })
            .unwrap();

        let close_actions = mgr.on_session_closed(acc.id, 301);
        assert!(close_actions.iter().any(
            |a| matches!(a, RecoveryAction::CancelTimer { account_id } if *account_id == acc.id)
        ));
        assert!(close_actions.iter().any(|a| matches!(
            a,
            RecoveryAction::RecordEvent(ev) if ev.event_kind == SessionEventKind::ReconnectCancelled
        )));
        assert_eq!(mgr.cancelled_retries_count(), 1);
        assert_eq!(
            mgr.health_snapshot(acc.id).state,
            SessionHealthState::Closed
        );

        // Mesmo se um timer antigo disparar depois de encerrar, nunca recarrega a sessão encerrada.
        let stale_fire = mgr.on_retry_timer_fired(acc.id, token, 305);
        assert!(stale_fire.is_empty());
    }

    #[test]
    fn detects_login_required_without_breaking_public_games() {
        // Jogo público (Evolve Idle): HTTP 200, sem formulário de senha, sem rota de login -> saudável.
        let public_snap = healthy_snapshot("https://pmotschmann.github.io/Evolve/");
        assert_eq!(
            detect_login_required("https://pmotschmann.github.io/Evolve/", true, &public_snap),
            None
        );

        // HTTP 401 -> login obrigatório imediato
        let snap_401 = PageAuthSnapshot {
            current_url: "https://game.example.com/play".into(),
            http_status: Some(401),
            ..Default::default()
        };
        assert_eq!(
            detect_login_required("https://game.example.com/play", false, &snap_401),
            Some(LoginRequiredReason::HttpUnauthorized)
        );

        // Redirecionamento de /play para /login?token=secret -> detecta e sanitiza query string!
        let snap_redirect = PageAuthSnapshot {
            current_url: "https://game.example.com/auth/login?token=supersecret&next=/play".into(),
            http_status: Some(200),
            has_visible_password_input: true,
            has_login_form_context: true,
            page_title: "Entrar".into(),
            visible_alert_text: String::new(),
            explicit_session_state: None,
        };
        let reason =
            detect_login_required("https://game.example.com/play", true, &snap_redirect).unwrap();
        assert_eq!(
            reason,
            LoginRequiredReason::LoginRouteRedirect {
                sanitized_path: "/auth/login".into()
            }
        );
        assert!(!reason.describe().contains("supersecret"));

        // Formulário de senha em SPA após sessão já estar saudável -> detecta login necessário
        let snap_modal = PageAuthSnapshot {
            current_url: "https://game.example.com/play".into(),
            http_status: Some(200),
            has_visible_password_input: true,
            has_login_form_context: true,
            page_title: "Game".into(),
            visible_alert_text: String::new(),
            explicit_session_state: None,
        };
        assert_eq!(
            detect_login_required("https://game.example.com/play", true, &snap_modal),
            Some(LoginRequiredReason::PasswordFormAppeared)
        );

        // Texto explícito de sessão expirada
        let snap_expired = PageAuthSnapshot {
            current_url: "https://game.example.com/play".into(),
            http_status: Some(200),
            page_title: "Sessão expirada".into(),
            ..Default::default()
        };
        assert!(matches!(
            detect_login_required("https://game.example.com/play", true, &snap_expired),
            Some(LoginRequiredReason::ExpiredSessionPage { .. })
        ));
    }

    #[test]
    fn login_required_emits_notification_once_and_recovers_after_relogin() {
        let mut mgr = RecoveryManager::new(RecoveryConfig::default());
        let mut sink = RecordingNotificationSink::new();
        let acc = make_test_account("https://game.example.com/play", "Conta Auth");
        mgr.register_active_session(&acc, "MMO Idle", 0);

        mgr.on_navigation_finished(acc.id, &healthy_snapshot(&acc.url), 400);

        let login_snap = PageAuthSnapshot {
            current_url: "https://game.example.com/login?expired=1".into(),
            http_status: Some(200),
            has_visible_password_input: true,
            has_login_form_context: true,
            page_title: "Login".into(),
            visible_alert_text: "Sessão expirada".into(),
            explicit_session_state: None,
        };
        let actions = mgr.on_navigation_finished(acc.id, &login_snap, 410);
        for a in &actions {
            if let RecoveryAction::EmitNotification(req) = a {
                sink.dispatch(req);
            }
        }
        assert_eq!(sink.records().len(), 1);
        assert_eq!(sink.records()[0].kind, NotificationKind::LoginRequired);
        assert_eq!(
            mgr.health_snapshot(acc.id).state.attention_kind(),
            Some(AttentionKind::LoginRequired)
        );

        // Repetir o carregamento da tela de login não envia notificação duplicada.
        let dup_actions = mgr.on_navigation_finished(acc.id, &login_snap, 415);
        assert!(!dup_actions
            .iter()
            .any(|a| matches!(a, RecoveryAction::EmitNotification(_))));

        // Após usuário autenticar e voltar para /play, sessão volta para Active e grava recovered.
        let back = mgr.on_navigation_finished(acc.id, &healthy_snapshot(&acc.url), 430);
        assert!(back
            .iter()
            .any(|a| matches!(a, RecoveryAction::RecordEvent(ev) if ev.event_kind == SessionEventKind::Recovered)));
        assert_eq!(
            mgr.health_snapshot(acc.id).state,
            SessionHealthState::Active
        );
    }

    #[test]
    fn system_wake_reevaluates_all_active_sessions_and_persists_events_in_sqlite() {
        let mut storage = HubStorage::open_in_memory().unwrap();
        let url = validate_game_url("https://game.example.com/play").unwrap();
        let (group, acc_healthy) = storage
            .create_account_session(&url, Some("Jogo Wake"), Some("Saudável"))
            .unwrap();
        let (_, acc_down) = storage
            .create_account_session(&url, Some("Jogo Wake"), Some("Caiu no Sleep"))
            .unwrap();
        let (_, acc_closed) = storage
            .create_account_session(&url, Some("Jogo Wake"), Some("Encerrada"))
            .unwrap();
        storage.set_account_active(acc_closed.id, false).unwrap();

        let mut mgr = RecoveryManager::new(RecoveryConfig::new(vec![500, 1_000]));
        mgr.register_active_session(&acc_healthy, &group.name, 0);
        mgr.register_active_session(&acc_down, &group.name, 0);
        mgr.register_active_session(&acc_closed, &group.name, 0);
        mgr.on_navigation_finished(acc_healthy.id, &healthy_snapshot(&acc_healthy.url), 500);
        mgr.on_navigation_finished(acc_down.id, &healthy_snapshot(&acc_down.url), 500);
        mgr.on_session_closed(acc_closed.id, 501);

        let wake_actions = mgr.on_system_wake(600);
        assert_eq!(mgr.wake_reevaluations_count(), 1);

        // Deve disparar ProbeSessionHealth apenas para as 2 sessões ativas (nunca para a encerrada)
        let probed: Vec<Uuid> = wake_actions
            .iter()
            .filter_map(|a| match a {
                RecoveryAction::ProbeSessionHealth { account_id } => Some(*account_id),
                _ => None,
            })
            .collect();
        assert_eq!(probed.len(), 2);
        assert!(probed.contains(&acc_healthy.id));
        assert!(probed.contains(&acc_down.id));
        assert!(!probed.contains(&acc_closed.id));

        for action in &wake_actions {
            if let RecoveryAction::RecordEvent(ev) = action {
                storage.record_session_event(ev).unwrap();
            }
        }

        // Sessão saudável continua ativa; sessão que caiu no sleep inicia recuperação espaçada.
        assert!(mgr
            .on_wake_probe_result(acc_healthy.id, WakeProbeResult::Healthy, 601)
            .is_empty());
        let down_actions = mgr.on_wake_probe_result(
            acc_down.id,
            WakeProbeResult::Failed("timeout ao acordar".into()),
            602,
        );
        for action in &down_actions {
            if let RecoveryAction::RecordEvent(ev) = action {
                storage.record_session_event(ev).unwrap();
            }
        }
        assert!(down_actions.iter().any(|a| matches!(
            a,
            RecoveryAction::ScheduleRetry {
                attempt: 1,
                delay_ms: 500,
                ..
            }
        )));

        let saved_events = storage.list_session_events(None, 20).unwrap();
        assert_eq!(saved_events.len(), 3); // 2 wake_reevaluation + 1 disconnected
        assert_eq!(saved_events[0].event_kind, SessionEventKind::Disconnected);
        assert_eq!(saved_events[0].account_id, acc_down.id);
    }

    #[test]
    fn ignores_cancelled_and_policy_interrupted_wk_errors() {
        assert_eq!(
            classify_wk_navigation_error("NSURLErrorDomain", -999, "cancelled"),
            NavigationErrorClass::Ignored
        );
        assert_eq!(
            classify_wk_navigation_error("WebKitErrorDomain", 102, "Frame load interrupted"),
            NavigationErrorClass::Ignored
        );
        assert!(matches!(
            classify_wk_navigation_error("NSURLErrorDomain", -1004, "Could not connect to the server."),
            NavigationErrorClass::Recoverable(msg) if msg.contains("-1004")
        ));
    }

    #[test]
    fn heavy_tab_is_reloaded_for_ram_once_per_interval_not_on_every_check() {
        const FOUR_HOURS: i64 = 4 * 3_600;
        let mut mgr = RecoveryManager::new(RecoveryConfig::new(vec![2_000]));
        let acc = make_test_account("https://game.example.com/play", "Conta 1");
        assert!(!mgr.ram_reload_due(acc.id, FOUR_HOURS, FOUR_HOURS));
        mgr.register_active_session(&acc, "Jogo Teste", 0);

        // 12 h com a aba sempre pesada, verificada a cada 15 s como no app.
        let mut reloads = Vec::new();
        for now in (0..=3 * FOUR_HOURS).step_by(15) {
            if mgr.ram_reload_due(acc.id, now, FOUR_HOURS) {
                mgr.note_ram_reload(acc.id, now);
                reloads.push(now);
            }
        }
        assert_eq!(reloads, [FOUR_HOURS, 2 * FOUR_HOURS, 3 * FOUR_HOURS]);
    }

    #[test]
    fn session_time_starts_at_open_survives_reconnection_and_resets_on_reopen() {
        let mut mgr = RecoveryManager::new(RecoveryConfig::new(vec![2_000, 5_000, 15_000]));
        let acc = make_test_account("https://game.example.com/play", "Conta 1");
        mgr.register_active_session(&acc, "Jogo Teste", 1_000);
        assert_eq!(mgr.session_opened_at(acc.id), Some(1_000));

        // Registrar de novo a sessão aberta (renomear, reconstruir a WebView) não zera.
        mgr.register_active_session(&acc, "Jogo Teste", 1_500);
        assert_eq!(mgr.session_opened_at(acc.id), Some(1_000));

        // Queda e reconexão automática: a mesma sessão continua contando desde a abertura.
        mgr.on_recoverable_failure(
            acc.id,
            FailureKind::WebContentProcessTerminated,
            "processo encerrado",
            2_000,
        );
        mgr.on_navigation_finished(acc.id, &healthy_snapshot(&acc.url), 2_010);
        mgr.on_system_wake(3_000);
        assert_eq!(mgr.session_opened_at(acc.id), Some(1_000));

        // Encerrada não tem tempo; reaberta conta do zero.
        mgr.on_session_closed(acc.id, 4_000);
        assert_eq!(mgr.session_opened_at(acc.id), None);
        mgr.register_active_session(&acc, "Jogo Teste", 5_000);
        assert_eq!(mgr.session_opened_at(acc.id), Some(5_000));
        mgr.on_app_shutdown();
        assert_eq!(mgr.session_opened_at(acc.id), None);
        assert_eq!(mgr.session_opened_at(Uuid::new_v4()), None);
    }

    #[test]
    fn session_time_labels_are_short_and_spoken_in_full() {
        let cases: [(i64, &str, &str); 9] = [
            (-5, "< 1 min", "sessão aberta há menos de 1 minuto"),
            (59, "< 1 min", "sessão aberta há menos de 1 minuto"),
            (60, "1 min", "sessão aberta há 1 minuto"),
            (12 * 60 + 59, "12 min", "sessão aberta há 12 minutos"),
            (3_600, "1 h 00", "sessão aberta há 1 hora"),
            (
                2 * 3_600 + 5 * 60,
                "2 h 05",
                "sessão aberta há 2 horas e 5 minutos",
            ),
            (
                23 * 3_600 + 59 * 60,
                "23 h 59",
                "sessão aberta há 23 horas e 59 minutos",
            ),
            (86_400 + 60, "1 d 00", "sessão aberta há 1 dia"),
            (
                3 * 86_400 + 4 * 3_600,
                "3 d 04",
                "sessão aberta há 3 dias e 4 horas",
            ),
        ];
        for (secs, short, spoken) in cases {
            assert_eq!(format_session_elapsed(secs), short, "{secs} s");
            assert_eq!(spoken_session_elapsed(secs), spoken, "{secs} s");
        }
    }

    #[test]
    fn freeze_detected_reloads_when_auto_reopen_enabled_and_resets_on_heartbeat_ok() {
        let mut cfg = RecoveryConfig::new(vec![2_000, 5_000]);
        cfg.freeze_timeout_secs = 45;
        cfg.auto_reopen_enabled = true;
        let mut mgr = RecoveryManager::new(cfg);
        let acc = make_test_account("https://pokeafk.io/", "Conta Freeze");
        mgr.register_active_session(&acc, "pokeAFK", 1_000);
        mgr.on_navigation_finished(acc.id, &healthy_snapshot(&acc.url), 1_000);

        // Heartbeat OK em 1_040 mantém sessão saudável em 1_080 (elapsed = 40s < 45s)
        mgr.on_heartbeat_ok(acc.id, 1_040);
        let hb_empty = HashMap::new();
        assert!(mgr
            .check_heartbeat_and_disconnect_timeouts(1_080, &hb_empty)
            .is_empty());

        // Sem heartbeat até 1_086 (elapsed = 46s >= 45s) -> FreezeDetected + ReloadSession
        let actions = mgr.check_heartbeat_and_disconnect_timeouts(1_086, &hb_empty);
        assert!(actions.iter().any(|a| matches!(
            a,
            RecoveryAction::RecordEvent(ev)
                if ev.event_kind == SessionEventKind::FreezeDetected
        )));
        assert!(actions.iter().any(|a| matches!(
            a,
            RecoveryAction::ReloadSession { account_id, .. } if *account_id == acc.id
        )));

        // Com auto_reopen_enabled = false, registra FreezeDetected mas NÃO recarrega
        let mut cfg_off = RecoveryConfig::new(vec![2_000]);
        cfg_off.freeze_timeout_secs = 45;
        cfg_off.auto_reopen_enabled = false;
        let mut mgr_off = RecoveryManager::new(cfg_off);
        mgr_off.register_active_session(&acc, "pokeAFK", 2_000);
        mgr_off.on_navigation_finished(acc.id, &healthy_snapshot(&acc.url), 2_000);
        let actions_off = mgr_off.check_heartbeat_and_disconnect_timeouts(2_060, &hb_empty);
        assert!(actions_off.iter().any(|a| matches!(
            a,
            RecoveryAction::RecordEvent(ev)
                if ev.event_kind == SessionEventKind::FreezeDetected
        )));
        assert!(!actions_off
            .iter()
            .any(|a| matches!(a, RecoveryAction::ReloadSession { .. })));
    }

    #[test]
    fn prolonged_disconnect_triggers_reopen_only_when_auto_reopen_enabled() {
        let mut cfg = RecoveryConfig::new(vec![2_000, 5_000]);
        cfg.disconnect_reopen_secs = 120;
        cfg.auto_reopen_enabled = true;
        let mut mgr = RecoveryManager::new(cfg);
        let acc = make_test_account("https://pokeafk.io/", "Conta Queda");
        mgr.register_active_session(&acc, "pokeAFK", 1_000);
        mgr.on_navigation_finished(acc.id, &healthy_snapshot(&acc.url), 1_000);

        // Falha coloca a sessão em Reconnecting desde t=1_010
        let _ = mgr.on_recoverable_failure(
            acc.id,
            FailureKind::ProvisionalNavigation,
            "rede caiu",
            1_010,
        );

        let hb_empty = HashMap::new();
        // Antes de 120s (t=1_100 -> 90s) não reabre
        assert!(mgr
            .check_heartbeat_and_disconnect_timeouts(1_100, &hb_empty)
            .is_empty());

        // Após 120s (t=1_135 -> 125s) emite ProlongedDisconnect + CancelTimer + ReopenSession
        let actions = mgr.check_heartbeat_and_disconnect_timeouts(1_135, &hb_empty);
        assert!(actions.iter().any(
            |a| matches!(a, RecoveryAction::CancelTimer { account_id } if *account_id == acc.id)
        ));
        assert!(actions.iter().any(|a| matches!(
            a,
            RecoveryAction::RecordEvent(ev)
                if ev.event_kind == SessionEventKind::ProlongedDisconnect
        )));
        assert!(actions.iter().any(|a| matches!(
            a,
            RecoveryAction::ReopenSession { account_id } if *account_id == acc.id
        )));

        // Com auto_reopen_enabled = false, nunca dispara ReopenSession
        let mut cfg_off = RecoveryConfig::new(vec![2_000]);
        cfg_off.disconnect_reopen_secs = 120;
        cfg_off.auto_reopen_enabled = false;
        let mut mgr_off = RecoveryManager::new(cfg_off);
        mgr_off.register_active_session(&acc, "pokeAFK", 2_000);
        mgr_off.on_navigation_finished(acc.id, &healthy_snapshot(&acc.url), 2_000);
        let _ = mgr_off.on_recoverable_failure(
            acc.id,
            FailureKind::ProvisionalNavigation,
            "rede caiu",
            2_010,
        );
        assert!(mgr_off
            .check_heartbeat_and_disconnect_timeouts(2_500, &hb_empty)
            .is_empty());
    }
}
