//! Motor de Cálculo oficial da Central pokeAFK baseado nos dados e constantes reais de `pokeafk.io`:
//! - 456 espécies efetivamente liberadas no jogo (sem lendários bloqueados como Kyogre)
//! - 677 caçadas oficiais nas regiões reais (`Kanto`, `Johto`, `Hoenn`, `Sinnoh`, `Outland`,
//!   `Batalha da Fronteira`, `Orre`, `Nightmare`) com `bulk_mult`, `xp_mult`, `koExpMult = 0.25`,
//!   `koExpCut` e `koExpFloor` extraídos do cliente oficial
//! - Mecânicas reais de combate extraídas de `pokeafk.io`:
//!   - `dmgScale = 0.6`, `areaFactor = 0.75`, `areaCdMult = 1.5`
//!   - `GCD = clamp(0.7s, 2.0s, 1.2s * sqrt((1.75 * lv + 5) / spe))`
//!   - Rotação real de golpes respeitando `max(GCD, cd)` + teto de respawn (`wildSpawnEveryMs = 1500ms`,
//!     bandos `packSpawn = [2, 3]` a cada `3000ms` e deslocamento entre alvos)
//!   - Wonder Guard no Shedinja (#292), Shiny = 1,5× atributos, penalidade real de desmaio (`28s`:
//!     `fallenMs = 20s` + `backToHunt = 8s`)
//! - Referência calibrada: `Blastoise` Nv. 133 em `Magcargo · Burned Tower` = 1.385 abates/h (±5%)

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::models::{MeasuredHuntStats, PokemonMove, PokemonSnapshot, TrainerState};
use super::species_catalog::{
    active_real_hunts, all_real_hunts, all_species, all_species_including_legendaries,
    find_species, find_species_any, live_combat_constants, live_species_override, MoveCategory,
    MoveSpec, RealHuntDef, SpeciesDef,
};
use super::types_chart::{
    all_types, dual_type_effectiveness, nature_multiplier, parse_type, PokemonType, StatKind,
};

pub const REFERENCE_SPECIES: &str = "Blastoise";
pub const REFERENCE_LEVEL: u16 = 133;
pub const REFERENCE_HUNT_ID: &str = "johto-magcargo";
pub const REFERENCE_HUNT: &str = "Magcargo · Burned Tower";
pub const REFERENCE_EXPECTED_KILLS_PER_HOUR: f64 = 1385.0;
pub const REFERENCE_TOLERANCE_PCT: f64 = 5.0;

// Constantes oficiais de combate (dmgScale, areaFactor e GCD vêm de `live_combat_constants()`)
const WILD_SPAWN_EVERY_SECS: f64 = 1.5;
const PACK_AVG_SIZE: f64 = 2.35;
const WALK_REPOSITION_SECS: f64 = 0.95;
const FALLEN_PENALTY_SECS: f64 = 28.0; // fallenMs (20s) + backToHunt.waitMs (8s)
const HEAL_COOLDOWN_SECS: f64 = 7.0;
const VIP_XP_MULTIPLIER: f64 = 1.25;
const SHINY_STAT_MULTIPLIER: f64 = 1.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineHealthStatus {
    Loading,
    Ok,
    DegradedFormulaChanged,
    OfflineFallback,
}

