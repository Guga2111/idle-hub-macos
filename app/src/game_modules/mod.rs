//! Registro genérico de módulos específicos por jogo (keyed por `group_key`).
//!
//! Mantém o Idle Hub 100% genérico para qualquer jogo idle: um módulo dedicado só aparece
//! na interface quando existe ao menos uma conta cadastrada com o `group_key` correspondente.

use serde::{Deserialize, Serialize};

use crate::model::{AccountProfile, GameGroupView};

pub mod pokeafk;

/// Chave de grupo oficial do pokeAFK (`https://pokeafk.io`).
pub const POKEAFK_GROUP_KEY: &str = "pokeafk.io";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameModuleId {
    PokeAfk,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameModuleDescriptor {
    pub id: GameModuleId,
    pub group_key: &'static str,
    pub display_name: &'static str,
    pub short_label: &'static str,
    pub description: &'static str,
}

const MODULES: &[GameModuleDescriptor] = &[GameModuleDescriptor {
    id: GameModuleId::PokeAfk,
    group_key: POKEAFK_GROUP_KEY,
    display_name: "Central pokeAFK",
    short_label: "pokeAFK",
    description: "Ponte passiva local, Radar do Mercado, Histórico, Diagnóstico sanitizado e ferramentas de cálculo para pokeafk.io.",
}];

impl GameModuleId {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PokeAfk => "pokeafk",
        }
    }

    pub fn group_key(self) -> &'static str {
        match self {
            Self::PokeAfk => POKEAFK_GROUP_KEY,
        }
    }

    pub fn display_name(self) -> &'static str {
        self.descriptor().display_name
    }

    pub fn descriptor(self) -> &'static GameModuleDescriptor {
        match self {
            Self::PokeAfk => &MODULES[0],
        }
    }
}

pub fn all_modules() -> &'static [GameModuleDescriptor] {
    MODULES
}

/// Normaliza um `group_key` e devolve o módulo dedicado correspondente, se existir.
pub fn module_for_group_key(group_key: &str) -> Option<GameModuleId> {
    let normalized = group_key.trim().to_ascii_lowercase();
    let trimmed = normalized.strip_prefix("www.").unwrap_or(&normalized);
    if trimmed == POKEAFK_GROUP_KEY || trimmed.ends_with(".pokeafk.io") {
        Some(GameModuleId::PokeAfk)
    } else {
        None
    }
}

/// Indica se existe ao menos uma conta cadastrada pertencente ao módulo informado.
pub fn has_module_accounts(groups: &[GameGroupView], module: GameModuleId) -> bool {
    groups.iter().any(|view| {
        module_for_group_key(&view.group.group_key) == Some(module) && !view.accounts.is_empty()
    })
}

/// Lista todas as contas pertencentes ao módulo informado, na ordem dos grupos.
pub fn module_accounts(groups: &[GameGroupView], module: GameModuleId) -> Vec<&AccountProfile> {
    groups
        .iter()
        .filter(|view| module_for_group_key(&view.group.group_key) == Some(module))
        .flat_map(|view| view.accounts.iter())
        .collect()
}
