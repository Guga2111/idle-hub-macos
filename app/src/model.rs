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
    pub created_at: i64,
    pub updated_at: i64,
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