impl EngineHealthStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Loading => "loading",
            Self::Ok => "ok",
            Self::DegradedFormulaChanged => "degraded",
            Self::OfflineFallback => "offline_fallback",
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Self::Loading => "Motor: carregando…",
            Self::Ok => "Motor: OK (pokeAFK)",
            Self::DegradedFormulaChanged => "Motor: fórmula alterada (fallback)",
            Self::OfflineFallback => "Motor: modo offline (local)",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReferenceCheckResult {
    pub status: EngineHealthStatus,
    pub species: String,
    pub level: u16,
    pub hunt_name: String,
    pub expected_kills_per_hour: f64,
    pub local_kills_per_hour: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reported_kills_per_hour: Option<f64>,
    pub deviation_pct: f64,
    pub within_tolerance: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct IvSet {
    pub hp: u8,
    pub atk: u8,
    pub def: u8,
    pub spa: u8,
    pub spd: u8,
    pub spe: u8,
}

impl Default for IvSet {
    fn default() -> Self {
        Self::uniform(15)
    }
}

impl IvSet {
    pub fn uniform(v: u8) -> Self {
        let c = v.min(31);
        Self {
            hp: c,
            atk: c,
            def: c,
            spa: c,
            spd: c,
            spe: c,
        }
    }

    pub fn from_iv_pct(pct: f64) -> Self {
        let clamped = pct.clamp(0.0, 100.0);
        let v = ((clamped / 100.0) * 31.0).round() as u8;
        Self::uniform(v)
    }

    pub fn from_json_or_pct(ivs_json: Option<&str>, iv_pct: Option<f64>) -> Self {
        if let Some(raw) = ivs_json {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) {
                if let Some(arr) = val.as_array() {
                    if arr.len() >= 6 {
                        let get = |idx: usize| -> u8 {
                            arr[idx].as_u64().map(|n| n.min(31) as u8).unwrap_or(15)
                        };
                        return Self {
                            hp: get(0),
                            atk: get(1),
                            def: get(2),
                            spa: get(3),
                            spd: get(4),
                            spe: get(5),
                        };
                    }
                }
                if let Some(obj) = val.as_object() {
                    let pick = |keys: &[&str], fallback: u8| -> u8 {
                        keys.iter()
                            .find_map(|k| obj.get(*k).and_then(|v| v.as_u64()))
                            .map(|n| n.min(31) as u8)
                            .unwrap_or(fallback)
                    };
                    let fb = iv_pct
                        .map(|p| ((p.clamp(0.0, 100.0) / 100.0) * 31.0).round() as u8)
                        .unwrap_or(15);
                    return Self {
                        hp: pick(&["hp", "HP"], fb),
                        atk: pick(&["atk", "attack", "Atk"], fb),
                        def: pick(&["def", "defense", "Def"], fb),
                        spa: pick(&["spa", "spAtk", "sp_atk", "specialAttack", "SpA"], fb),
                        spd: pick(&["spd", "spDef", "sp_def", "specialDefense", "SpD"], fb),
                        spe: pick(&["spe", "speed", "Speed", "Spe"], fb),
                    };
                }
            }
        }
        iv_pct.map(Self::from_iv_pct).unwrap_or_default()
    }

    pub fn avg_pct(&self) -> f64 {
        let sum = f64::from(self.hp)
            + f64::from(self.atk)
            + f64::from(self.def)
            + f64::from(self.spa)
            + f64::from(self.spd)
            + f64::from(self.spe);
        ((sum / (6.0 * 31.0)) * 1000.0).round() / 10.0
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComputedStats {
    pub hp: u32,
    pub atk: u32,
    pub def: u32,
    pub spa: u32,
    pub spd: u32,
    pub spe: u32,
    pub total: u32,
    pub bulk_index: f64,
}

fn default_xp_bonus_mult() -> f64 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PokemonSimSpec {
    pub species: String,
    pub level: u16,
    #[serde(default)]
    pub ivs: IvSet,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iv_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nature: Option<String>,
    #[serde(default)]
    pub moves: Vec<MoveSpec>,
    #[serde(default)]
    pub vip_active: bool,
    #[serde(default = "default_xp_bonus_mult")]
    pub xp_bonus_mult: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_level: Option<u16>,
    #[serde(default)]
    pub is_shiny: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl PokemonSimSpec {
    pub fn from_snapshot(snap: &PokemonSnapshot, vip_active: bool) -> Self {
        let ivs = IvSet::from_json_or_pct(snap.ivs_json.as_deref(), snap.iv_pct);
        let parsed_moves = convert_snapshot_moves(&snap.moves, &snap.species);
        Self {
            species: snap.species.clone(),
            level: (snap.level.clamp(1, 1000)) as u16,
            ivs,
            iv_pct: snap.iv_pct.or_else(|| Some(ivs.avg_pct())),
            nature: snap.nature.clone(),
            moves: parsed_moves,
            vip_active,
            xp_bonus_mult: 1.0,
            target_level: None,
            is_shiny: snap.is_shiny,
            label: snap.nickname.clone(),
        }
    }

    pub fn effective_ivs(&self) -> IvSet {
        if let Some(pct) = self.iv_pct {
            if self.ivs == IvSet::default() {
                return IvSet::from_iv_pct(pct);
            }
        }
        self.ivs
    }
}

fn convert_snapshot_moves(moves: &[PokemonMove], species_name: &str) -> Vec<MoveSpec> {
    if moves.is_empty() {
        return Vec::new();
    }
    let sp = find_species(species_name);
    let default_cat = sp
        .map(|s| {
            if s.spa >= s.atk {
                MoveCategory::Special
            } else {
                MoveCategory::Physical
            }
        })
        .unwrap_or(MoveCategory::Special);
    let default_type = sp.map(|s| s.primary).unwrap_or(PokemonType::Normal);

    moves
        .iter()
        .filter(|m| !m.name.trim().is_empty())
        .map(|m| {
            if let Some(mut known) = super::species_catalog::lookup_move_spec(&m.name) {
                if let Some(mt) = m.move_type.as_deref().and_then(parse_type) {
                    known.move_type = mt;
                }
                if let Some(p) = m.power.filter(|&p| p > 0) {
                    known.power = p.clamp(15, 250);
                }
                if let Some(cd) = m.cooldown_secs.filter(|&c| c > 0.1) {
                    known.cooldown_secs = cd.clamp(0.4, 20.0);
                }
                return known;
            }
            let move_type = m
                .move_type
                .as_deref()
                .and_then(parse_type)
                .unwrap_or(default_type);
            // Golpe fora do catálogo é, na prática, golpe de status: sem poder conhecido não
            // causa dano (inventar um valor faria Reflect virar o melhor ataque).
            let power = m.power.unwrap_or(0).min(250);
            let cd = m.cooldown_secs.unwrap_or(2.4).clamp(0.4, 20.0);
            MoveSpec {
                name: m.name.clone(),
                move_type,
                power,
                category: default_cat,
                cooldown_secs: cd,
                is_aoe: m.is_aoe,
            }
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    Safe,
    Danger,
    HighRisk,
}

impl RiskLevel {
    pub fn from_pct(risk_pct: f64) -> Self {
        if risk_pct <= 25.0 {
            Self::Safe
        } else if risk_pct <= 50.0 {
            Self::Danger
        } else {
            Self::HighRisk
        }
    }

    pub fn pt_label(self) -> &'static str {
        match self {
            Self::Safe => "Seguro",
            Self::Danger => "Perigo",
            Self::HighRisk => "Alto risco",
        }
    }

    pub fn rank(self) -> u8 {
        match self {
            Self::Safe => 0,
            Self::Danger => 1,
            Self::HighRisk => 2,
        }
    }
}

pub fn all_hunts() -> &'static [RealHuntDef] {
    all_real_hunts()
}

pub fn available_regions() -> Vec<String> {
    super::species_catalog::active_regions()
}

pub fn available_passes() -> Vec<&'static str> {
    vec!["Pesca (Vara)"]
}

fn hunt_pass_req(hunt: &RealHuntDef) -> Option<&'static str> {
    if hunt.mode.as_deref() == Some("fish") || hunt.rod.is_some() {
        Some("Pesca (Vara)")
    } else {
        None
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BadgesByRegion {
    #[serde(default)]
    pub kanto: u8,
    #[serde(default)]
    pub johto: u8,
    #[serde(default)]
    pub hoenn: u8,
    #[serde(default)]
    pub sinnoh: u8,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HuntFilters {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trainer_level: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badges: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badges_by_region: Option<BadgesByRegion>,
    #[serde(default)]
    pub regions: Vec<String>,
    #[serde(default)]
    pub owned_passes: Vec<String>,
    #[serde(default)]
    pub include_locked_passes: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_risk: Option<RiskLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HuntSimRequest {
    pub pokemon: PokemonSimSpec,
    #[serde(default)]
    pub filters: HuntFilters,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HuntSimRow {
    pub hunt_id: String,
    pub hunt_name: String,
    pub region: String,
    pub enemy_species: String,
    pub enemy_level: u16,
    pub enemy_types: Vec<String>,
    pub trainer_level_req: u16,
    pub badges_req: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pass_req: Option<String>,
    pub horde_size: u8,
    pub best_move: String,
    pub move_type: String,
    pub move_is_aoe: bool,
    pub type_multiplier: f64,
    pub hits_to_kill: u32,
    pub kills_per_hour: f64,
    pub damage_taken_per_kill: f64,
    pub risk_pct: f64,
    pub risk_level: RiskLevel,
    pub risk_label: String,
    pub xp_per_kill: f64,
    pub pokemon_xp_per_hour: f64,
    pub model_xp_per_hour: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured_xp_per_hour: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured_sessions: Option<usize>,
    pub effective_xp_per_hour: f64,
    /// `"measured"` quando histórico medido ≥ 5 min substituiu o modelo; caso contrário `"model"`.
    pub xp_source: String,
    pub time_to_next_level_secs: f64,
    pub time_to_next_level_label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_to_target_level_secs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_to_target_level_label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HuntSimResponse {
    /// `false` quando a espécie não existe no catálogo (nesse caso `results` vem vazio).
    pub species_recognized: bool,
    pub species: String,
    pub level: u16,
    pub types: Vec<String>,
    pub stats: ComputedStats,
    #[serde(default)]
    pub moves: Vec<MoveSpec>,
    pub results: Vec<HuntSimRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PokemonBestHuntSummary {
    pub species: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nickname: Option<String>,
    pub storage: String,
    pub level: u16,
    pub iv_pct: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nature: Option<String>,
    pub is_shiny: bool,
    pub best_hunt_name: String,
    pub best_hunt_region: String,
    pub effective_xp_per_hour: f64,
    pub model_xp_per_hour: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured_xp_per_hour: Option<f64>,
    pub kills_per_hour: f64,
    pub risk_level: RiskLevel,
    pub risk_label: String,
    pub risk_pct: f64,
    pub time_to_next_level_label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PokemonComparisonSide {
    pub species: String,
    pub label: String,
    pub level: u16,
    pub types: Vec<String>,
    pub iv_pct: f64,
    pub nature: String,
    pub stats: ComputedStats,
    pub top_hunts: Vec<HuntSimRow>,
    pub best_xp_per_hour: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatDeltas {
    pub hp: i64,
    pub atk: i64,
    pub def: i64,
    pub spa: i64,
    pub spd: i64,
    pub spe: i64,
    pub total: i64,
    pub bulk_index: f64,
    pub best_xp_per_hour: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PokemonComparisonResult {
    pub left: PokemonComparisonSide,
    pub right: PokemonComparisonSide,
    pub deltas: StatDeltas,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TierListMode {
    #[default]
    FarmXp,
    GeneralStrength,
}

impl TierListMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FarmXp => "farm_xp",
            Self::GeneralStrength => "general_strength",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "general_strength" | "strength" | "forca" | "forca_geral" => Self::GeneralStrength,
            _ => Self::FarmXp,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TierListPreset {
    #[default]
    Lv100KantoJohto,
    Lv150Hoenn,
    Lv350Outland,
    Lv450Sinnoh,
}

impl TierListPreset {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lv100KantoJohto => "lv100_kanto_johto",
            Self::Lv150Hoenn => "lv150_hoenn",
            Self::Lv350Outland => "lv350_outland",
            Self::Lv450Sinnoh => "lv450_sinnoh",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "lv150_hoenn" | "150" | "hoenn" => Self::Lv150Hoenn,
            "lv350_outland" | "350" | "outland" => Self::Lv350Outland,
            "lv450_sinnoh" | "450" | "sinnoh" => Self::Lv450Sinnoh,
            _ => Self::Lv100KantoJohto,
        }
    }

    pub fn level(self) -> u16 {
        match self {
            Self::Lv100KantoJohto => 100,
            Self::Lv150Hoenn => 150,
            Self::Lv350Outland => 350,
            Self::Lv450Sinnoh => 450,
        }
    }

    pub fn trainer_level_cap(self) -> u16 {
        match self {
            Self::Lv100KantoJohto => 130,
            Self::Lv150Hoenn => 180,
            Self::Lv350Outland => 380,
            Self::Lv450Sinnoh => 480,
        }
    }

    pub fn max_viable_hunt_lv(self) -> u16 {
        match self {
            Self::Lv100KantoJohto => 140,
            Self::Lv150Hoenn => 235,
            Self::Lv350Outland => 410,
            Self::Lv450Sinnoh => 510,
        }
    }

    pub fn regions(self) -> Vec<String> {
        match self {
            Self::Lv100KantoJohto => vec!["Kanto".into(), "Johto".into()],
            Self::Lv150Hoenn => vec!["Kanto".into(), "Johto".into(), "Hoenn".into()],
            Self::Lv350Outland => vec![
                "Kanto".into(),
                "Johto".into(),
                "Hoenn".into(),
                "Outland".into(),
                "Batalha da Fronteira".into(),
            ],
            Self::Lv450Sinnoh => vec![
                "Kanto".into(),
                "Johto".into(),
                "Hoenn".into(),
                "Outland".into(),
                "Batalha da Fronteira".into(),
                "Sinnoh".into(),
            ],
        }
    }
}

fn default_true_bool() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TierListRequest {
    #[serde(default)]
    pub mode: TierListMode,
    #[serde(default)]
    pub preset: TierListPreset,
    #[serde(default = "default_true_bool")]
    pub final_forms_only: bool,
    #[serde(default)]
    pub show_legendaries: bool,
}

impl Default for TierListRequest {
    fn default() -> Self {
        Self {
            mode: TierListMode::FarmXp,
            preset: TierListPreset::Lv100KantoJohto,
            final_forms_only: true,
            show_legendaries: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TierListEntry {
    pub rank: usize,
    pub dex_id: u16,
    pub species: String,
    pub region: String,
    pub types: Vec<String>,
    pub tier: String,
    pub score: f64,
    pub bst: u16,
    pub stats_total: u32,
    pub bulk_index: f64,
    pub best_hunt_name: String,
    pub best_xp_per_hour: f64,
    pub best_kills_per_hour: f64,
    pub risk_label: String,
    #[serde(default)]
    pub recommended_moves: Vec<String>,
    #[serde(default)]
    pub recommended_nature: String,
    #[serde(default)]
    pub is_fully_evolved: bool,
    #[serde(default)]
    pub is_legendary: bool,
    pub stats: ComputedStats,
}

// ---------------------------------------------------------------------------
// Fórmulas oficiais do pokeAFK

/// Calcula os atributos finais do Pokémon usando a fórmula inteira exata do cliente `pokeafk.io`
/// (Shedinja #292 = 1 HP; Shiny = 1,5× em todos os atributos quando `is_shiny == true`).
pub fn compute_stats_with_shiny(
    species: &SpeciesDef,
    level: u16,
    ivs: IvSet,
    nature: Option<&str>,
    is_shiny: bool,
) -> ComputedStats {
    let mult = if is_shiny { SHINY_STAT_MULTIPLIER } else { 1.0 };
    compute_raw_stats(
        species.dex_id,
        species.hp,
        species.atk,
        species.def,
        species.spa,
        species.spd,
        species.spe,
        level,
        ivs,
        nature,
        mult,
    )
}

pub fn compute_stats(
    species: &SpeciesDef,
    level: u16,
    ivs: IvSet,
    nature: Option<&str>,
) -> ComputedStats {
    compute_stats_with_shiny(species, level, ivs, nature, false)
}

#[allow(clippy::too_many_arguments)]
fn compute_raw_stats(
    dex_id: u16,
    base_hp: u16,
    base_atk: u16,
    base_def: u16,
    base_spa: u16,
    base_spd: u16,
    base_spe: u16,
    level: u16,
    ivs: IvSet,
    nature: Option<&str>,
    mult: f64,
) -> ComputedStats {
    let lvl_u = level.max(1);
    let lvl = f64::from(lvl_u);

    let hp = if dex_id == 292 {
        1
    } else {
        let base_calc =
            (((2.0 * f64::from(base_hp) + f64::from(ivs.hp)) * lvl) / 100.0).floor() + lvl + 10.0;
        (base_calc * mult).floor().max(1.0) as u32
    };

    let calc_other = |base: u16, iv: u8, kind: StatKind| -> u32 {
        let raw = (((2.0 * f64::from(base) + f64::from(iv)) * lvl) / 100.0).floor() + 5.0;
        let nat_adj = (raw * nature_multiplier(nature, kind)).floor();
        (nat_adj * mult).floor().max(1.0) as u32
    };

    let atk = calc_other(base_atk, ivs.atk, StatKind::Atk);
    let def = calc_other(base_def, ivs.def, StatKind::Def);
    let spa = calc_other(base_spa, ivs.spa, StatKind::SpA);
    let spd = calc_other(base_spd, ivs.spd, StatKind::SpD);
    let spe = calc_other(base_spe, ivs.spe, StatKind::Spe);
    let total = hp + atk + def + spa + spd + spe;
    let bulk_index =
        ((f64::from(hp) * ((f64::from(def) + f64::from(spd)) / 2.0)) / 100.0 * 10.0).round() / 10.0;

    ComputedStats {
        hp,
        atk,
        def,
        spa,
        spd,
        spe,
        total,
        bulk_index,
    }
}

/// GCD oficial do `pokeafk.io`: `clamp(min, max, base * sqrt((1.75 * lv + 5) / spe))`.
/// Usa constantes vivas extraídas do bundle do jogo quando disponíveis.
fn calc_pokeafk_gcd_secs(level: u16, spe: u32) -> f64 {
    let c = live_combat_constants();
    let ref_spe = 1.75 * f64::from(level.max(1)) + 5.0;
    let raw = c.gcd_base_secs * (ref_spe / f64::from(spe.max(1))).sqrt();
    raw.clamp(c.gcd_min_secs, c.gcd_max_secs)
}

/// Fórmula inteira oficial de dano do `pokeafk.io` com `dmgScale` e `areaFactor`
/// lidos ao vivo do bundle do cliente quando disponíveis.
#[allow(clippy::too_many_arguments)]
fn calc_pokeafk_damage(
    attacker_lv: u16,
    power: u32,
    off_stat: u32,
    def_stat: u32,
    stab: bool,
    eff: f64,
    multi_target: bool,
    defender_dex: u16,
) -> f64 {
    if eff <= 0.0 || power == 0 {
        return 0.0;
    }
    // Wonder Guard no Shedinja (#292): apenas golpes super efetivos (> 1×) causam dano
    if defender_dex == 292 && eff <= 1.0 {
        return 0.0;
    }
    let live = live_combat_constants();
    let lv = f64::from(attacker_lv.max(1));
    let mut c = ((((2.0 * lv / 5.0 + 2.0).floor() * f64::from(power) * f64::from(off_stat))
        / f64::from(def_stat.max(1)))
    .floor()
        / 50.0)
        .floor()
        + 2.0;
    if stab {
        c = (c * 1.5).floor();
    }
    c = (c * eff).floor();
    // Média do roll de dano (85..=100 → ~92.5%)
    c = (c * 0.925).floor();
    let scale = live.dmg_scale * if multi_target { live.area_factor } else { 1.0 };
    (c * scale).round().max(1.0)
}

/// XP oficial por abate em uma hunt do `pokeafk.io` (ponderado pelos slots da hunt).
fn calc_hunt_xp_per_kill(hunt: &RealHuntDef) -> f64 {
    let live = live_combat_constants();
    let total_w: f64 = hunt.slots.iter().map(|s| s.weight).sum::<f64>().max(1.0);
    let floor_region = live
        .ko_exp_floor
        .get(&hunt.region_id)
        .copied()
        .unwrap_or(0.0);
    let mut weighted_xp = 0.0;
    for slot in &hunt.slots {
        let avg_lv = (f64::from(slot.min_lv) + f64::from(slot.max_lv)) / 2.0;
        let cut = live.ko_exp_cut.get(&slot.dex).copied().unwrap_or(1.0);
        let exp_yield = live_species_override(slot.dex)
            .map(|sp| sp.exp_yield)
            .unwrap_or(slot.exp_yield);
        let raw = (f64::from(exp_yield) * cut * avg_lv / 7.0).floor();
        let ko_exp = (raw * live.ko_exp_mult).round().max(1.0).max(floor_region);
        weighted_xp += (slot.weight / total_w) * ko_exp * hunt.xp_mult;
    }
    weighted_xp.max(1.0)
}

pub fn xp_required_for_level(level: u16) -> f64 {
    let l = f64::from(level.max(1));
    if level <= 1 {
        0.0
    } else {
        (1.05 * l * l * l).round()
    }
}

pub fn xp_to_next_level(current: u16) -> f64 {
    (xp_required_for_level(current.saturating_add(1)) - xp_required_for_level(current)).max(100.0)
}

pub fn xp_between_levels(current: u16, target: u16) -> f64 {
    if target <= current {
        0.0
    } else {
        (xp_required_for_level(target) - xp_required_for_level(current)).max(0.0)
    }
}

pub fn format_duration_pt(secs: f64) -> String {
    if !secs.is_finite() || secs <= 0.0 {
        return "—".to_string();
    }
    let total_secs = secs.round() as u64;
    if total_secs < 60 {
        return format!("{total_secs} s");
    }
    let mins = total_secs / 60;
    if mins < 60 {
        return format!("{mins} min");
    }
    let hours = mins / 60;
    let rem_mins = mins % 60;
    if hours < 48 {
        if rem_mins == 0 {
            format!("{hours} h")
        } else {
            format!("{hours} h {rem_mins:02} m")
        }
    } else {
        let days = hours / 24;
        let rem_h = hours % 24;
        format!("{days} d {rem_h} h")
    }
}

fn simulate_single_hunt(
    spec: &PokemonSimSpec,
    species: &SpeciesDef,
    stats: &ComputedStats,
    moves: &[MoveSpec],
    hunt: &RealHuntDef,
    measured: Option<&MeasuredHuntStats>,
) -> HuntSimRow {
    let primary_slot = &hunt.slots[0];
    let avg_enemy_lv = ((u32::from(hunt.min_lv) + u32::from(hunt.max_lv)) / 2).max(1) as u16;
    let enemy_stats = compute_raw_stats(
        primary_slot.dex,
        primary_slot.hp,
        primary_slot.atk,
        primary_slot.def,
        primary_slot.spa,
        primary_slot.spd,
        primary_slot.spe,
        avg_enemy_lv,
        IvSet::uniform(15),
        None,
        hunt.bulk_mult,
    );

    let player_gcd = calc_pokeafk_gcd_secs(spec.level, stats.spe);
    let enemy_gcd = calc_pokeafk_gcd_secs(avg_enemy_lv, enemy_stats.spe);
    let enemy_hp = f64::from(enemy_stats.hp.max(1));

    // Avalia cada golpe do kit real respeitando GCD, cooldown real e dano em área (bandos 2–3)
    struct MoveEval<'a> {
        mv: &'a MoveSpec,
        eff: f64,
        single_dmg: f64,
        aoe_dmg: f64,
        effective_cd: f64,
        dps_pack: f64,
    }

    let mut evals: Vec<MoveEval<'_>> = Vec::with_capacity(moves.len());
    for mv in moves {
        let eff = dual_type_effectiveness(mv.move_type, hunt.enemy_primary, hunt.enemy_secondary);
        if eff <= 0.0 || (primary_slot.dex == 292 && eff <= 1.0) {
            continue;
        }
        let stab = mv.move_type == species.primary || Some(mv.move_type) == species.secondary;
        let (off_stat, def_stat) = match mv.category {
            MoveCategory::Physical => (stats.atk, enemy_stats.def),
            MoveCategory::Special => (stats.spa, enemy_stats.spd),
        };
        let single_dmg = calc_pokeafk_damage(
            spec.level,
            mv.power,
            off_stat,
            def_stat,
            stab,
            eff,
            false,
            primary_slot.dex,
        );
        let aoe_dmg = if mv.is_aoe {
            calc_pokeafk_damage(
                spec.level,
                mv.power,
                off_stat,
                def_stat,
                stab,
                eff,
                true,
                primary_slot.dex,
            )
        } else {
            single_dmg
        };
        let effective_cd = mv.cooldown_secs.max(player_gcd);
        let dps_single = single_dmg / effective_cd;
        let dps_pack = if mv.is_aoe {
            (aoe_dmg * PACK_AVG_SIZE) / effective_cd
        } else {
            dps_single
        };
        evals.push(MoveEval {
            mv,
            eff,
            single_dmg,
            aoe_dmg,
            effective_cd,
            dps_pack,
        });
    }

    // Rotação real de golpes no pokeAFK: usa golpes em cooldown respeitando GCD global
    let (best_move, best_eff, best_hits, combat_secs_per_kill, used_aoe_pack) = if evals.is_empty()
    {
        (&moves[0], 0.0, 40u32, 60.0, false)
    } else {
        evals.sort_by(|a, b| b.dps_pack.total_cmp(&a.dps_pack));
        let top = &evals[0];

        // Calcula DPS sustentado da rotação (até 4 golpes disponíveis sem exceder 1 cast por GCD)
        let mut remaining_gcd_budget = 1.0 / player_gcd; // casts/s máximo permitido pelo GCD
        let mut sustained_pack_dps = 0.0;
        let mut sustained_single_dps = 0.0;
        let mut any_aoe = false;

        for ev in &evals {
            if remaining_gcd_budget <= 0.001 {
                break;
            }
            let casts_per_sec = (1.0 / ev.effective_cd).min(remaining_gcd_budget);
            remaining_gcd_budget -= casts_per_sec;
            sustained_single_dps += ev.single_dmg * casts_per_sec;
            if ev.mv.is_aoe {
                any_aoe = true;
                sustained_pack_dps += ev.aoe_dmg * PACK_AVG_SIZE * casts_per_sec;
            } else {
                sustained_pack_dps += ev.single_dmg * casts_per_sec;
            }
        }

        // Tempo para abater 1 inimigo (em bando se tiver AoE, senão 1x1)
        let (ttk_per_kill, hits_to_kill) = if any_aoe {
            // Para 1-hit KO em área, cada ciclo de bando limpa PACK_AVG_SIZE alvos
            let hits_top = (enemy_hp / top.aoe_dmg.max(1.0)).ceil().clamp(1.0, 40.0) as u32;
            let raw_pack_ttk = (enemy_hp * PACK_AVG_SIZE) / sustained_pack_dps.max(1.0);
            let min_first_cast = player_gcd / PACK_AVG_SIZE;
            ((raw_pack_ttk / PACK_AVG_SIZE).max(min_first_cast), hits_top)
        } else {
            let hits_top = (enemy_hp / top.single_dmg.max(1.0)).ceil().clamp(1.0, 40.0) as u32;
            let raw_single_ttk = enemy_hp / sustained_single_dps.max(1.0);
            (raw_single_ttk.max(player_gcd), hits_top)
        };

        (top.mv, top.eff, hits_to_kill, ttk_per_kill, any_aoe)
    };

    // Tempo real por abate = combate + deslocamento/respawn do mapa (`wildSpawnEveryMs = 1500ms`)
    // Em bandos com AoE, o deslocamento é amortizado pelos ~2.35 inimigos do bando;
    // golpes single-target pagam respawn + caminhada por alvo.
    let travel_and_spawn_per_kill = if used_aoe_pack {
        (WALK_REPOSITION_SECS + WILD_SPAWN_EVERY_SECS * 0.72) / PACK_AVG_SIZE
            + WILD_SPAWN_EVERY_SECS * 0.65
    } else {
        WALK_REPOSITION_SECS + WILD_SPAWN_EVERY_SECS * 0.85
    };
    let raw_cycle_secs = (combat_secs_per_kill + travel_and_spawn_per_kill).max(1.85);

    // Dano real recebido do inimigo por abate (IA escolhe o melhor STAB entre tipo primário e secundário)
    let eff_primary =
        dual_type_effectiveness(hunt.enemy_primary, species.primary, species.secondary);
    let eff_secondary = hunt
        .enemy_secondary
        .map(|sec| dual_type_effectiveness(sec, species.primary, species.secondary))
        .unwrap_or(0.0);
    let enemy_eff = eff_primary.max(eff_secondary);
    let enemy_is_special = enemy_stats.spa >= enemy_stats.atk;
    let (e_off, p_def) = if enemy_is_special {
        (enemy_stats.spa, stats.spd)
    } else {
        (enemy_stats.atk, stats.def)
    };
    let enemy_move_power = if avg_enemy_lv >= 140 {
        85
    } else if avg_enemy_lv >= 80 {
        70
    } else if avg_enemy_lv >= 40 {
        55
    } else {
        40
    };
    let single_enemy_hit = calc_pokeafk_damage(
        avg_enemy_lv,
        enemy_move_power,
        e_off,
        p_def,
        true,
        enemy_eff,
        false,
        species.dex_id,
    );

    // Tempo de exposição ao inimigo: inimigos mais rápidos ou com nível muito acima acertam antes;
    // em bandos, inimigos do bando atacam em paralelo durante o abate.
    let speed_penalty = if enemy_stats.spe > stats.spe {
        1.0
    } else if best_hits <= 1 {
        0.35
    } else {
        0.75
    };
    let exposure_secs = if used_aoe_pack {
        (combat_secs_per_kill * PACK_AVG_SIZE).max(player_gcd)
    } else {
        combat_secs_per_kill.max(player_gcd)
    };
    let expected_hits_taken = ((exposure_secs / (enemy_gcd * 1.65)) + speed_penalty).max(
        if enemy_stats.spe > stats.spe {
            1.0
        } else {
            0.25
        },
    );
    let damage_taken_per_kill = (single_enemy_hit * expected_hits_taken * 10.0).round() / 10.0;

    let player_hp = f64::from(stats.hp.max(1));
    let risk_pct = ((damage_taken_per_kill / player_hp) * 100.0 * 10.0).round() / 10.0;
    let risk_level = RiskLevel::from_pct(risk_pct);

    // Penalidade real de cura/desmaios no ritmo de abates/h:
    // - Seguro (≤ 25%): cura passiva/automática cobre sem perda relevante
    // - Perigo (25%–50%): precisa aguardar cooldown de poção (7s) periodicamente
    // - Alto risco (> 50%): desmaios frequentes custam 28s (`fallenMs` + `backToHunt`) por desmaio!
    let effective_cycle_secs = match risk_level {
        RiskLevel::Safe => raw_cycle_secs,
        RiskLevel::Danger => {
            let kills_before_heal = (50.0 / risk_pct.max(1.0)).max(1.0);
            raw_cycle_secs + (HEAL_COOLDOWN_SECS * 0.25) / kills_before_heal
        }
        RiskLevel::HighRisk => {
            // Quantos abates aguenta antes de desmaiar (se single_enemy_hit >= HP, desmaia quase todo encontro!)
            let kills_before_faint = (100.0 / risk_pct.max(1.0)).clamp(0.15, 2.0);
            raw_cycle_secs + FALLEN_PENALTY_SECS / kills_before_faint
        }
    };

    let best_kph = if best_eff <= 0.0 {
        0.0
    } else {
        3600.0 / effective_cycle_secs
    };

    let xp_mult = if spec.xp_bonus_mult.is_finite() && spec.xp_bonus_mult > 1.0 {
        spec.xp_bonus_mult
    } else if spec.vip_active {
        VIP_XP_MULTIPLIER
    } else {
        1.0
    };
    let base_xp_per_kill = calc_hunt_xp_per_kill(hunt);
    let xp_per_kill = (base_xp_per_kill * xp_mult).round();
    let model_xp_per_hour = (best_kph * base_xp_per_kill * xp_mult).round();
    let pokemon_xp_per_hour = model_xp_per_hour;

    let (measured_xp_per_hour, measured_sessions, effective_xp_per_hour, xp_source) =
        if let Some(m) = measured {
            let eff_xp = if m.avg_xp_per_hour_real > 0.0 {
                m.avg_xp_per_hour_real.round()
            } else {
                model_xp_per_hour
            };
            (
                Some(m.avg_xp_per_hour_real.round()),
                Some(m.session_count),
                eff_xp,
                "measured".to_string(),
            )
        } else {
            (None, None, model_xp_per_hour, "model".to_string())
        };

    let xp_next = xp_to_next_level(spec.level);
    let time_next_secs = if effective_xp_per_hour > 0.0 {
        (xp_next / effective_xp_per_hour) * 3600.0
    } else {
        0.0
    };

    let (time_target_secs, time_target_label) = match spec.target_level {
        Some(target) if target > spec.level => {
            let xp_gap = xp_between_levels(spec.level, target);
            let secs = if effective_xp_per_hour > 0.0 {
                (xp_gap / effective_xp_per_hour) * 3600.0
            } else {
                0.0
            };
            (Some(secs.round()), Some(format_duration_pt(secs)))
        }
        _ => (None, None),
    };

    let mut enemy_types = vec![hunt.enemy_primary.pt_name().to_string()];
    if let Some(sec) = hunt.enemy_secondary {
        enemy_types.push(sec.pt_name().to_string());
    }

    HuntSimRow {
        hunt_id: hunt.id.clone(),
        hunt_name: hunt.name.clone(),
        region: hunt.region.clone(),
        enemy_species: hunt.enemy_species.clone(),
        enemy_level: avg_enemy_lv,
        enemy_types,
        trainer_level_req: hunt.trainer_level_req,
        badges_req: hunt.badges_req,
        pass_req: hunt_pass_req(hunt).map(String::from),
        horde_size: if used_aoe_pack { 2 } else { 1 },
        best_move: best_move.name.clone(),
        move_type: best_move.move_type.pt_name().to_string(),
        move_is_aoe: best_move.is_aoe,
        type_multiplier: best_eff,
        hits_to_kill: best_hits,
        kills_per_hour: (best_kph * 10.0).round() / 10.0,
        damage_taken_per_kill,
        risk_pct,
        risk_level,
        risk_label: risk_level.pt_label().to_string(),
        xp_per_kill,
        pokemon_xp_per_hour,
        model_xp_per_hour,
        measured_xp_per_hour,
        measured_sessions,
        effective_xp_per_hour,
        xp_source,
        time_to_next_level_secs: time_next_secs.round(),
        time_to_next_level_label: format_duration_pt(time_next_secs),
        time_to_target_level_secs: time_target_secs,
        time_to_target_level_label: time_target_label,
    }
}

/// Hunt a que um nome salvo se refere: nome ou id exato; senão, espécie ou trecho do nome, mas
/// só quando aponta para uma única hunt ("Abra" não pode valer para "Kadabra").
fn resolve_hunt<'a>(name: &str, hunts: &'a [RealHuntDef]) -> Option<&'a RealHuntDef> {
    let q = name.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    let exact = hunts
        .iter()
        .find(|h| h.name.to_lowercase() == q || h.id.to_lowercase() == q);
    if exact.is_some() {
        return exact;
    }
    let only = |pred: &dyn Fn(&RealHuntDef) -> bool| {
        let mut found = hunts.iter().filter(|h| pred(h));
        found.next().filter(|_| found.next().is_none())
    };
    only(&|h| h.enemy_species.to_lowercase() == q)
        .or_else(|| only(&|h| h.name.to_lowercase().split(" · ").any(|part| part == q)))
}

fn index_measured_by_hunt<'m, 'h>(
    measured: &'m HashMap<String, MeasuredHuntStats>,
    hunts: &'h [RealHuntDef],
) -> HashMap<&'h str, &'m MeasuredHuntStats> {
    let mut out: HashMap<&str, &MeasuredHuntStats> = HashMap::new();
    for (name, stats) in measured {
        if let Some(hunt) = resolve_hunt(name, hunts) {
            let entry = out.entry(hunt.id.as_str()).or_insert(stats);
            if stats.last_recorded_at > entry.last_recorded_at {
                *entry = stats;
            }
        }
    }
    out
}

fn hunt_passes_filter(hunt: &RealHuntDef, filters: &HuntFilters) -> bool {
    if let Some(t_lvl) = filters.trainer_level {
        if hunt.trainer_level_req > t_lvl {
            return false;
        }
    }
    if let Some(ref br) = filters.badges_by_region {
        let region_badges = match hunt.region_id.as_str() {
            "kanto" => br.kanto,
            "johto" => br.johto,
            "hoenn" => br.hoenn,
            // O jogo chama Sinnoh de "boreal".
            "boreal" => br.sinnoh,
            _ => br.kanto.max(br.johto).max(br.hoenn).max(br.sinnoh),
        };
        if hunt.badges_req > region_badges {
            return false;
        }
    } else if let Some(badges) = filters.badges {
        if hunt.badges_req > badges {
            return false;
        }
    }
    if !filters.regions.is_empty()
        && !filters.regions.iter().any(|r| {
            r.eq_ignore_ascii_case(&hunt.region) || r.eq_ignore_ascii_case(&hunt.region_id)
        })
    {
        return false;
    }
    if !filters.include_locked_passes {
        if let Some(req) = hunt_pass_req(hunt) {
            if !filters
                .owned_passes
                .iter()
                .any(|p| p.eq_ignore_ascii_case(req))
            {
                return false;
            }
        }
    }
    if let Some(ref q) = filters.search {
        let ql = q.trim().to_ascii_lowercase();
        if !ql.is_empty()
            && !hunt.name.to_ascii_lowercase().contains(&ql)
            && !hunt.enemy_species.to_ascii_lowercase().contains(&ql)
            && !hunt.region.to_ascii_lowercase().contains(&ql)
            && !hunt.id.to_ascii_lowercase().contains(&ql)
        {
            return false;
        }
    }
    true
}

// ---------------------------------------------------------------------------
// APIs Públicas da Fase 4

/// Natureza ofensiva ideal para a espécie.
pub fn best_nature_for_species(species: &SpeciesDef) -> &'static str {
    if species.spa > species.atk {
        "Modest"
    } else if species.atk > species.spa {
        "Adamant"
    } else if species.spe >= species.spa {
        "Timid"
    } else {
        "Modest"
    }
}

/// Seleciona o melhor moveset "coringa" (até 4 golpes reais da espécie) priorizando STAB,
/// alinhamento físico/especial, AoE em bandos e cobertura de tipos.
pub fn best_moveset_for_species(species: &SpeciesDef, level: u16) -> Vec<MoveSpec> {
    let pool = species.default_moves();
    if pool.len() <= 1 {
        return pool;
    }
    let nat = best_nature_for_species(species);
    let stats = compute_stats(species, level.max(1), IvSet::uniform(25), Some(nat));
    let gcd = calc_pokeafk_gcd_secs(level.max(1), stats.spe);

    let mut scored: Vec<(f64, MoveSpec)> = pool
        .into_iter()
        .map(|mv| {
            let stab = if mv.move_type == species.primary || Some(mv.move_type) == species.secondary
            {
                1.5
            } else {
                1.0
            };
            let off_stat = match mv.category {
                MoveCategory::Physical => f64::from(stats.atk),
                MoveCategory::Special => f64::from(stats.spa),
            };
            let eff_cd = mv.cooldown_secs.max(gcd);
            let aoe_bonus = if mv.is_aoe {
                PACK_AVG_SIZE * live_combat_constants().area_factor * 1.45
            } else {
                1.0
            };
            // Penaliza golpes de auto-confusão ou recarga extrema (ex.: Thrash, Hyper Beam, Explosion)
            let name_low = mv.name.to_ascii_lowercase();
            let drawback_mult = if name_low.contains("explosion")
                || name_low.contains("self-destruct")
                || name_low.contains("selfdestruct")
            {
                0.15
            } else if name_low == "thrash"
                || name_low == "petal dance"
                || name_low == "hyper beam"
                || name_low == "giga impact"
                || name_low == "frenzy plant"
                || name_low == "blast burn"
                || name_low == "hydro cannon"
            {
                0.30
            } else {
                1.0
            };
            // Bônus leve para golpes que acertam super efetivo (2×) em vários tipos (cobertura real)
            let se_count = all_types()
                .iter()
                .filter(|&&def| dual_type_effectiveness(mv.move_type, def, None) > 1.5)
                .count();
            let coverage_bonus = 1.0 + (se_count as f64) * 0.06;
            let avg_type_eff = all_types()
                .iter()
                .map(|&def| dual_type_effectiveness(mv.move_type, def, None))
                .sum::<f64>()
                / all_types().len() as f64;
            let score = (f64::from(mv.power)
                * off_stat
                * stab
                * aoe_bonus
                * avg_type_eff
                * coverage_bonus
                * drawback_mult)
                / eff_cd;
            (score, mv)
        })
        .collect();

    scored.sort_by(|a, b| b.0.total_cmp(&a.0));

    // Garante diversidade de tipos sem perder o melhor golpe principal
    let mut selected: Vec<MoveSpec> = Vec::with_capacity(4);
    let mut leftovers: Vec<MoveSpec> = Vec::new();
    for (_, mv) in scored {
        if selected.len() >= 4 {
            break;
        }
        let same_type_count = selected
            .iter()
            .filter(|m| m.move_type == mv.move_type)
            .count();
        if same_type_count == 0 || (same_type_count == 1 && mv.is_aoe && selected.len() < 2) {
            selected.push(mv);
        } else {
            leftovers.push(mv);
        }
    }
    for mv in leftovers {
        if selected.len() >= 4 {
            break;
        }
        selected.push(mv);
    }
    selected
}

/// Resolve espécie (liberada ou lendária, priorizando override vivo do bundle `pokeafk.io`)
/// e retorna o moveset perfeito + natureza recomendada.
pub fn perfect_moveset_for_species_name(
    name: &str,
    level: u16,
) -> Option<(String, Vec<MoveSpec>, &'static str)> {
    let base = find_species(name).or_else(|| find_species_any(name))?;
    let live = live_species_override(base.dex_id);
    let sp = live.as_ref().unwrap_or(base);
    let moves = best_moveset_for_species(sp, level);
    let nature = best_nature_for_species(sp);
    Some((sp.name.clone(), moves, nature))
}

pub fn simulate_hunts(
    request: &HuntSimRequest,
    measured: &HashMap<String, MeasuredHuntStats>,
) -> HuntSimResponse {
    let requested = find_species(&request.pokemon.species)
        .or_else(|| find_species_any(&request.pokemon.species));
    // Espécie desconhecida não vira a de referência em silêncio: a resposta sai sem hunts.
    let species_recognized = requested.is_some();
    let base_species = requested
        .or_else(|| find_species(REFERENCE_SPECIES))
        .expect("catálogo real do pokeafk.io não pode estar vazio");
    let live_sp = live_species_override(base_species.dex_id);
    let species = live_sp.as_ref().unwrap_or(base_species);
    let ivs = request.pokemon.effective_ivs();
    let stats = compute_stats_with_shiny(
        species,
        request.pokemon.level,
        ivs,
        request.pokemon.nature.as_deref(),
        request.pokemon.is_shiny,
    );
    let moves = if request.pokemon.moves.is_empty() {
        species.default_moves()
    } else {
        request.pokemon.moves.clone()
    };

    let active_hunts = active_real_hunts();
    let measured_by_hunt = index_measured_by_hunt(measured, &active_hunts);
    let mut rows: Vec<HuntSimRow> = active_hunts
        .iter()
        .filter(|h| species_recognized && hunt_passes_filter(h, &request.filters))
        .map(|h| {
            let entry = measured_by_hunt.get(h.id.as_str()).copied();
            simulate_single_hunt(&request.pokemon, species, &stats, &moves, h, entry)
        })
        .filter(|row| match request.filters.max_risk {
            Some(limit) => row.risk_level.rank() <= limit.rank(),
            None => true,
        })
        .collect();

    rows.sort_by(|a, b| {
        b.effective_xp_per_hour
            .total_cmp(&a.effective_xp_per_hour)
            .then_with(|| b.kills_per_hour.total_cmp(&a.kills_per_hour))
    });

    let mut types = vec![species.primary.pt_name().to_string()];
    if let Some(sec) = species.secondary {
        types.push(sec.pt_name().to_string());
    }

    HuntSimResponse {
        species_recognized,
        species: if species_recognized {
            species.name.clone()
        } else {
            request.pokemon.species.clone()
        },
        level: request.pokemon.level.max(1),
        types,
        stats,
        moves,
        results: rows,
    }
}

pub fn compare_all_trainer_pokemon(
    trainer: &TrainerState,
    filters: &HuntFilters,
    measured: &HashMap<String, MeasuredHuntStats>,
) -> Vec<PokemonBestHuntSummary> {
    let mut effective_filters = filters.clone();
    if effective_filters.trainer_level.is_none() {
        effective_filters.trainer_level = trainer.trainer_level.map(|v| v.min(1000) as u16);
    }
    if effective_filters.badges.is_none() && !trainer.badges.is_empty() {
        effective_filters.badges = Some(trainer.badges.len().min(16) as u8);
    }

    let mut out = Vec::new();
    for snap in trainer.all_pokemon() {
        let spec = PokemonSimSpec::from_snapshot(snap, trainer.vip_active);
        let sim = simulate_hunts(
            &HuntSimRequest {
                pokemon: spec.clone(),
                filters: effective_filters.clone(),
            },
            measured,
        );
        if let Some(best) = sim.results.first() {
            out.push(PokemonBestHuntSummary {
                species: sim.species,
                nickname: snap.nickname.clone(),
                storage: snap.storage.clone(),
                level: sim.level,
                iv_pct: spec.effective_ivs().avg_pct(),
                nature: snap.nature.clone(),
                is_shiny: snap.is_shiny,
                best_hunt_name: best.hunt_name.clone(),
                best_hunt_region: best.region.clone(),
                effective_xp_per_hour: best.effective_xp_per_hour,
                model_xp_per_hour: best.model_xp_per_hour,
                measured_xp_per_hour: best.measured_xp_per_hour,
                kills_per_hour: best.kills_per_hour,
                risk_level: best.risk_level,
                risk_label: best.risk_label.clone(),
                risk_pct: best.risk_pct,
                time_to_next_level_label: best.time_to_next_level_label.clone(),
            });
        }
    }

    out.sort_by(|a, b| {
        b.effective_xp_per_hour
            .total_cmp(&a.effective_xp_per_hour)
            .then_with(|| b.level.cmp(&a.level))
    });
    out
}

pub fn compare_two_pokemon(
    left: &PokemonSimSpec,
    right: &PokemonSimSpec,
    filters: &HuntFilters,
    measured: &HashMap<String, MeasuredHuntStats>,
) -> PokemonComparisonResult {
    let left_sim = simulate_hunts(
        &HuntSimRequest {
            pokemon: left.clone(),
            filters: filters.clone(),
        },
        measured,
    );
    let right_sim = simulate_hunts(
        &HuntSimRequest {
            pokemon: right.clone(),
            filters: filters.clone(),
        },
        measured,
    );

    let left_best = left_sim
        .results
        .first()
        .map(|r| r.effective_xp_per_hour)
        .unwrap_or(0.0);
    let right_best = right_sim
        .results
        .first()
        .map(|r| r.effective_xp_per_hour)
        .unwrap_or(0.0);

    let left_side = PokemonComparisonSide {
        species: left_sim.species.clone(),
        label: left
            .label
            .clone()
            .unwrap_or_else(|| format!("{} Nv. {}", left_sim.species, left_sim.level)),
        level: left_sim.level,
        types: left_sim.types,
        iv_pct: left.effective_ivs().avg_pct(),
        nature: left.nature.clone().unwrap_or_else(|| "Neutra".to_string()),
        stats: left_sim.stats.clone(),
        top_hunts: left_sim.results.into_iter().take(8).collect(),
        best_xp_per_hour: left_best,
    };

    let right_side = PokemonComparisonSide {
        species: right_sim.species.clone(),
        label: right
            .label
            .clone()
            .unwrap_or_else(|| format!("{} Nv. {}", right_sim.species, right_sim.level)),
        level: right_sim.level,
        types: right_sim.types,
        iv_pct: right.effective_ivs().avg_pct(),
        nature: right.nature.clone().unwrap_or_else(|| "Neutra".to_string()),
        stats: right_sim.stats.clone(),
        top_hunts: right_sim.results.into_iter().take(8).collect(),
        best_xp_per_hour: right_best,
    };

    let deltas = StatDeltas {
        hp: i64::from(left_side.stats.hp) - i64::from(right_side.stats.hp),
        atk: i64::from(left_side.stats.atk) - i64::from(right_side.stats.atk),
        def: i64::from(left_side.stats.def) - i64::from(right_side.stats.def),
        spa: i64::from(left_side.stats.spa) - i64::from(right_side.stats.spa),
        spd: i64::from(left_side.stats.spd) - i64::from(right_side.stats.spd),
        spe: i64::from(left_side.stats.spe) - i64::from(right_side.stats.spe),
        total: i64::from(left_side.stats.total) - i64::from(right_side.stats.total),
        bulk_index: ((left_side.stats.bulk_index - right_side.stats.bulk_index) * 10.0).round()
            / 10.0,
        best_xp_per_hour: (left_best - right_best).round(),
    };

    PokemonComparisonResult {
        left: left_side,
        right: right_side,
        deltas,
    }
}

/// Gera a Tier List 2.5.5 nos modos **Farm de XP** (média top-5 hunts seguras/viáveis
/// com desconto por dano recebido) ou **Força geral** (dano ofensivo do kit ótimo de 4 golpes
/// nos 19 tipos incluindo Cristal + bulk/resistência defensiva), nos 4 presets oficiais.
pub fn generate_tier_list_v2(req: &TierListRequest) -> Vec<TierListEntry> {
    let level = req.preset.level();
    let max_viable_hunt_lv = req.preset.max_viable_hunt_lv();
    let filters = HuntFilters {
        trainer_level: Some(req.preset.trainer_level_cap()),
        regions: req.preset.regions(),
        include_locked_passes: false,
        max_risk: Some(RiskLevel::Danger),
        ..HuntFilters::default()
    };

    let pool: &[SpeciesDef] = if req.show_legendaries {
        all_species_including_legendaries()
    } else {
        all_species()
    };

    let filtered_species: Vec<&SpeciesDef> = pool
        .iter()
        .filter(|sp| !req.final_forms_only || sp.is_fully_evolved)
        .collect();

    let mut raw_entries: Vec<(f64, TierListEntry)> = Vec::with_capacity(filtered_species.len());

    // Pré-filtra hunts do preset uma única vez para performance máxima
    let active_hunts = active_real_hunts();
    let preset_hunts: Vec<&RealHuntDef> = active_hunts
        .iter()
        .filter(|h| {
            let avg_lv = ((u32::from(h.min_lv) + u32::from(h.max_lv)) / 2) as u16;
            avg_lv <= max_viable_hunt_lv && hunt_passes_filter(h, &filters)
        })
        .collect();

    let ref_def_stat = (((2.0 * 90.0 + 15.0) * f64::from(level)) / 100.0).floor() + 5.0;

    for sp in filtered_species {
        let best_nature = best_nature_for_species(sp);
        let best_moves = best_moveset_for_species(sp, level);
        let spec = PokemonSimSpec {
            species: sp.name.clone(),
            level,
            ivs: IvSet::uniform(25),
            iv_pct: None,
            nature: Some(best_nature.to_string()),
            moves: best_moves.clone(),
            vip_active: false,
            xp_bonus_mult: 1.0,
            target_level: None,
            is_shiny: false,
            label: None,
        };
        let stats = compute_stats(sp, level, spec.ivs, spec.nature.as_deref());

        let mut hunt_rows: Vec<HuntSimRow> = preset_hunts
            .iter()
            .map(|h| simulate_single_hunt(&spec, sp, &stats, &best_moves, h, None))
            .filter(|r| r.risk_level.rank() <= RiskLevel::Danger.rank() && r.kills_per_hour > 0.0)
            .collect();

        hunt_rows.sort_by(|a, b| {
            b.effective_xp_per_hour
                .total_cmp(&a.effective_xp_per_hour)
                .then_with(|| b.kills_per_hour.total_cmp(&a.kills_per_hour))
        });

        let safe_rows: Vec<&HuntSimRow> = hunt_rows
            .iter()
            .filter(|r| r.risk_level == RiskLevel::Safe)
            .collect();
        let ranked_pool: Vec<&HuntSimRow> = if !safe_rows.is_empty() {
            safe_rows
        } else {
            hunt_rows.iter().collect()
        };

        let best = ranked_pool.first().copied();
        let best_xp = best.map(|b| b.effective_xp_per_hour).unwrap_or(0.0);
        let best_kph = best.map(|b| b.kills_per_hour).unwrap_or(0.0);
        let best_name = best
            .map(|b| b.hunt_name.clone())
            .unwrap_or_else(|| "—".to_string());
        let risk_label = best
            .map(|b| b.risk_label.clone())
            .unwrap_or_else(|| "—".to_string());

        let score = match req.mode {
            TierListMode::FarmXp => {
                if ranked_pool.is_empty() {
                    0.0
                } else {
                    let take = ranked_pool.len().min(5);
                    let sum_adj: f64 = ranked_pool[..take]
                        .iter()
                        .map(|r| {
                            let dmg_discount = 1.0 - (r.risk_pct.clamp(0.0, 50.0) / 250.0);
                            r.effective_xp_per_hour * dmg_discount
                        })
                        .sum();
                    (sum_adj / take as f64) / 1000.0
                }
            }
            TierListMode::GeneralStrength => {
                let gcd = calc_pokeafk_gcd_secs(level, stats.spe);
                let mut total_off_dps = 0.0;
                for &def_type in all_types() {
                    let mut best_vs_type = 0.0f64;
                    for mv in &best_moves {
                        let eff = dual_type_effectiveness(mv.move_type, def_type, None);
                        if eff <= 0.0 {
                            continue;
                        }
                        let stab = mv.move_type == sp.primary || Some(mv.move_type) == sp.secondary;
                        let off_stat = match mv.category {
                            MoveCategory::Physical => stats.atk,
                            MoveCategory::Special => stats.spa,
                        };
                        let dmg = calc_pokeafk_damage(
                            level,
                            mv.power,
                            off_stat,
                            ref_def_stat.max(1.0) as u32,
                            stab,
                            eff,
                            false,
                            0,
                        );
                        let eff_cd = mv.cooldown_secs.max(gcd);
                        let aoe_factor = if mv.is_aoe { 1.25 } else { 1.0 };
                        let dps = (dmg * aoe_factor) / eff_cd;
                        if dps > best_vs_type {
                            best_vs_type = dps;
                        }
                    }
                    total_off_dps += best_vs_type;
                }
                let avg_off_dps = total_off_dps / all_types().len() as f64;

                // Resistência defensiva média contra os 19 tipos (incluindo Cristal)
                let avg_incoming_mult: f64 = all_types()
                    .iter()
                    .map(|&atk_t| dual_type_effectiveness(atk_t, sp.primary, sp.secondary))
                    .sum::<f64>()
                    / all_types().len() as f64;
                let type_def_factor = (1.15 / avg_incoming_mult.max(0.45)).clamp(0.65, 1.55);
                let normalized_bulk = (stats.bulk_index / f64::from(level).max(1.0)) * 12.0;
                let def_score = normalized_bulk * type_def_factor;
                let speed_bonus = (f64::from(stats.spe) / f64::from(level).max(1.0)) * 8.0;

                avg_off_dps * 0.65 + def_score * 0.25 + speed_bonus * 0.10
            }
        };

        let mut types = vec![sp.primary.pt_name().to_string()];
        if let Some(sec) = sp.secondary {
            types.push(sec.pt_name().to_string());
        }

        raw_entries.push((
            score,
            TierListEntry {
                rank: 0,
                dex_id: sp.dex_id,
                species: sp.name.clone(),
                region: sp.region.to_string(),
                types,
                tier: String::new(),
                score: (score * 10.0).round() / 10.0,
                bst: sp.bst(),
                stats_total: stats.total,
                bulk_index: stats.bulk_index,
                best_hunt_name: best_name,
                best_xp_per_hour: best_xp,
                best_kills_per_hour: best_kph,
                risk_label,
                recommended_moves: best_moves.iter().map(|m| m.name.clone()).collect(),
                recommended_nature: best_nature.to_string(),
                is_fully_evolved: sp.is_fully_evolved,
                is_legendary: sp.is_legendary,
                stats,
            },
        ));
    }

    raw_entries.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then_with(|| b.1.best_xp_per_hour.total_cmp(&a.1.best_xp_per_hour))
            .then_with(|| a.1.dex_id.cmp(&b.1.dex_id))
    });

    let total = raw_entries.len().max(1);
    raw_entries
        .into_iter()
        .enumerate()
        .map(|(idx, (_, mut entry))| {
            entry.rank = idx + 1;
            let pct = (idx as f64 / total as f64) * 100.0;
            entry.tier = if pct < 8.0 {
                "S".to_string()
            } else if pct < 30.0 {
                "A".to_string()
            } else if pct < 58.0 {
                "B".to_string()
            } else if pct < 82.0 {
                "C".to_string()
            } else {
                "D".to_string()
            };
            entry
        })
        .collect()
}

/// Wrapper retrocompatível para `generate_tier_list(level)` (todas as 456 espécies liberadas).
pub fn generate_tier_list(level: u16) -> Vec<TierListEntry> {
    let preset = if level <= 115 {
        TierListPreset::Lv100KantoJohto
    } else if level <= 250 {
        TierListPreset::Lv150Hoenn
    } else if level <= 400 {
        TierListPreset::Lv350Outland
    } else {
        TierListPreset::Lv450Sinnoh
    };
    generate_tier_list_v2(&TierListRequest {
        mode: TierListMode::FarmXp,
        preset,
        final_forms_only: false,
        show_legendaries: false,
    })
}

/// Auto-verificação de referência: `Blastoise` Nv. 133 em `Magcargo · Burned Tower` = 1.385 abates/h (±5%).
pub fn verify_reference_case(reported_kills_per_hour: Option<f64>) -> ReferenceCheckResult {
    let empty_measured = HashMap::new();
    let req = HuntSimRequest {
        pokemon: PokemonSimSpec {
            species: REFERENCE_SPECIES.to_string(),
            level: REFERENCE_LEVEL,
            ivs: IvSet::uniform(15),
            iv_pct: None,
            nature: Some("Hardy".to_string()),
            moves: Vec::new(),
            vip_active: false,
            xp_bonus_mult: 1.0,
            target_level: None,
            is_shiny: false,
            label: None,
        },
        filters: HuntFilters {
            include_locked_passes: true,
            search: Some(REFERENCE_HUNT_ID.to_string()),
            ..HuntFilters::default()
        },
    };
    let sim = simulate_hunts(&req, &empty_measured);
    let local_kph = sim
        .results
        .iter()
        .find(|r| r.hunt_id == REFERENCE_HUNT_ID)
        .map(|r| r.kills_per_hour)
        .unwrap_or(0.0);

    let effective_kph = reported_kills_per_hour.unwrap_or(local_kph);
    let deviation_pct = (((effective_kph - REFERENCE_EXPECTED_KILLS_PER_HOUR).abs()
        / REFERENCE_EXPECTED_KILLS_PER_HOUR)
        * 1000.0)
        .round()
        / 10.0;
    let within_tolerance = deviation_pct <= REFERENCE_TOLERANCE_PCT;

    let (status, detail) = if within_tolerance {
        (
            EngineHealthStatus::Ok,
            format!(
                "Referência validada: {REFERENCE_SPECIES} Nv. {REFERENCE_LEVEL} em {REFERENCE_HUNT} = {effective_kph:.0} abates/h (esperado {REFERENCE_EXPECTED_KILLS_PER_HOUR:.0}, desvio {deviation_pct:.1}%)."
            ),
        )
    } else {
        (
            EngineHealthStatus::DegradedFormulaChanged,
            format!(
                "Atenção: fórmula divergente detectada ({effective_kph:.0} abates/h vs referência {REFERENCE_EXPECTED_KILLS_PER_HOUR:.0}, desvio {deviation_pct:.1}%). Usando fallback local calibrado ({local_kph:.0} abates/h)."
            ),
        )
    };

    ReferenceCheckResult {
        status,
        species: REFERENCE_SPECIES.to_string(),
        level: REFERENCE_LEVEL,
        hunt_name: REFERENCE_HUNT.to_string(),
        expected_kills_per_hour: REFERENCE_EXPECTED_KILLS_PER_HOUR,
        local_kills_per_hour: local_kph,
        reported_kills_per_hour,
        deviation_pct,
        within_tolerance,
        detail,
    }
}

pub fn estimate_model_xp_for_hunt(
    hunt_name: &str,
    pokemon: Option<&PokemonSimSpec>,
) -> Option<f64> {
    let active_hunts = active_real_hunts();
    let zone = resolve_hunt(hunt_name, &active_hunts)?;

    let spec = pokemon.cloned().unwrap_or_else(|| PokemonSimSpec {
        species: REFERENCE_SPECIES.to_string(),
        level: zone.rec_lv.clamp(15, 160),
        ivs: IvSet::uniform(15),
        iv_pct: None,
        nature: Some("Hardy".to_string()),
        moves: Vec::new(),
        vip_active: false,
        xp_bonus_mult: 1.0,
        target_level: None,
        is_shiny: false,
        label: None,
    });
    let sp = find_species(&spec.species).or_else(|| find_species_any(&spec.species))?;
    let stats = compute_stats_with_shiny(
        sp,
        spec.level,
        spec.effective_ivs(),
        spec.nature.as_deref(),
        spec.is_shiny,
    );
    let moves = if spec.moves.is_empty() {
        sp.default_moves()
    } else {
        spec.moves.clone()
    };
    let row = simulate_single_hunt(&spec, sp, &stats, &moves, zone, None);
    Some(row.model_xp_per_hour)
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn species_catalog_contains_only_real_released_pokeafk_species() {
        let all = all_species();
        assert!(all.len() >= 400, "esperado >= 400 espécies liberadas");
        for sp in all {
            assert!(!sp.name.trim().is_empty());
            assert!(sp.bst() > 100, "{} com BST inválido", sp.name);
            assert!(!sp.default_moves().is_empty());
        }
        assert!(find_species("Blastoise").is_some());
        assert!(find_species("Alakazam").is_some());
        assert!(find_species("Magcargo").is_some());
        assert!(find_species("Garchomp").is_some());
        assert!(find_species("Kyogre").is_none());
        assert!(find_species("Groudon").is_none());
        assert!(find_species("Rayquaza").is_none());
        assert!(find_species("Deoxys").is_none());
        assert!(all_hunts().len() >= 600);
        assert!(all_hunts().iter().any(|h| h.id == "johto-magcargo"));
    }

    #[test]
    fn reference_check_blastoise_lv133_vs_magcargo_is_1385_within_tolerance() {
        let local = verify_reference_case(None);
        assert_eq!(local.status, EngineHealthStatus::Ok);
        assert!(
            local.within_tolerance,
            "Blastoise 133 vs Magcargo fora da tolerância: {} (desvio {}%)",
            local.local_kills_per_hour, local.deviation_pct
        );
        assert!(
            (local.local_kills_per_hour - REFERENCE_EXPECTED_KILLS_PER_HOUR).abs()
                <= REFERENCE_EXPECTED_KILLS_PER_HOUR * (REFERENCE_TOLERANCE_PCT / 100.0)
        );

        let remote_ok = verify_reference_case(Some(1385.0));
        assert_eq!(remote_ok.status, EngineHealthStatus::Ok);
        assert!(remote_ok.within_tolerance);

        let remote_drifted = verify_reference_case(Some(900.0));
        assert_eq!(
            remote_drifted.status,
            EngineHealthStatus::DegradedFormulaChanged
        );
        assert!(!remote_drifted.within_tolerance);
    }

    #[test]
    fn simulate_hunts_applies_filters_risk_tiers_and_measured_override() {
        assert_eq!(RiskLevel::from_pct(0.0), RiskLevel::Safe);
        assert_eq!(RiskLevel::from_pct(25.0), RiskLevel::Safe);
        assert_eq!(RiskLevel::from_pct(25.1), RiskLevel::Danger);
        assert_eq!(RiskLevel::from_pct(50.0), RiskLevel::Danger);
        assert_eq!(RiskLevel::from_pct(50.1), RiskLevel::HighRisk);

        let base_spec = PokemonSimSpec {
            species: "Blastoise".to_string(),
            level: 133,
            ivs: IvSet::uniform(20),
            iv_pct: None,
            nature: Some("Modest".to_string()),
            moves: Vec::new(),
            vip_active: false,
            xp_bonus_mult: 1.0,
            target_level: Some(140),
            is_shiny: false,
            label: None,
        };

        let filtered = simulate_hunts(
            &HuntSimRequest {
                pokemon: base_spec.clone(),
                filters: HuntFilters {
                    trainer_level: Some(100),
                    badges: Some(6),
                    badges_by_region: None,
                    regions: vec!["Kanto".to_string()],
                    owned_passes: Vec::new(),
                    include_locked_passes: false,
                    max_risk: Some(RiskLevel::Safe),
                    search: None,
                },
            },
            &HashMap::new(),
        );
        assert!(!filtered.results.is_empty());
        for row in &filtered.results {
            assert_eq!(row.region, "Kanto");
            assert!(row.trainer_level_req <= 100);
            assert!(row.badges_req <= 6);
            assert!(row.pass_req.is_none());
            assert_eq!(row.risk_level, RiskLevel::Safe);
            assert!(row.time_to_target_level_secs.is_some());
        }

        let mut measured = HashMap::new();
        measured.insert(
            "Magcargo · Burned Tower".to_string(),
            MeasuredHuntStats {
                hunt_name: "Magcargo · Burned Tower".to_string(),
                session_count: 3,
                total_active_minutes: 45.0,
                total_kills: 1000,
                total_faints: 0,
                avg_xp_per_hour_real: 2_345_678.0,
                avg_xp_per_hour_active: 2_400_000.0,
                avg_kills_per_hour: 1333.3,
                faint_rate_per_hour: 0.0,
                last_recorded_at: 1_700_000_000,
            },
        );
        let with_measured = simulate_hunts(
            &HuntSimRequest {
                pokemon: base_spec,
                filters: HuntFilters {
                    include_locked_passes: true,
                    search: Some("johto-magcargo".to_string()),
                    ..HuntFilters::default()
                },
            },
            &measured,
        );
        let mag = with_measured
            .results
            .iter()
            .find(|r| r.hunt_id == "johto-magcargo")
            .expect("hunt johto-magcargo");
        assert_eq!(mag.xp_source, "measured");
        assert_eq!(mag.measured_xp_per_hour, Some(2_345_678.0));
        assert_eq!(mag.effective_xp_per_hour, 2_345_678.0);
        assert_eq!(mag.measured_sessions, Some(3));
    }

    #[test]
    fn compares_all_trainer_pokemon_and_two_pokemon_and_generates_tier_lists() {
        let mut trainer = TrainerState::empty(Uuid::new_v4(), 1_700_000_000);
        trainer.trainer_level = Some(159);
        trainer.vip_active = true;
        trainer.party.push(PokemonSnapshot {
            uid: None,
            species: "Alakazam".to_string(),
            nickname: None,
            level: 149,
            iv_pct: Some(85.0),
            ivs_json: None,
            nature: Some("Modest".to_string()),
            moves: Vec::new(),
            is_shiny: false,
            slot: Some(0),
            storage: "party".to_string(),
        });
        trainer.pc.push(PokemonSnapshot {
            uid: None,
            species: "Caterpie".to_string(),
            nickname: None,
            level: 10,
            iv_pct: Some(50.0),
            ivs_json: None,
            nature: Some("Hardy".to_string()),
            moves: Vec::new(),
            is_shiny: false,
            slot: Some(0),
            storage: "pc".to_string(),
        });

        let all_cmp = compare_all_trainer_pokemon(
            &trainer,
            &HuntFilters {
                include_locked_passes: true,
                ..HuntFilters::default()
            },
            &HashMap::new(),
        );
        assert_eq!(all_cmp.len(), 2);
        assert_eq!(all_cmp[0].species, "Alakazam");
        assert_eq!(all_cmp[1].species, "Caterpie");
        assert!(all_cmp[0].effective_xp_per_hour >= all_cmp[1].effective_xp_per_hour);

        let left = PokemonSimSpec {
            species: "Garchomp".to_string(),
            level: 120,
            ivs: IvSet::uniform(31),
            iv_pct: None,
            nature: Some("Adamant".to_string()),
            moves: Vec::new(),
            vip_active: false,
            xp_bonus_mult: 1.0,
            target_level: None,
            is_shiny: false,
            label: None,
        };
        let right = PokemonSimSpec {
            species: "Caterpie".to_string(),
            level: 120,
            ivs: IvSet::uniform(15),
            iv_pct: None,
            nature: Some("Hardy".to_string()),
            moves: Vec::new(),
            vip_active: false,
            xp_bonus_mult: 1.0,
            target_level: None,
            is_shiny: false,
            label: None,
        };
        let cmp = compare_two_pokemon(
            &left,
            &right,
            &HuntFilters {
                include_locked_passes: true,
                ..HuntFilters::default()
            },
            &HashMap::new(),
        );
        assert!(cmp.deltas.total > 0);
        assert!(cmp.deltas.best_xp_per_hour > 0.0);
        assert!(!cmp.left.top_hunts.is_empty());

        let tier_100 = generate_tier_list(100);
        let tier_150 = generate_tier_list(150);
        assert_eq!(tier_100.len(), all_species().len());
        assert_eq!(tier_150.len(), all_species().len());
        assert_eq!(tier_100[0].rank, 1);
        assert_eq!(tier_100[0].tier, "S");
        let s_count = tier_100.iter().filter(|e| e.tier == "S").count();
        assert!(
            (25..=45).contains(&s_count),
            "Tier S (~8% de 456) fora da faixa realista: {s_count}"
        );
        // Nv. 100 NÃO pode ter Shedinja Lv. 227 como melhor hunt viável!
        for entry in tier_100.iter().take(20) {
            assert!(
                !entry.best_hunt_name.contains("Shedinja"),
                "Shedinja Lv 227 não deve dominar Nv 100: {} -> {}",
                entry.species,
                entry.best_hunt_name
            );
        }
        assert_eq!(tier_100.last().unwrap().tier, "D");
        assert!(tier_150[0].stats_total > tier_100[0].stats_total);
    }

    #[test]
    fn tier_list_v2_modes_presets_final_forms_and_legendaries_toggle() {
        // 1. Default: FarmXp, Lv100KantoJohto, final_forms_only = true, show_legendaries = false
        let default_req = TierListRequest::default();
        let farm_100 = generate_tier_list_v2(&default_req);
        assert!(!farm_100.is_empty());
        assert!(farm_100.len() < all_species().len());
        assert!(farm_100
            .iter()
            .all(|e| e.is_fully_evolved && !e.is_legendary));
        assert!(
            !farm_100
                .iter()
                .any(|e| e.species.eq_ignore_ascii_case("Kyogre")),
            "Kyogre NUNCA deve aparecer quando show_legendaries = false"
        );
        assert!(!farm_100[0].recommended_moves.is_empty());
        assert!(!farm_100[0].recommended_nature.is_empty());

        // 2. show_legendaries = true inclui Kyogre / Mewtwo / Arceus
        let with_leg = generate_tier_list_v2(&TierListRequest {
            mode: TierListMode::FarmXp,
            preset: TierListPreset::Lv150Hoenn,
            final_forms_only: true,
            show_legendaries: true,
        });
        assert!(with_leg
            .iter()
            .any(|e| e.species == "Kyogre" && e.is_legendary));
        assert!(with_leg
            .iter()
            .any(|e| e.species == "Mewtwo" && e.is_legendary));

        // 3. GeneralStrength + Outland e Sinnoh presets
        let strength_outland = generate_tier_list_v2(&TierListRequest {
            mode: TierListMode::GeneralStrength,
            preset: TierListPreset::Lv350Outland,
            final_forms_only: true,
            show_legendaries: false,
        });
        assert!(!strength_outland.is_empty());
        assert_eq!(strength_outland[0].tier, "S");
        assert!(strength_outland[0].score > strength_outland.last().unwrap().score);

        let sinnoh = generate_tier_list_v2(&TierListRequest {
            mode: TierListMode::FarmXp,
            preset: TierListPreset::Lv450Sinnoh,
            final_forms_only: true,
            show_legendaries: false,
        });
        assert!(!sinnoh.is_empty());
        assert!(sinnoh[0].stats_total > farm_100[0].stats_total);
        // Verifica que o preset Sinnoh Nv. 450 usa os multiplicadores reais (sem Happiny distorcida)
        // e que Tyranitar tem Earthquake + Stone Edge no moveset perfeito!
        let (_, tyr_moves, _) =
            perfect_moveset_for_species_name("Tyranitar", 248).expect("Tyranitar");
        let tyr_names: Vec<&str> = tyr_moves.iter().map(|m| m.name.as_str()).collect();
        assert!(
            tyr_names.contains(&"Earthquake") && tyr_names.contains(&"Stone Edge"),
            "Tyranitar deveria ter Earthquake e Stone Edge no moveset perfeito, obtido: {tyr_names:?}"
        );
        for e in sinnoh.iter().take(15) {
            assert!(
                !e.best_hunt_name.contains("Happiny"),
                "Happiny não deve dominar Sinnoh Nv 450: {} -> {}",
                e.species,
                e.best_hunt_name
            );
        }
    }

    #[test]
    fn xp_bonus_mult_badges_by_region_and_perfect_moveset_work() {
        let base = PokemonSimSpec {
            species: "Blastoise".to_string(),
            level: 133,
            ivs: IvSet::uniform(20),
            iv_pct: None,
            nature: Some("Modest".to_string()),
            moves: Vec::new(),
            vip_active: false,
            xp_bonus_mult: 1.0,
            target_level: None,
            is_shiny: false,
            label: None,
        };
        let mut boosted = base.clone();
        boosted.xp_bonus_mult = 5.03;

        let filters = HuntFilters {
            include_locked_passes: true,
            search: Some("johto-magcargo".to_string()),
            ..HuntFilters::default()
        };
        let sim_base = simulate_hunts(
            &HuntSimRequest {
                pokemon: base,
                filters: filters.clone(),
            },
            &HashMap::new(),
        );
        let sim_boost = simulate_hunts(
            &HuntSimRequest {
                pokemon: boosted,
                filters,
            },
            &HashMap::new(),
        );
        let ratio = sim_boost.results[0].model_xp_per_hour / sim_base.results[0].model_xp_per_hour;
        assert!(
            (ratio - 5.03).abs() < 0.02,
            "xp_bonus_mult esperado ~5.03×, obtido {ratio}"
        );
        assert!(!sim_base.moves.is_empty());
        assert!(sim_base.results[0].xp_per_kill > 0.0);

        // Badges por região
        let by_region = simulate_hunts(
            &HuntSimRequest {
                pokemon: PokemonSimSpec {
                    species: "Blastoise".to_string(),
                    level: 133,
                    ivs: IvSet::uniform(20),
                    iv_pct: None,
                    nature: Some("Modest".to_string()),
                    moves: Vec::new(),
                    vip_active: false,
                    xp_bonus_mult: 1.0,
                    target_level: None,
                    is_shiny: false,
                    label: None,
                },
                filters: HuntFilters {
                    badges_by_region: Some(BadgesByRegion {
                        kanto: 2,
                        johto: 8,
                        hoenn: 0,
                        sinnoh: 0,
                    }),
                    regions: vec!["Kanto".to_string()],
                    include_locked_passes: true,
                    ..HuntFilters::default()
                },
            },
            &HashMap::new(),
        );
        assert!(by_region.results.iter().all(|r| r.badges_req <= 2));

        // Moveset perfeito
        let (sp_name, moves, nat) =
            perfect_moveset_for_species_name("Charizard", 150).expect("Charizard moveset");
        assert_eq!(sp_name, "Charizard");
        assert!(!moves.is_empty() && moves.len() <= 4);
        assert_eq!(nat, "Modest");
    }

    #[test]
    fn live_bundle_patch_hot_swaps_combat_constants_and_species() {
        use super::super::species_catalog::{
            apply_live_bundle_patch, clear_live_bundle_overlay, live_combat_constants,
            live_species_override, LiveBundlePatch, LiveCombatPatch, LiveMovePatch,
            LiveSpeciesPatch,
        };

        let patch = LiveBundlePatch {
            game_version: Some("pokeafk-CTPozRo3".to_string()),
            combat: Some(LiveCombatPatch {
                dmg_scale: Some(0.6),
                area_factor: Some(0.75),
                gcd_base_ms: Some(1200.0),
                gcd_min_ms: Some(700.0),
                gcd_max_ms: Some(2000.0),
                pack_spawn_from: Some(4),
                ko_exp_mult: Some(0.30),
                ko_exp_cut: HashMap::from([("242".to_string(), 0.78)]),
                ko_exp_floor: HashMap::from([("johto".to_string(), 420.0)]),
            }),
            species: vec![LiveSpeciesPatch {
                dex_id: 65,
                name: "Alakazam".to_string(),
                primary: "psychic".to_string(),
                secondary: None,
                hp: 55,
                atk: 50,
                def: 45,
                spa: 135,
                spd: 95,
                spe: 120,
                exp_yield: 225,
                is_fully_evolved: true,
                moves: vec![LiveMovePatch {
                    name: "Psychic".to_string(),
                    move_type: "psychic".to_string(),
                    power: 90,
                    category: MoveCategory::Special,
                    cooldown_secs: 3.0,
                    is_aoe: true,
                }],
            }],
            moves: vec![LiveMovePatch {
                name: "Hydro Pump".to_string(),
                move_type: "water".to_string(),
                power: 110,
                category: MoveCategory::Special,
                cooldown_secs: 5.5,
                is_aoe: true,
            }],
            regions: Vec::new(),
            hunts: Vec::new(),
        };

        let summary = apply_live_bundle_patch(patch);
        assert_eq!(summary.species_updated, 1);
        assert!(summary.combat_updated);
        let live_c = live_combat_constants();
        assert!((live_c.ko_exp_mult - 0.30).abs() < 1e-6);
        assert_eq!(live_c.ko_exp_floor.get("johto"), Some(&420.0));
        let ala = live_species_override(65).expect("live Alakazam");
        assert_eq!(ala.spa, 135);
        assert_eq!(ala.moves[0].name, "Psychic");
        let hp_mv = super::super::species_catalog::lookup_move_spec("hydro-pump")
            .expect("live Hydro Pump lookup");
        assert_eq!(hp_mv.name, "Hydro Pump");
        assert_eq!(hp_mv.power, 110);
        assert!(hp_mv.is_aoe);

        clear_live_bundle_overlay();
        assert!(live_species_override(65).is_none());
    }

    #[test]
    fn saved_hunt_name_never_matches_another_species() {
        let hunts = all_real_hunts();
        let named = |q: &str| resolve_hunt(q, hunts).map(|h| h.name.as_str());
        assert_eq!(named("Abra"), Some("Abra · Rota 24"));
        assert_eq!(
            named("magcargo · burned tower"),
            Some("Magcargo · Burned Tower")
        );
        // Duas hunts de Kadabra: ambíguo não vale para nenhuma.
        assert_eq!(named("Kadabra"), None);
        assert_eq!(named(""), None);
    }

    #[test]
    fn unknown_species_and_unknown_moves_are_not_invented() {
        let request = |species: &str, moves: Vec<MoveSpec>| HuntSimRequest {
            pokemon: PokemonSimSpec {
                species: species.to_string(),
                level: 133,
                ivs: IvSet::uniform(15),
                iv_pct: None,
                nature: None,
                moves,
                vip_active: false,
                xp_bonus_mult: 1.0,
                target_level: None,
                is_shiny: false,
                label: None,
            },
            filters: HuntFilters::default(),
        };
        let unknown = simulate_hunts(&request("TANQUE", Vec::new()), &HashMap::new());
        assert!(!unknown.species_recognized);
        assert_eq!(unknown.species, "TANQUE");
        assert!(unknown.results.is_empty());

        let status = convert_snapshot_moves(
            &[PokemonMove {
                name: "GOLPE DE STATUS INEXISTENTE".to_string(),
                move_type: None,
                power: None,
                cooldown_secs: None,
                is_aoe: false,
            }],
            "Blastoise",
        );
        assert_eq!(status[0].power, 0);
    }
}
