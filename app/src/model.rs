use std::fmt;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::url_policy::UrlValidationError;

pub const MAX_CONCURRENT_SESSIONS_PER_GAME: usize = 4;
pub const MAX_LABEL_LEN: usize = 80;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewMode {
    #[default]
    Focus,
    Grid,
}

impl ViewMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Focus => "focus",
            Self::Grid => "grid",
        }
    }

    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "focus" | "foco" => Ok(Self::Focus),
            "grid" | "grade" => Ok(Self::Grid),
            other => Err(format!(
                "modo de visualização inválido '{other}'; use focus ou grid"
            )),
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Focus => Self::Grid,
            Self::Grid => Self::Focus,
        }
    }
}

/// Estado da barra lateral (#273 § 8.1): lista completa, trilho de 56 pt ou oculta.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SidebarMode {
    #[default]
    Expanded,
    Compact,
    Hidden,
}

impl SidebarMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Expanded => "expanded",
            Self::Compact => "compact",
            Self::Hidden => "hidden",
        }
    }

    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "expanded" | "expandida" => Ok(Self::Expanded),
            "compact" | "compacta" | "trilho" => Ok(Self::Compact),
            "hidden" | "oculta" | "recolhida" => Ok(Self::Hidden),
            other => Err(format!(
                "estado da barra lateral inválido '{other}'; use expanded, compact ou hidden"
            )),
        }
    }
}

/// Estado atual da barra lateral e o último estado visível, para onde `⌃⌘S` volta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SidebarState {
    pub mode: SidebarMode,
    pub last_visible: SidebarMode,
}

impl Default for SidebarState {
    fn default() -> Self {
        Self::new(SidebarMode::Expanded, SidebarMode::Expanded)
    }
}

impl SidebarState {
    /// `last_visible` nunca é `Hidden`; um valor inválido volta para `Expanded`.
    pub fn new(mode: SidebarMode, last_visible: SidebarMode) -> Self {
        let last_visible = match (mode, last_visible) {
            (SidebarMode::Expanded | SidebarMode::Compact, _) => mode,
            (SidebarMode::Hidden, SidebarMode::Hidden) => SidebarMode::Expanded,
            (SidebarMode::Hidden, visible) => visible,
        };
        Self { mode, last_visible }
    }

    pub fn with_mode(self, mode: SidebarMode) -> Self {
        Self::new(mode, self.last_visible)
    }

    /// `⌥⌘S` e o botão do rodapé ou do trilho: alterna entre expandida e compacta.
    /// Com a barra oculta, mostra o estado visível oposto ao último.
    pub fn toggle_compact(self) -> Self {
        let visible = if self.mode == SidebarMode::Hidden {
            self.last_visible
        } else {
            self.mode
        };
        self.with_mode(match visible {
            SidebarMode::Compact => SidebarMode::Expanded,
            _ => SidebarMode::Compact,
        })
    }

