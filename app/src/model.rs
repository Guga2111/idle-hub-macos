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