    /// `⌃⌘S` e o botão da barra de ferramentas: oculta ou volta ao último estado visível.
    pub fn toggle_hidden(self) -> Self {
        if self.mode == SidebarMode::Hidden {
            self.with_mode(self.last_visible)
        } else {
            self.with_mode(SidebarMode::Hidden)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameGroup {
    pub id: Uuid,
    pub group_key: String,
    pub name: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountProfile {
    pub id: Uuid,
    pub group_id: Uuid,
    pub account_name: String,
    pub url: String,
    pub data_store_uuid: Uuid,
    pub is_active: bool,
    pub sort_order: i64,
    #[serde(default = "default_zoom_percent")]
    pub zoom_percent: u16,
    #[serde(default)]
    pub is_muted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent_color_idx: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_voted_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

fn default_zoom_percent() -> u16 {
    crate::settings::DEFAULT_ZOOM_PERCENT
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameGroupView {
    pub group: GameGroup,
    pub accounts: Vec<AccountProfile>,
    pub active_count: usize,
    pub max_concurrent_sessions: usize,
}

/// Valores iniciais do formulário de nova aba (URL e nome do jogo).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTabPrefill {
    pub url: String,
    pub game_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionEventKind {
    Disconnected,
    ReconnectAttempt,
    Recovered,
    ReconnectExhausted,
    ReconnectCancelled,
    LoginRequired,
    WakeReevaluation,
    FreezeDetected,
    ProlongedDisconnect,
}

impl SessionEventKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Disconnected => "disconnected",
            Self::ReconnectAttempt => "reconnect_attempt",
            Self::Recovered => "recovered",
            Self::ReconnectExhausted => "reconnect_exhausted",
            Self::ReconnectCancelled => "reconnect_cancelled",
            Self::LoginRequired => "login_required",
            Self::WakeReevaluation => "wake_reevaluation",
            Self::FreezeDetected => "freeze_detected",
            Self::ProlongedDisconnect => "prolonged_disconnect",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "disconnected" => Ok(Self::Disconnected),
            "reconnect_attempt" => Ok(Self::ReconnectAttempt),
            "recovered" => Ok(Self::Recovered),
            "reconnect_exhausted" => Ok(Self::ReconnectExhausted),
            "reconnect_cancelled" => Ok(Self::ReconnectCancelled),
            "login_required" => Ok(Self::LoginRequired),
            "wake_reevaluation" => Ok(Self::WakeReevaluation),
            "freeze_detected" => Ok(Self::FreezeDetected),
            "prolonged_disconnect" => Ok(Self::ProlongedDisconnect),
            other => Err(format!("tipo de evento de sessão inválido '{other}'")),
        }
    }

    pub fn display_badge(self) -> &'static str {
        match self {
            Self::Disconnected => "Queda",
            Self::ReconnectAttempt => "Tentativa",
            Self::Recovered => "Recuperada",
            Self::ReconnectExhausted => "Esgotada",
            Self::ReconnectCancelled => "Cancelada",
            Self::LoginRequired => "Login",
            Self::WakeReevaluation => "Retomada",
            Self::FreezeDetected => "Congelada",
            Self::ProlongedDisconnect => "Queda longa",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionEvent {
    pub id: i64,
    pub account_id: Uuid,
    pub game_name: String,
    pub account_name: String,
    pub data_store_uuid: Uuid,
    pub event_kind: SessionEventKind,
    pub detail: String,
    pub attempt_number: Option<u32>,
    pub max_attempts: Option<u32>,
    pub backoff_ms: Option<u64>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSessionEvent {
    pub account_id: Uuid,
    pub game_name: String,
    pub account_name: String,
    pub data_store_uuid: Uuid,
    pub event_kind: SessionEventKind,
    pub detail: String,
    pub attempt_number: Option<u32>,
    pub max_attempts: Option<u32>,
    pub backoff_ms: Option<u64>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttentionKind {
    ReconnectExhausted,
    LoginRequired,
}

impl AttentionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReconnectExhausted => "reconnect_exhausted",
            Self::LoginRequired => "login_required",
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Self::ReconnectExhausted => "Atenção necessária",
            Self::LoginRequired => "Login necessário",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SessionHealthState {
    Closed,
    Connecting,
    Active,
    Reconnecting {
        attempt: u32,
        max_attempts: u32,
        delay_ms: u64,
        reason: String,
    },
    AttentionRequired {
        kind: AttentionKind,
        reason: String,
    },
}

impl SessionHealthState {
    pub fn status_key(&self) -> &'static str {
        match self {
            Self::Closed => "closed",
            Self::Connecting => "connecting",
            Self::Active => "active",
            Self::Reconnecting { .. } => "reconnecting",
            Self::AttentionRequired { .. } => "attention_required",
        }
    }

    pub fn attention_kind(&self) -> Option<AttentionKind> {
        match self {
            Self::AttentionRequired { kind, .. } => Some(*kind),
            _ => None,
        }
    }

    pub fn needs_attention(&self) -> bool {
        matches!(self, Self::AttentionRequired { .. })
    }

    pub fn is_reconnecting(&self) -> bool {
        matches!(self, Self::Reconnecting { .. })
    }

    pub fn display_label(&self) -> String {
        match self {
            Self::Closed => "Encerrada".to_string(),
            Self::Connecting => "Conectando...".to_string(),
            Self::Active => "Ativa".to_string(),
            Self::Reconnecting {
                attempt,
                max_attempts,
                ..
            } => format!("Reconectando ({attempt}/{max_attempts})"),
            Self::AttentionRequired { kind, .. } => kind.display_label().to_string(),
        }
    }

    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::Reconnecting { reason, .. } | Self::AttentionRequired { reason, .. } => {
                Some(reason.as_str())
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HubError {
    InvalidUrl(UrlValidationError),
    GameSessionLimitReached {
        group_id: Uuid,
        group_name: String,
        group_key: String,
        active_count: usize,
        limit: usize,
    },
    AccountNotFound(Uuid),
    GroupNotFound(Uuid),
    Storage(String),
}

impl fmt::Display for HubError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUrl(err) => write!(f, "{err}"),
            Self::GameSessionLimitReached {
                group_name,
                active_count,
                limit,
                ..
            } => write!(
                f,
                "Limite de {limit} sessões simultâneas atingido para \"{group_name}\" ({active_count}/{limit} ativas). Encerre uma sessão deste jogo antes de abrir outra."
            ),
            Self::AccountNotFound(id) => write!(f, "Conta não encontrada ({id})."),
            Self::GroupNotFound(id) => write!(f, "Grupo de jogo não encontrado ({id})."),
            Self::Storage(msg) => write!(f, "Erro ao acessar o banco local: {msg}"),
        }
    }
}

impl std::error::Error for HubError {}

impl From<UrlValidationError> for HubError {
    fn from(value: UrlValidationError) -> Self {
        Self::InvalidUrl(value)
    }
}

pub fn sanitize_optional_label(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        return None;
    }
    let cleaned: String = trimmed
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_LABEL_LEN)
        .collect();
    let final_trimmed = cleaned.trim();
    if final_trimmed.is_empty() {
        None
    } else {
        Some(final_trimmed.to_string())
    }
}

#[cfg(test)]
mod sidebar_state_tests {
    use super::*;

    #[test]
    fn sidebar_toggles_remember_last_visible_state() {
        let expanded = SidebarState::default();
        let compact = expanded.toggle_compact();
        assert_eq!(compact.mode, SidebarMode::Compact);
        assert_eq!(compact.toggle_compact().mode, SidebarMode::Expanded);

        let hidden = compact.toggle_hidden();
        assert_eq!(hidden.mode, SidebarMode::Hidden);
        assert_eq!(hidden.last_visible, SidebarMode::Compact);
        assert_eq!(hidden.toggle_hidden(), compact);
        // ⌥⌘S com a barra oculta mostra o estado visível oposto ao último.
        assert_eq!(hidden.toggle_compact().mode, SidebarMode::Expanded);
        assert_eq!(
            expanded.toggle_hidden().toggle_compact().mode,
            SidebarMode::Compact
        );

        assert_eq!(
            SidebarState::new(SidebarMode::Hidden, SidebarMode::Hidden).last_visible,
            SidebarMode::Expanded
        );
        for mode in [
            SidebarMode::Expanded,
            SidebarMode::Compact,
            SidebarMode::Hidden,
        ] {
            assert_eq!(SidebarMode::parse(mode.as_str()), Ok(mode));
        }
        assert!(SidebarMode::parse("lateral").is_err());
    }
}
