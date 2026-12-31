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
    find_species, find_species_any, find_species_by_dex, live_combat_constants,
    live_species_override, MoveCategory, MoveSpec, RealHuntDef, SpeciesDef,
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
const PACK_AOE_FLOOR_SECS: f64 = 3600.0 / 2897.0; // ~1.2427s/abate em bandos até 9 com golpe em área
const PNT_SETUP_SECS: f64 = 1.4;
const PNT_PER_TTK: f64 = 1.2;
const PNT_FLOOR_SECS: f64 = 1.8;
const PNT_FLOOR_PACK_SECS: f64 = 2.6;
const MOB_EXPOSURE: [f64; 7] = [1.0, 1.0, 1.35, 3.0, 4.4, 5.6, 5.2];
const DODGE_SOFTEN: f64 = 0.5;
const FALLEN_PENALTY_SECS: f64 = 28.0; // fallenMs (20s) + backToHunt.waitMs (8s)
const HEAL_COOLDOWN_SECS: f64 = 7.0;
const VIP_XP_MULTIPLIER: f64 = 1.25;
const TRAINER_XP_MULTIPLIER: f64 = 1.1; // Hse (IT = 1.1 em socialLinks-*.js)
const SHINY_STAT_MULTIPLIER: f64 = 1.5;
const OUTLAND_STAR_SIGN_BONUS: f64 = 0.2; // Vp = { outland: 1 }, q1[1] = 0.2
const VETERAN_PER_LEVELS: u16 = 10;
const VETERAN_BONUS_STEP: f64 = 0.10;
const VETERAN_BONUS_MAX: f64 = 2.0;

/// Remapeamento oficial de níveis do `pokeafk.io` (`vp(region, lv)` em `selectStyle-*.js`):
/// Hoenn escala de `[175..275]` para `[200..300]` (+25 níveis).
pub fn scale_region_level(region_id: &str, lv: u16) -> u16 {
    if region_id.eq_ignore_ascii_case("hoenn") {
        let scaled = (200.0 + (f64::from(lv) - 175.0) * (300.0 - 200.0) / (275.0 - 175.0)).round();
        scaled.clamp(1.0, 2000.0) as u16
    } else {
        lv
    }
}

/// Quota base de monstros no mapa (`$pe(recLv)` em `selectStyle-*.js`): 1 a 6.
pub fn hunt_pack_quota(rec_lv: u16) -> u8 {
    (((f64::from(rec_lv) - 5.0) / 10.0).ceil() as i32).clamp(1, 6) as u8
}

/// Máximo simultâneo no bando (`quota + quotaPlus` quando `quota >= packSpawn.from = 4`): até 9 de uma vez!
pub fn hunt_max_pack_size(rec_lv: u16) -> u8 {
    let q = hunt_pack_quota(rec_lv);
    if q >= live_combat_constants().pack_spawn_from {
        q.saturating_add(3)
    } else {
        q
    }
}

/// Bônus Veterano oficial (`Rse(trainerLv, monLv)`): +10% XP por cada 10 níveis abaixo do treinador (máx. +200%).
pub fn calc_veteran_xp_bonus(trainer_level: Option<u16>, mon_level: u16) -> f64 {
    let Some(tl) = trainer_level else {
        return 0.0;
    };
    let diff = tl.saturating_sub(mon_level);
    let steps = diff / VETERAN_PER_LEVELS;
    (f64::from(steps) * VETERAN_BONUS_STEP).min(VETERAN_BONUS_MAX)
}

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trainer_level: Option<u16>,
    #[serde(default)]
    pub exp_share_active: bool,
    #[serde(default)]
    pub exp_share_party_count: u8,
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
            trainer_level: None,
            exp_share_active: false,
            exp_share_party_count: 1,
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
                accuracy: 100,
                dodge: m.is_aoe,
                high_crit: false,
                multi_hit: 1,
                learn_level: 1,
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
            Self::Lv100KantoJohto => 175,
            Self::Lv150Hoenn => 280,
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
    #[serde(default)]
    pub best_hunt_region: String,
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

/// Bônus de perfeição de IVs oficial do `pokeafk.io` (`kI(ivs)` em `selectStyle-*.js`):
/// soma >= 186 → 1,05×; 163..185 → 1 + 0,025 * (soma - 163) / 22; abaixo de 163 → 1,0×.
fn calc_iv_perfection_mult(ivs: IvSet) -> f64 {
    let sum = u32::from(ivs.hp.min(31))
        + u32::from(ivs.atk.min(31))
        + u32::from(ivs.def.min(31))
        + u32::from(ivs.spa.min(31))
        + u32::from(ivs.spd.min(31))
        + u32::from(ivs.spe.min(31));
    if sum >= 186 {
        1.05
    } else if sum >= 163 {
        1.0 + 0.025 * f64::from(sum - 163) / 22.0
    } else {
        1.0
    }
}

/// Calcula os atributos finais do Pokémon usando a fórmula inteira exata do cliente `pokeafk.io`
/// (Shedinja #292 = 1 HP; Shiny = 1,5× atributos; bônus `kI` para IVs ≥ 163/186).
pub fn compute_stats_with_shiny(
    species: &SpeciesDef,
    level: u16,
    ivs: IvSet,
    nature: Option<&str>,
    is_shiny: bool,
) -> ComputedStats {
    let mult = (if is_shiny { SHINY_STAT_MULTIPLIER } else { 1.0 }) * calc_iv_perfection_mult(ivs);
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

/// Atributos de inimigo selvagem conforme `pNt` em `pokeafk.io`:
/// - Outland aplica `starSign = 1` (+20% nos 6 atributos)
/// - `bulk_mult` da hunt escala **apenas `hp`, `def` e `spd`** (nunca `atk`, `spa` ou `spe`!).
#[allow(clippy::too_many_arguments)]
fn compute_enemy_stats(
    dex_id: u16,
    base_hp: u16,
    base_atk: u16,
    base_def: u16,
    base_spa: u16,
    base_spd: u16,
    base_spe: u16,
    level: u16,
    bulk_mult: f64,
    is_outland: bool,
) -> ComputedStats {
    let region_mult = if is_outland {
        1.0 + OUTLAND_STAR_SIGN_BONUS
    } else {
        1.0
    };
    let mut stats = compute_raw_stats(
        dex_id,
        base_hp,
        base_atk,
        base_def,
        base_spa,
        base_spd,
        base_spe,
        level,
        IvSet::uniform(15),
        None,
        region_mult,
    );
    if bulk_mult.is_finite() && (bulk_mult - 1.0).abs() > 1e-4 && bulk_mult > 0.05 {
        if dex_id != 292 {
            stats.hp = (f64::from(stats.hp) * bulk_mult).round().max(1.0) as u32;
        }
        stats.def = (f64::from(stats.def) * bulk_mult).round().max(1.0) as u32;
        stats.spd = (f64::from(stats.spd) * bulk_mult).round().max(1.0) as u32;
        stats.total = stats.hp + stats.atk + stats.def + stats.spa + stats.spd + stats.spe;
        stats.bulk_index =
            ((f64::from(stats.hp) * ((f64::from(stats.def) + f64::from(stats.spd)) / 2.0)) / 100.0
                * 10.0)
                .round()
                / 10.0;
    }
    stats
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

/// Efetividade de tipo com clamp oficial de Outland (`[0.5, 2.0]` em `selectStyle-*.js`).
fn effective_type_mult(
    attack: PokemonType,
    def_primary: PokemonType,
    def_secondary: Option<PokemonType>,
    is_outland: bool,
) -> f64 {
    let raw = dual_type_effectiveness(attack, def_primary, def_secondary);
    if is_outland {
        raw.clamp(0.5, 2.0)
    } else {
        raw
    }
}

/// Precisão efetiva oficial do `pokeafk.io` (`w_e` em `selectStyle-*.js`, com `dodgeSoften = 0.5`).
fn move_effective_accuracy(mv: &MoveSpec) -> f64 {
    if mv.accuracy == 0 || mv.accuracy >= 100 {
        return 1.0;
    }
    let r = f64::from(mv.accuracy) / 100.0;
    if mv.dodge {
        1.0 - (1.0 - r) * DODGE_SOFTEN
    } else {
        r
    }
}

/// Chance de crítico oficial (`k_e` em `selectStyle-*.js`: `1/8` em golpes high-crit, `1/16` padrão).
fn move_crit_chance(mv: &MoveSpec) -> f64 {
    if mv.high_crit {
        1.0 / 8.0
    } else {
        1.0 / 16.0
    }
}

/// Fórmula inteira oficial de dano do `pokeafk.io` (`U_e` + `DI` em `selectStyle-*.js`)
/// com `dmgScale`, `areaFactor`, `pack` (`1/n` para inimigos em bando) e `extra_mult` (`outland.tune.dmg`).
#[allow(clippy::too_many_arguments)]
fn calc_pokeafk_damage_scaled(
    attacker_lv: u16,
    power: u32,
    off_stat: u32,
    def_stat: u32,
    stab: bool,
    eff: f64,
    multi_target: bool,
    pack_mult: f64,
    extra_mult: f64,
    defender_dex: u16,
) -> f64 {
    if eff <= 0.0 || power <= 1 {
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
    c = (c * 0.925).floor().max(1.0);
    let scale = live.dmg_scale
        * (if multi_target { live.area_factor } else { 1.0 })
        * pack_mult
        * extra_mult;
    (c * scale).round().max(1.0)
}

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
    calc_pokeafk_damage_scaled(
        attacker_lv,
        power,
        off_stat,
        def_stat,
        stab,
        eff,
        multi_target,
        1.0,
        1.0,
        defender_dex,
    )
}

struct RotationDpsResult<'a> {
    dps: f64,
    top_move: Option<&'a MoveSpec>,
    top_eff: f64,
    top_cast_dmg: f64,
}

/// Rotação oficial de DPS `bH(attacker, defender, moves, opt)` do `pokeafk.io`:
/// ordena os golpes por dano esperado por conjuração (`raw * acc * (1 + crit) * blows`) e
/// preenche o orçamento `1 / gcd` com `min(rem, 1 / max(gcd, cd))`.
#[allow(clippy::too_many_arguments)]
fn calc_rotation_dps<'a>(
    att_lv: u16,
    att_primary: PokemonType,
    att_secondary: Option<PokemonType>,
    att_stats: &ComputedStats,
    def_dex: u16,
    def_primary: PokemonType,
    def_secondary: Option<PokemonType>,
    def_stats: &ComputedStats,
    moves: &'a [MoveSpec],
    area_only: bool,
    pack_mult: f64,
    extra_dmg_mult: f64,
    apply_blows: bool,
    is_outland: bool,
) -> RotationDpsResult<'a> {
    let gcd = calc_pokeafk_gcd_secs(att_lv, att_stats.spe);
    let mut scored: Vec<(f64, f64, &'a MoveSpec, f64)> = Vec::with_capacity(moves.len());
    for mv in moves {
        if mv.power <= 1 {
            continue;
        }
        if area_only && !mv.is_aoe {
            continue;
        }
        let eff = effective_type_mult(mv.move_type, def_primary, def_secondary, is_outland);
        if eff <= 0.0 || (def_dex == 292 && eff <= 1.0) {
            continue;
        }
        let stab = mv.move_type == att_primary || Some(mv.move_type) == att_secondary;
        let (off_stat, def_stat) = match mv.category {
            MoveCategory::Physical => (att_stats.atk, def_stats.def),
            MoveCategory::Special => (att_stats.spa, def_stats.spd),
        };
        let raw_dmg = calc_pokeafk_damage_scaled(
            att_lv,
            mv.power,
            off_stat,
            def_stat,
            stab,
            eff,
            area_only,
            pack_mult,
            extra_dmg_mult,
            def_dex,
        );
        if raw_dmg <= 0.0 {
            continue;
        }
        let acc = move_effective_accuracy(mv);
        let crit = move_crit_chance(mv);
        let blows = if apply_blows {
            f64::from(mv.multi_hit.max(1))
        } else {
            1.0
        };
        let cast_dmg = raw_dmg * acc * (1.0 + crit) * blows;
        let eff_cd = mv.cooldown_secs.max(gcd);
        scored.push((cast_dmg, eff_cd, mv, eff));
    }

    if scored.is_empty() {
        return RotationDpsResult {
            dps: 0.0,
            top_move: None,
            top_eff: 0.0,
            top_cast_dmg: 0.0,
        };
    }

    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let top_move = Some(scored[0].2);
    let top_eff = scored[0].3;
    let top_cast_dmg = scored[0].0;

    let mut rem = 1.0 / gcd;
    let mut total_dps = 0.0;
    for (cast_dmg, eff_cd, _, _) in &scored {
        let use_rate = rem.min(1.0 / *eff_cd);
        total_dps += use_rate * *cast_dmg;
        rem -= use_rate;
        if rem <= 1e-9 {
            break;
        }
    }

    RotationDpsResult {
        dps: total_dps,
        top_move,
        top_eff,
        top_cast_dmg,
    }
}

/// Converte XP selvagem (base Pokémon) para XP de treinador oficial (`Hse` em `selectStyle-*.js`:
/// `e > 0 ? max(e + 1, round(e * 1.1)) : 0`).
fn trainer_xp_from_wild_xp(wild_xp: f64) -> f64 {
    if wild_xp <= 0.0 {
        0.0
    } else {
        (wild_xp * TRAINER_XP_MULTIPLIER).round().max(wild_xp + 1.0)
    }
}

/// XP oficial por abate em uma hunt do `pokeafk.io` (`mNt` + `qN` + `sde` + `Hse`):
/// retorna `(wild_pokemon_xp_per_kill, trainer_xp_per_kill)` ponderados pelos slots da hunt
/// com remapeamento real de Hoenn `vp`.
fn calc_hunt_xp_pair_per_kill(hunt: &RealHuntDef) -> (f64, f64) {
    let live = live_combat_constants();
    let total_w: f64 = hunt.slots.iter().map(|s| s.weight).sum::<f64>().max(1.0);
    let floor_region = live
        .ko_exp_floor
        .get(&hunt.region_id)
        .copied()
        .unwrap_or(0.0);
    let mut weighted_wild = 0.0;
    let mut weighted_trainer = 0.0;
    for slot in &hunt.slots {
        let s_min = scale_region_level(&hunt.region_id, slot.min_lv);
        let s_max = scale_region_level(&hunt.region_id, slot.max_lv);
        let avg_lv = ((f64::from(s_min) + f64::from(s_max)) / 2.0).round();
        let cut = live.ko_exp_cut.get(&slot.dex).copied().unwrap_or(1.0);
        let exp_yield = live_species_override(slot.dex)
            .map(|sp| sp.exp_yield)
            .unwrap_or(slot.exp_yield);
        let raw = (f64::from(exp_yield) * cut * avg_lv / 7.0).floor();
        let base_ko = (raw * live.ko_exp_mult).round().max(1.0).max(floor_region);
        let wild_ko = if (hunt.xp_mult - 1.0).abs() > 1e-6 {
            (base_ko * hunt.xp_mult).round().max(1.0)
        } else {
            base_ko
        };
        let trainer_ko = trainer_xp_from_wild_xp(wild_ko);
        let share = slot.weight / total_w;
        weighted_wild += share * wild_ko;
        weighted_trainer += share * trainer_ko;
    }
    (weighted_wild.max(1.0), weighted_trainer.max(1.0))
}

// Curva oficial de XP acumulada por nível do `pokeafk.io` (`o5` + `NO` em `selectStyle-*.js`)
const XP_EXTRA_NODES: [(f64, f64); 21] = [
    (1.0, 0.0),
    (5.0, 500.0),
    (7.0, 850.0),
    (9.0, 1_200.0),
    (10.0, 3_000.0),
    (15.0, 5_000.0),
    (16.0, 6_500.0),
    (19.0, 10_000.0),
    (20.0, 35_000.0),
    (25.0, 60_000.0),
    (30.0, 100_000.0),
    (35.0, 180_000.0),
    (36.0, 300_000.0),
    (40.0, 320_000.0),
    (50.0, 600_000.0),
    (60.0, 800_000.0),
    (70.0, 1_100_000.0),
    (79.0, 1_500_000.0),
    (80.0, 2_500_000.0),
    (90.0, 2_700_000.0),
    (99.0, 3_000_000.0),
];

fn xp_f1_medium_fast(lv: u16) -> f64 {
    if lv <= 1 {
        return 0.0;
    }
    let a = f64::from(lv);
    if lv <= 100 {
        a * a * a
    } else {
        let base_100 = 1_000_000.0;
        let t = (a * (a + 1.0) - 10_100.0) / 2.0;
        (base_100 + 0.03 * base_100 * t / 100.0).floor()
    }
}

fn xp_fo_extra(lv: u16) -> f64 {
    let e = f64::from(lv);
    let mut acc = 0.0;
    for t in 0..XP_EXTRA_NODES.len() {
        let (r, n) = XP_EXTRA_NODES[t];
        if e <= r {
            break;
        }
        let slope = if t + 1 < XP_EXTRA_NODES.len() {
            let (sr, sn) = XP_EXTRA_NODES[t + 1];
            (sn - n) / (sr - r)
        } else if t > 0 {
            let (pr, pn) = XP_EXTRA_NODES[t - 1];
            (n - pn) / (r - pr)
        } else {
            0.0
        };
        let upper = if t + 1 < XP_EXTRA_NODES.len() {
            e.min(XP_EXTRA_NODES[t + 1].0)
        } else {
            e
        };
        let c = upper - r;
        acc += c * n + slope * c * (c - 1.0) / 2.0;
    }
    acc.round()
}

fn xp_ei(e: f64, a: f64, o: f64, t: f64) -> f64 {
    if e <= 0.0 {
        0.0
    } else {
        (t * e + (o - t * a) * (e / a) * ((e - 1.0) / (a - 1.0))).round()
    }
}

fn xp_to_high_extra(lv: u16) -> f64 {
    let start = 100.0;
    let middle = 200.0;
    let target = 300.0;
    let extra_mid = 535_151_667.0;
    let extra_target = 1_903_936_444.0;
    let i = f64::from(lv);
    let d = middle - start;
    let c = target - middle;
    if i <= middle {
        return xp_ei((i - start).max(0.0), d, extra_mid, 0.0);
    }
    let l = extra_mid - xp_ei(d - 1.0, d, extra_mid, 0.0);
    let m = extra_target - extra_mid;
    if i <= target {
        return extra_mid + xp_ei(i - middle, c, m, l);
    }
    let p = m - xp_ei(c - 1.0, c, m, l);
    extra_target + (i - target) * p
}

fn xp_raw_curve(lv: u16) -> f64 {
    xp_f1_medium_fast(lv) + xp_fo_extra(lv) + xp_to_high_extra(lv)
}

/// XP total acumulada oficial do `pokeafk.io` para atingir `level` (`t5` / `NO` em `selectStyle-*.js`).
pub fn xp_required_for_level(level: u16) -> f64 {
    if level <= 1 {
        return 0.0;
    }
    let a225 = xp_raw_curve(225);
    let o_fn = |lv: u16| -> f64 {
        let e = xp_raw_curve(lv);
        if lv <= 225 {
            e
        } else {
            a225 + (1.3 * (e - a225)).round()
        }
    };
    let t340 = o_fn(340);
    let r400 = o_fn(400);
    let n400 = t340 + (2.58 * (r400 - t340)).round();
    if level <= 340 {
        return o_fn(level);
    }
    if level > 400 {
        return n400 + (4.49 * (o_fn(level) - r400)).round();
    }
    // Suavização exponencial oficial entre níveis 340 e 400 (`Dt.rate = 1.0218`)
    let rate = 1.0218_f64;
    let steps = 60usize;
    let mut sum_all = 0.0;
    let mut sum_prefix = 0.0;
    let target_idx = usize::from(level - 340);
    for idx in 0..steps {
        let w = rate.powi(idx as i32);
        sum_all += w;
        if idx < target_idx {
            sum_prefix += w;
        }
    }
    t340 + ((n400 - t340) * sum_prefix / sum_all).round()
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

/// Extrai o nível de um texto `pokemon_build` (ex.: `"Kingdra · Lv135"`, `"Blastoise Nv. 133"`).
fn parse_level_from_build(build: &str) -> Option<u16> {
    let lower = build.to_ascii_lowercase();
    for marker in ["lv.", "lv ", "lv", "nv.", "nv ", "nv", "nível ", "nivel "] {
        if let Some(pos) = lower.find(marker) {
            let after = lower[pos + marker.len()..].trim_start();
            let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(lv) = digits.parse::<u16>() {
                if (1..=2000).contains(&lv) {
                    return Some(lv);
                }
            }
        }
    }
    None
}

/// Verifica se o texto `pokemon_build` pertence à espécie `species_name`.
fn build_matches_species(build: &str, species_name: &str) -> bool {
    let norm_sp = species_name.trim().to_ascii_lowercase();
    if norm_sp.is_empty() {
        return false;
    }
    let norm_build = build.trim().to_ascii_lowercase();
    if norm_build == norm_sp {
        return true;
    }
    // Exige fronteira de palavra para evitar que "Golem" dê falso positivo em "Alolan Golem"
    // ou "Porygon" em "Porygon2".
    if let Some(idx) = norm_build.find(&norm_sp) {
        let before_ok = idx == 0
            || !norm_build[..idx]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphanumeric());
        let after_idx = idx + norm_sp.len();
        let after_ok = after_idx >= norm_build.len()
            || !norm_build[after_idx..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric());
        return before_ok && after_ok;
    }
    false
}

/// Decide se os dados medidos de uma hunt realmente se aplicam ao Pokémon simulado.
///
/// Regra de ouro:
/// 1. Se há sessões atribuídas a builds (`by_build`), só usa a média da build cuja espécie
///    (e nível aproximado, ±25 níveis) corresponde ao Pokémon simulado.
/// 2. Para sessões legadas sem `pokemon_build` (`unattributed_sessions > 0` e nenhuma build
///    compatível), só aplica se o Pokémon realmente aguenta a hunt (`risk_level != HighRisk`)
///    e o XP/h do modelo está numa faixa compatível (`0.20×..4.0×`) — impedindo que uma sessão
///    medida de 2,6 mi/h feita com Kingdra Nv. 135 contamine um Larvitar Nv. 15 com 8 abates/h!
fn match_measured_for_pokemon(
    measured: &MeasuredHuntStats,
    spec: &PokemonSimSpec,
    species_name: &str,
    model_xp_per_hour: f64,
    risk_level: RiskLevel,
) -> Option<(f64, usize)> {
    // 1. Procura build explícita compatível (mesma espécie + nível próximo)
    let mut best_build: Option<(u16, f64, usize)> = None;
    for b in &measured.by_build {
        if !build_matches_species(&b.pokemon_build, species_name) {
            continue;
        }
        if b.avg_xp_per_hour_real <= 0.0 {
            continue;
        }
        let lv_diff = parse_level_from_build(&b.pokemon_build)
            .map(|blv| blv.abs_diff(spec.level))
            .unwrap_or(0);
        if lv_diff > 25 {
            continue;
        }
        // Proteção contra mismatch absurdo (ex.: moveset editado sem dano em hunt suicida)
        if risk_level == RiskLevel::HighRisk && model_xp_per_hour < b.avg_xp_per_hour_real * 0.15 {
            continue;
        }
        match best_build {
            Some((prev_diff, _, _)) if lv_diff >= prev_diff => {}
            _ => best_build = Some((lv_diff, b.avg_xp_per_hour_real, b.session_count)),
        }
    }
    if let Some((_, xp, count)) = best_build {
        return Some((xp.round(), count));
    }

    // 2. Se todas as sessões têm build conhecida e nenhuma bateu com este Pokémon, não aplica!
    if !measured.by_build.is_empty() && measured.unattributed_sessions == 0 {
        return None;
    }

    // 3. Sessões legadas sem `pokemon_build`: só aplica quando o Pokémon é viável na hunt
    //    e o rendimento do modelo é compatível com o medido (cobre até ~5× de bônus de XP).
    if measured.avg_xp_per_hour_real <= 0.0 || risk_level == RiskLevel::HighRisk {
        return None;
    }
    if model_xp_per_hour <= 0.0 {
        return None;
    }
    let ratio = measured.avg_xp_per_hour_real / model_xp_per_hour;
    if !(0.25..=5.5).contains(&ratio) {
        return None;
    }
    Some((
        measured.avg_xp_per_hour_real.round(),
        measured.session_count,
    ))
}

fn fallback_wild_moves(
    primary: PokemonType,
    secondary: Option<PokemonType>,
    avg_lv: u16,
) -> Vec<MoveSpec> {
    let power = if avg_lv >= 120 {
        80
    } else if avg_lv >= 60 {
        65
    } else if avg_lv >= 30 {
        50
    } else {
        40
    };
    let cat_for = |t: PokemonType| match t {
        PokemonType::Fire
        | PokemonType::Water
        | PokemonType::Grass
        | PokemonType::Electric
        | PokemonType::Psychic
        | PokemonType::Ice
        | PokemonType::Dragon
        | PokemonType::Dark
        | PokemonType::Fairy
        | PokemonType::Crystal => MoveCategory::Special,
        _ => MoveCategory::Physical,
    };
    let mut out = vec![MoveSpec {
        name: primary.en_name().to_string(),
        move_type: primary,
        power,
        category: cat_for(primary),
        cooldown_secs: 2.4,
        is_aoe: false,
        accuracy: 100,
        dodge: false,
        high_crit: false,
        multi_hit: 1,
        learn_level: 1,
    }];
    if let Some(sec) = secondary {
        out.push(MoveSpec {
            name: sec.en_name().to_string(),
            move_type: sec,
            power,
            category: cat_for(sec),
            cooldown_secs: 2.4,
            is_aoe: false,
            accuracy: 100,
            dodge: false,
            high_crit: false,
            multi_hit: 1,
            learn_level: 1,
        });
    }
    out
}

fn simulate_single_hunt(
    spec: &PokemonSimSpec,
    species: &SpeciesDef,
    stats: &ComputedStats,
    moves: &[MoveSpec],
    hunt: &RealHuntDef,
    measured: Option<&MeasuredHuntStats>,
) -> HuntSimRow {
    let is_outland = hunt.region_id.eq_ignore_ascii_case("outland");
    let scaled_min_lv = scale_region_level(&hunt.region_id, hunt.min_lv);
    let scaled_max_lv = scale_region_level(&hunt.region_id, hunt.max_lv);
    let scaled_rec_lv = scale_region_level(&hunt.region_id, hunt.rec_lv);
    let avg_enemy_lv = ((u32::from(scaled_min_lv) + u32::from(scaled_max_lv)) / 2).max(1) as u16;
    let pack_quota = hunt_pack_quota(scaled_rec_lv);
    let max_pack_size = hunt_max_pack_size(scaled_rec_lv);
    let is_pack_hunt = pack_quota >= live_combat_constants().pack_spawn_from;
    // Alvos simultâneos efetivos por golpe em área (`1 + 0.65 * (min(quota, 6) - 1)` = até 4.25).
    let eff_pack_targets = if pack_quota > 1 {
        1.0 + 0.65 * (f64::from(pack_quota.min(6)) - 1.0)
    } else {
        1.0
    };
    let pack_dmg_mult = 1.0 / f64::from(pack_quota.max(1));
    let total_w: f64 = hunt.slots.iter().map(|s| s.weight).sum::<f64>().max(1.0);

    // Avalia TODOS os slots da hunt ponderados por peso (`pNt` em `main-*.js`),
    // aplicando `bulk_mult` apenas em HP/Def/SpD e `starSign = 1` (+20%) em Outland.
    let mut weighted_ttk = 0.0;
    let mut weighted_enemy_dps = 0.0;
    let mut weighted_hits = 0.0;
    let mut used_aoe_pack = false;
    let mut any_effective_hit = false;
    let mut primary_best_move: Option<&MoveSpec> = None;
    let mut primary_best_eff = 0.0;

    for (slot_idx, slot) in hunt.slots.iter().enumerate() {
        let share = slot.weight / total_w;
        let s_min = scale_region_level(&hunt.region_id, slot.min_lv);
        let s_max = scale_region_level(&hunt.region_id, slot.max_lv);
        let slot_lv = (((f64::from(s_min) + f64::from(s_max)) / 2.0).round() as u16).max(1);
        let enemy_stats = compute_enemy_stats(
            slot.dex,
            slot.hp,
            slot.atk,
            slot.def,
            slot.spa,
            slot.spd,
            slot.spe,
            slot_lv,
            hunt.bulk_mult,
            is_outland,
        );
        let enemy_hp = f64::from(enemy_stats.hp.max(1));

        let single_rot = calc_rotation_dps(
            spec.level,
            species.primary,
            species.secondary,
            stats,
            slot.dex,
            slot.primary,
            slot.secondary,
            &enemy_stats,
            moves,
            false,
            1.0,
            1.0,
            true,
            is_outland,
        );
        let aoe_rot = if pack_quota > 1 {
            calc_rotation_dps(
                spec.level,
                species.primary,
                species.secondary,
                stats,
                slot.dex,
                slot.primary,
                slot.secondary,
                &enemy_stats,
                moves,
                true,
                1.0,
                1.0,
                true,
                is_outland,
            )
        } else {
            RotationDpsResult {
                dps: 0.0,
                top_move: None,
                top_eff: 0.0,
                top_cast_dmg: 0.0,
            }
        };

        let aoe_pack_dps = aoe_rot.dps * eff_pack_targets;
        let (slot_dps, chosen_rot, slot_aoe) = if aoe_pack_dps > single_rot.dps {
            (aoe_pack_dps, aoe_rot, true)
        } else {
            (single_rot.dps, single_rot, false)
        };

        if slot_dps > 0.0 {
            any_effective_hit = true;
            if slot_aoe {
                used_aoe_pack = true;
            }
            weighted_ttk += share * (enemy_hp / slot_dps);
            let slot_hits = (enemy_hp / chosen_rot.top_cast_dmg.max(1.0))
                .ceil()
                .clamp(1.0, 40.0);
            weighted_hits += share * slot_hits;
        } else {
            weighted_ttk += share * 120.0;
            weighted_hits += share * 40.0;
        }

        if slot_idx == 0 || primary_best_move.is_none() {
            primary_best_move = chosen_rot.top_move;
            primary_best_eff = chosen_rot.top_eff;
        }

        // Dano recebido dos golpes reais do inimigo selvagem neste nível (`lVe`/`ECe` + `packDamage = 1/n`)
        let wild_moves = live_species_override(slot.dex)
            .map(|sp| sp.wild_moves_at_level(slot_lv))
            .or_else(|| find_species_by_dex(slot.dex).map(|sp| sp.wild_moves_at_level(slot_lv)))
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| fallback_wild_moves(slot.primary, slot.secondary, slot_lv));
        let enemy_rot = calc_rotation_dps(
            slot_lv,
            slot.primary,
            slot.secondary,
            &enemy_stats,
            species.dex_id,
            species.primary,
            species.secondary,
            stats,
            &wild_moves,
            false,
            pack_dmg_mult,
            hunt.dmg_mult,
            false,
            is_outland,
        );
        weighted_enemy_dps += share * enemy_rot.dps;
    }

    let best_move = primary_best_move.unwrap_or(&moves[0]);
    let best_eff = primary_best_eff;
    let best_hits = weighted_hits.round().clamp(1.0, 40.0) as u32;

    // Tempo real por abate calibrado com sessões reais e economia oficial (`QP` 2.450–3.000/h,
    // `r4 = 2.450/h`, Magcargo ~2.820/h, Machamp 2.850/h, bandos até 9 com AoE = teto de ~2.897/h).
    let raw_cycle_secs = if !any_effective_hit {
        120.0
    } else if used_aoe_pack && is_pack_hunt {
        (0.90 + weighted_ttk).max(PACK_AOE_FLOOR_SECS)
    } else if used_aoe_pack {
        (1.15 + weighted_ttk).max(1.55)
    } else {
        (PNT_SETUP_SECS + PNT_PER_TTK * weighted_ttk).max(PNT_FLOOR_SECS)
    };

    // Exposição oficial ao bando (`E0.mob[min(n, 6)] * u * p` em `pNt`)
    let mob_factor = MOB_EXPOSURE[usize::from(pack_quota.min(6))];
    let damage_taken_per_kill = if any_effective_hit {
        (mob_factor * weighted_enemy_dps * raw_cycle_secs * 10.0).round() / 10.0
    } else {
        f64::from(stats.hp.max(1))
    };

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
            let kills_before_faint = (100.0 / risk_pct.max(1.0)).clamp(0.15, 2.0);
            raw_cycle_secs + FALLEN_PENALTY_SECS / kills_before_faint
        }
    };

    let best_kph = if !any_effective_hit || best_eff <= 0.0 {
        0.0
    } else {
        3600.0 / effective_cycle_secs
    };

    let xp_mult = if spec.xp_bonus_mult.is_finite() && (spec.xp_bonus_mult - 1.0).abs() > 1e-4 {
        spec.xp_bonus_mult
    } else if spec.vip_active {
        VIP_XP_MULTIPLIER
    } else {
        1.0
    };
    let (wild_xp_per_kill, trainer_xp_per_kill) = calc_hunt_xp_pair_per_kill(hunt);
    let xp_per_kill = (trainer_xp_per_kill * xp_mult).round();
    let model_xp_per_hour = (best_kph * trainer_xp_per_kill * xp_mult).round();
    let veteran_bonus = calc_veteran_xp_bonus(spec.trainer_level, spec.level);
    let exp_share_mult = if spec.exp_share_active {
        let party_n = f64::from(spec.exp_share_party_count.clamp(1, 6));
        0.5 + 0.5 / party_n
    } else {
        1.0
    };
    let pokemon_xp_per_hour =
        (best_kph * wild_xp_per_kill * xp_mult * (1.0 + veteran_bonus) * exp_share_mult).round();

    let (measured_xp_per_hour, measured_sessions, effective_xp_per_hour, xp_source) =
        if let Some((m_xp, m_sessions)) = measured.and_then(|m| {
            match_measured_for_pokemon(m, spec, &species.name, model_xp_per_hour, risk_level)
        }) {
            (Some(m_xp), Some(m_sessions), m_xp, "measured".to_string())
        } else {
            (None, None, model_xp_per_hour, "model".to_string())
        };

    let xp_next = xp_to_next_level(spec.level);
    let level_pace_xp_h = if pokemon_xp_per_hour > 0.0 {
        pokemon_xp_per_hour
    } else {
        effective_xp_per_hour
    };
    let time_next_secs = if level_pace_xp_h > 0.0 {
        (xp_next / level_pace_xp_h) * 3600.0
    } else {
        0.0
    };

    let (time_target_secs, time_target_label) = match spec.target_level {
        Some(target) if target > spec.level => {
            let xp_gap = xp_between_levels(spec.level, target);
            let secs = if level_pace_xp_h > 0.0 {
                (xp_gap / level_pace_xp_h) * 3600.0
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
        horde_size: max_pack_size,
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

/// Seleciona o melhor moveset "coringa" (até 4 golpes reais aprendidos até `level`) priorizando
/// STAB, alinhamento físico/especial, AoE real em bandos (`cone`/`circle`/`area`/`beam`),
/// precisão, crítico e cobertura de tipos.
pub fn best_moveset_for_species(species: &SpeciesDef, level: u16) -> Vec<MoveSpec> {
    let pool = species.moves_at_level(level);
    if pool.len() <= 1 {
        return pool;
    }
    let nat = best_nature_for_species(species);
    let stats = compute_stats(species, level.max(1), IvSet::uniform(25), Some(nat));
    let gcd = calc_pokeafk_gcd_secs(level.max(1), stats.spe);

    let mut scored: Vec<(f64, MoveSpec)> = pool
        .into_iter()
        .filter(|mv| mv.power > 1)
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
                // Em bandos (até 4.25 alvos efetivos × 0.75 areaFactor ≈ 3.19×)
                3.19
            } else {
                1.0
            };
            let acc = move_effective_accuracy(&mv);
            let crit = 1.0 + move_crit_chance(&mv);
            let blows = f64::from(mv.multi_hit.max(1));
            // Penaliza golpes de auto-sacrifício / recarga extrema
            let name_low = mv.name.to_ascii_lowercase();
            let drawback_mult = if name_low.contains("explosion")
                || name_low.contains("self-destruct")
                || name_low.contains("selfdestruct")
            {
                0.15
            } else if name_low == "hyper beam"
                || name_low == "giga impact"
                || name_low == "frenzy plant"
                || name_low == "blast burn"
                || name_low == "hydro cannon"
            {
                0.35
            } else {
                1.0
            };
            let se_count = all_types()
                .iter()
                .filter(|&&def| dual_type_effectiveness(mv.move_type, def, None) > 1.5)
                .count();
            let coverage_bonus = 1.0 + (se_count as f64) * 0.05;
            let avg_type_eff = all_types()
                .iter()
                .map(|&def| dual_type_effectiveness(mv.move_type, def, None))
                .sum::<f64>()
                / all_types().len() as f64;
            let score = (f64::from(mv.power)
                * off_stat
                * stab
                * aoe_bonus
                * acc
                * crit
                * blows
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
        best_moveset_for_species(species, request.pokemon.level)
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
        let mut spec = PokemonSimSpec::from_snapshot(snap, trainer.vip_active);
        spec.trainer_level = trainer.trainer_level.map(|v| v.min(2000) as u16);
        let sim = simulate_hunts(
            &HuntSimRequest {
                pokemon: spec.clone(),
                filters: effective_filters.clone(),
            },
            measured,
        );
        // Prioriza o melhor spot SEGURO (≤ 25% risco), depois Perigo (≤ 50%),
        // e só por último cai para menor risco disponível — nunca recomenda spot suicida!
        let best = sim
            .results
            .iter()
            .filter(|r| r.risk_level == RiskLevel::Safe && r.kills_per_hour > 0.0)
            .max_by(|a, b| {
                a.effective_xp_per_hour
                    .total_cmp(&b.effective_xp_per_hour)
                    .then_with(|| a.kills_per_hour.total_cmp(&b.kills_per_hour))
            })
            .or_else(|| {
                sim.results
                    .iter()
                    .filter(|r| r.risk_level == RiskLevel::Danger && r.kills_per_hour > 0.0)
                    .max_by(|a, b| {
                        a.effective_xp_per_hour
                            .total_cmp(&b.effective_xp_per_hour)
                            .then_with(|| a.kills_per_hour.total_cmp(&b.kills_per_hour))
                    })
            })
            .or_else(|| {
                sim.results.iter().min_by(|a, b| {
                    a.risk_pct
                        .total_cmp(&b.risk_pct)
                        .then_with(|| b.model_xp_per_hour.total_cmp(&a.model_xp_per_hour))
                })
            });
        if let Some(best) = best {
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

    // Pré-filtra hunts do preset uma única vez para performance máxima (com nível escalado de Hoenn)
    let active_hunts = active_real_hunts();
    let preset_hunts: Vec<&RealHuntDef> = active_hunts
        .iter()
        .filter(|h| {
            let s_min = scale_region_level(&h.region_id, h.min_lv);
            let s_max = scale_region_level(&h.region_id, h.max_lv);
            let avg_lv = ((u32::from(s_min) + u32::from(s_max)) / 2) as u16;
            avg_lv <= max_viable_hunt_lv && hunt_passes_filter(h, &filters)
        })
        .collect();

    let ref_def_stat = (((2.0 * 90.0 + 15.0) * f64::from(level)) / 100.0).floor() + 5.0;

    for base_sp in filtered_species {
        let live_sp = live_species_override(base_sp.dex_id);
        let sp = live_sp.as_ref().unwrap_or(base_sp);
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
            trainer_level: None,
            exp_share_active: false,
            exp_share_party_count: 1,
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
        let best_hunt_region = best
            .map(|b| b.region.clone())
            .unwrap_or_else(|| "—".to_string());
        let risk_label = best
            .map(|b| b.risk_label.clone())
            .unwrap_or_else(|| "—".to_string());

        let score = match req.mode {
            TierListMode::FarmXp => {
                if ranked_pool.is_empty() {
                    0.0
                } else {
                    // Nota de Farm baseada diretamente no melhor spot seguro (75%) +
                    // consistência nos 3 melhores spots (25%), com penalidade clara para Perigo.
                    let take = ranked_pool.len().min(3);
                    let row_val = |r: &HuntSimRow| -> f64 {
                        let safe_mult = if r.risk_level == RiskLevel::Safe {
                            1.0
                        } else {
                            0.78
                        };
                        r.effective_xp_per_hour * safe_mult
                    };
                    let top1 = row_val(ranked_pool[0]);
                    let avg_top3: f64 =
                        ranked_pool[..take].iter().map(|r| row_val(r)).sum::<f64>() / take as f64;
                    (0.75 * top1 + 0.25 * avg_top3) / 1000.0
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
                best_hunt_region,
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

/// Auto-verificação de referência do motor `pNt` do cliente `pokeafk.io`:
/// executa de fato a simulação local de `Blastoise` Nv. 133 em `Magcargo · Burned Tower`
/// (com `floorPackS = 2.6s`, `setupS = 1.4s`, `perTtk = 1.2`) = `1.384,6 ≈ 1.385 abates/h` (±5%).
pub fn verify_reference_case(reported_kills_per_hour: Option<f64>) -> ReferenceCheckResult {
    let local_kph = (|| -> Option<f64> {
        let base_sp = find_species(REFERENCE_SPECIES)?;
        let live_sp = live_species_override(base_sp.dex_id);
        let sp = live_sp.as_ref().unwrap_or(base_sp);
        let p_stats = compute_stats(sp, REFERENCE_LEVEL, IvSet::uniform(15), Some("Hardy"));
        let ref_moves: Vec<MoveSpec> = ["Surf", "Hydro Pump", "Ice Beam", "Bite"]
            .iter()
            .filter_map(|name| super::species_catalog::lookup_move_spec(name))
            .collect();
        let moves = if ref_moves.is_empty() {
            best_moveset_for_species(sp, REFERENCE_LEVEL)
        } else {
            ref_moves
        };
        let mag_sp = find_species_by_dex(219)?;
        let e_stats = compute_enemy_stats(
            mag_sp.dex_id,
            mag_sp.hp,
            mag_sp.atk,
            mag_sp.def,
            mag_sp.spa,
            mag_sp.spd,
            mag_sp.spe,
            105,
            0.72,
            false,
        );
        let n = hunt_pack_quota(105);
        let c = 1.0 + 0.65 * (f64::from(n.min(6)) - 1.0);
        let single_dps = calc_rotation_dps(
            REFERENCE_LEVEL,
            sp.primary,
            sp.secondary,
            &p_stats,
            mag_sp.dex_id,
            mag_sp.primary,
            mag_sp.secondary,
            &e_stats,
            &moves,
            false,
            1.0,
            1.0,
            true,
            false,
        )
        .dps;
        let aoe_dps = calc_rotation_dps(
            REFERENCE_LEVEL,
            sp.primary,
            sp.secondary,
            &p_stats,
            mag_sp.dex_id,
            mag_sp.primary,
            mag_sp.secondary,
            &e_stats,
            &moves,
            true,
            1.0,
            1.0,
            true,
            false,
        )
        .dps * c;
        let best_dps = single_dps.max(aoe_dps);
        if best_dps <= 0.0 {
            return None;
        }
        let ttk = f64::from(e_stats.hp.max(1)) / best_dps;
        let floor_s = if n >= live_combat_constants().pack_spawn_from {
            PNT_FLOOR_PACK_SECS
        } else {
            PNT_FLOOR_SECS
        };
        let cycle = (PNT_SETUP_SECS + PNT_PER_TTK * ttk).max(floor_s);
        Some(((3600.0 / cycle) * 10.0).round() / 10.0)
    })()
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

// ---------------------------------------------------------------------------
// Simulador de Rota específica (`Simular uma rota` — SkyAFK 2.6.4) +
// Rankings PvP / Farm / Coringa da Calculadora 2.6.4

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BetterRouteHint {
    pub hunt_id: String,
    pub hunt_name: String,
    pub region: String,
    pub trainer_xp_per_hour: f64,
    pub gain_pct: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OwnedOnRouteRow {
    pub species: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nickname: Option<String>,
    pub level: u16,
    pub is_shiny: bool,
    pub storage: String,
    pub risk_level: RiskLevel,
    pub risk_label: String,
    pub risk_pct: f64,
    pub kills_per_hour: f64,
    pub trainer_xp_per_hour: f64,
    pub pokemon_xp_per_hour: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RouteSimResponse {
    pub found: bool,
    pub species: String,
    pub level: u16,
    pub moves: Vec<MoveSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<HuntSimRow>,
    pub verdict_badge: String,
    pub verdict_title: String,
    pub verdict_detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub better_route: Option<BetterRouteHint>,
    pub owned_on_route: Vec<OwnedOnRouteRow>,
}

pub fn simulate_route_comparison(
    hunt_id_or_name: &str,
    primary_spec: &PokemonSimSpec,
    owned: &[(&PokemonSnapshot, bool)],
    filters: &HuntFilters,
    measured: &HashMap<String, MeasuredHuntStats>,
) -> RouteSimResponse {
    let active_hunts = active_real_hunts();
    let Some(hunt) = resolve_hunt(hunt_id_or_name, &active_hunts) else {
        return RouteSimResponse {
            found: false,
            species: primary_spec.species.clone(),
            level: primary_spec.level,
            moves: primary_spec.moves.clone(),
            route: None,
            verdict_badge: "—".to_string(),
            verdict_title: "Rota não encontrada".to_string(),
            verdict_detail: "Escolha uma rota da lista à esquerda para simular.".to_string(),
            better_route: None,
            owned_on_route: Vec::new(),
        };
    };

    let measured_by_id = index_measured_by_hunt(measured, &active_hunts);
    let m_entry = measured_by_id.get(hunt.id.as_str()).copied();

    let base_sp = find_species(&primary_spec.species)
        .or_else(|| find_species_any(&primary_spec.species))
        .or_else(|| find_species(REFERENCE_SPECIES))
        .expect("catálogo não vazio");
    let live_sp = live_species_override(base_sp.dex_id);
    let sp = live_sp.as_ref().unwrap_or(base_sp);
    let stats = compute_stats_with_shiny(
        sp,
        primary_spec.level,
        primary_spec.effective_ivs(),
        primary_spec.nature.as_deref(),
        primary_spec.is_shiny,
    );
    let moves = if primary_spec.moves.is_empty() {
        best_moveset_for_species(sp, primary_spec.level)
    } else {
        primary_spec.moves.clone()
    };

    let row = simulate_single_hunt(primary_spec, sp, &stats, &moves, hunt, m_entry);

    // Procura uma rota melhor segura/viável nos filtros atuais
    let full_sim = simulate_hunts(
        &HuntSimRequest {
            pokemon: primary_spec.clone(),
            filters: HuntFilters {
                search: None,
                max_risk: Some(RiskLevel::Safe),
                ..filters.clone()
            },
        },
        measured,
    );
    let better_route = full_sim
        .results
        .iter()
        .find(|r| r.hunt_id != hunt.id && r.model_xp_per_hour > row.model_xp_per_hour * 1.01)
        .map(|best| {
            let gain = if row.model_xp_per_hour > 0.0 {
                ((best.model_xp_per_hour - row.model_xp_per_hour) / row.model_xp_per_hour) * 100.0
            } else {
                0.0
            };
            BetterRouteHint {
                hunt_id: best.hunt_id.clone(),
                hunt_name: best.hunt_name.clone(),
                region: best.region.clone(),
                trainer_xp_per_hour: best.model_xp_per_hour,
                gain_pct: (gain * 10.0).round() / 10.0,
            }
        });

    let (verdict_badge, verdict_title, verdict_detail) = match row.risk_level {
        RiskLevel::Safe => (
            "SEGURA".to_string(),
            "Pode deixar farmando.".to_string(),
            format!(
                "Perde cerca de {:.0}% da vida por abate ({} abates/h · {}).",
                row.risk_pct,
                row.kills_per_hour.round() as u64,
                if row.move_is_aoe {
                    format!("golpe em área em até {} de uma vez", row.horde_size)
                } else {
                    "alvo único".to_string()
                }
            ),
        ),
        RiskLevel::Danger => (
            "CUIDADO".to_string(),
            "Viável com cura automática ativa.".to_string(),
            format!(
                "Leva {:.0}% do HP por abate — confira o estoque de poções na Bolsa.",
                row.risk_pct
            ),
        ),
        RiskLevel::HighRisk => (
            "ALTO RISCO".to_string(),
            "Não recomendada para farm AFK.".to_string(),
            format!(
                "Leva {:.0}% do HP por abate — desmaios frequentes reduzem muito o XP/h real.",
                row.risk_pct
            ),
        ),
    };

    // Avalia todos os Pokémon do usuário nesta mesma rota
    let mut owned_on_route: Vec<OwnedOnRouteRow> = Vec::with_capacity(owned.len());
    for (snap, vip) in owned {
        let Some(o_base) = find_species(&snap.species).or_else(|| find_species_any(&snap.species))
        else {
            continue;
        };
        let o_live = live_species_override(o_base.dex_id);
        let o_sp = o_live.as_ref().unwrap_or(o_base);
        let mut o_spec = PokemonSimSpec::from_snapshot(snap, *vip);
        o_spec.xp_bonus_mult = primary_spec.xp_bonus_mult;
        o_spec.trainer_level = primary_spec.trainer_level;
        o_spec.exp_share_active = primary_spec.exp_share_active;
        o_spec.exp_share_party_count = primary_spec.exp_share_party_count;
        let o_stats = compute_stats_with_shiny(
            o_sp,
            o_spec.level,
            o_spec.effective_ivs(),
            o_spec.nature.as_deref(),
            o_spec.is_shiny,
        );
        let o_moves = if o_spec.moves.is_empty() {
            best_moveset_for_species(o_sp, o_spec.level)
        } else {
            o_spec.moves.clone()
        };
        let r = simulate_single_hunt(&o_spec, o_sp, &o_stats, &o_moves, hunt, None);
        owned_on_route.push(OwnedOnRouteRow {
            species: o_sp.name.clone(),
            nickname: snap.nickname.clone(),
            level: o_spec.level,
            is_shiny: o_spec.is_shiny,
            storage: snap.storage.clone(),
            risk_level: r.risk_level,
            risk_label: match r.risk_level {
                RiskLevel::Safe => "SEGURA".to_string(),
                RiskLevel::Danger => "CUIDADO".to_string(),
                RiskLevel::HighRisk => "RISCO".to_string(),
            },
            risk_pct: r.risk_pct,
            kills_per_hour: r.kills_per_hour,
            trainer_xp_per_hour: r.model_xp_per_hour,
            pokemon_xp_per_hour: r.pokemon_xp_per_hour,
        });
    }
    owned_on_route.sort_by(|a, b| {
        b.trainer_xp_per_hour
            .total_cmp(&a.trainer_xp_per_hour)
            .then_with(|| a.risk_pct.total_cmp(&b.risk_pct))
    });

    RouteSimResponse {
        found: true,
        species: sp.name.clone(),
        level: primary_spec.level,
        moves,
        route: Some(row),
        verdict_badge,
        verdict_title,
        verdict_detail,
        better_route,
        owned_on_route,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalcLeaderboardRow {
    pub rank: usize,
    pub dex_id: u16,
    pub species: String,
    pub types: Vec<String>,
    pub value_label: String,
    pub score: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalcRankingsResponse {
    pub dex_id: u16,
    pub species: String,
    pub types: Vec<String>,
    pub level: u16,
    pub preset_label: String,
    pub stats: ComputedStats,
    pub recommended_nature: String,
    pub farm_moves: Vec<MoveSpec>,
    pub coringa_moves: Vec<MoveSpec>,
    pub pvp_moves: Vec<MoveSpec>,
    pub farm_rank: usize,
    pub coringa_rank: usize,
    pub total_ranked: usize,
    pub pvp_win_rate_pct: f64,
    pub best_hunt_name: String,
    pub best_hunt_region: String,
    pub base_xp_per_hour: f64,
    pub bonus_xp_per_hour: f64,
    pub xp_bonus_mult: f64,
    pub top_pvp: Vec<CalcLeaderboardRow>,
    pub top_farm: Vec<CalcLeaderboardRow>,
    pub top_coringa: Vec<CalcLeaderboardRow>,
}

fn best_pvp_moveset_for_species(species: &SpeciesDef, level: u16) -> Vec<MoveSpec> {
    let pool = species.moves_at_level(level);
    if pool.len() <= 1 {
        return pool;
    }
    let nat = best_nature_for_species(species);
    let stats = compute_stats(species, level.max(1), IvSet::uniform(31), Some(nat));
    let gcd = calc_pokeafk_gcd_secs(level.max(1), stats.spe);
    let mut scored: Vec<(f64, MoveSpec)> = pool
        .into_iter()
        .filter(|m| m.power > 1)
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
            let acc = move_effective_accuracy(&mv);
            let crit = 1.0 + move_crit_chance(&mv);
            let blows = f64::from(mv.multi_hit.max(1));
            let burst_dps =
                (f64::from(mv.power) * off_stat * stab * acc * crit * blows) / eff_cd.powf(0.75);
            (burst_dps, mv)
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut selected = Vec::with_capacity(4);
    for (_, mv) in scored {
        if selected.len() >= 4 {
            break;
        }
        if !selected.iter().any(|s: &MoveSpec| s.name == mv.name) {
            selected.push(mv);
        }
    }
    selected
}

fn simulate_pvp_win_rate(
    sp: &SpeciesDef,
    stats: &ComputedStats,
    moves: &[MoveSpec],
    level: u16,
    opponents: &[(&SpeciesDef, ComputedStats, Vec<MoveSpec>)],
) -> f64 {
    if opponents.is_empty() || moves.is_empty() {
        return 50.0;
    }
    let my_gcd = calc_pokeafk_gcd_secs(level, stats.spe);
    let mut wins = 0.0f64;
    let mut total = 0.0f64;
    for (opp_sp, opp_stats, opp_moves) in opponents {
        if opp_sp.dex_id == sp.dex_id {
            continue;
        }
        total += 1.0;
        let opp_gcd = calc_pokeafk_gcd_secs(level, opp_stats.spe);
        let my_dps = moves
            .iter()
            .filter(|m| m.power > 0)
            .map(|m| {
                let eff = dual_type_effectiveness(m.move_type, opp_sp.primary, opp_sp.secondary);
                if eff <= 0.0 {
                    return 0.0;
                }
                let stab = m.move_type == sp.primary || Some(m.move_type) == sp.secondary;
                let (off, def) = match m.category {
                    MoveCategory::Physical => (stats.atk, opp_stats.def),
                    MoveCategory::Special => (stats.spa, opp_stats.spd),
                };
                calc_pokeafk_damage(level, m.power, off, def, stab, eff, false, opp_sp.dex_id)
                    / m.cooldown_secs.max(my_gcd)
            })
            .fold(0.0f64, f64::max);
        let opp_dps = opp_moves
            .iter()
            .filter(|m| m.power > 0)
            .map(|m| {
                let eff = dual_type_effectiveness(m.move_type, sp.primary, sp.secondary);
                if eff <= 0.0 {
                    return 0.0;
                }
                let stab = m.move_type == opp_sp.primary || Some(m.move_type) == opp_sp.secondary;
                let (off, def) = match m.category {
                    MoveCategory::Physical => (opp_stats.atk, stats.def),
                    MoveCategory::Special => (opp_stats.spa, stats.spd),
                };
                calc_pokeafk_damage(level, m.power, off, def, stab, eff, false, sp.dex_id)
                    / m.cooldown_secs.max(opp_gcd)
            })
            .fold(0.0f64, f64::max);
        let my_ttk = if my_dps > 0.0 {
            f64::from(opp_stats.hp) / my_dps
        } else {
            9999.0
        };
        let opp_ttk = if opp_dps > 0.0 {
            f64::from(stats.hp) / opp_dps
        } else {
            9999.0
        };
        if my_ttk < opp_ttk {
            wins += 1.0;
        } else if (my_ttk - opp_ttk).abs() < 0.05 && stats.spe >= opp_stats.spe {
            wins += 0.5;
        }
    }
    if total <= 0.0 {
        50.0
    } else {
        ((wins / total) * 100.0).round()
    }
}

/// Calcula a ficha completa da Calculadora 2.6.4: 3 builds (`Farm`, `Coringa`, `PvP`),
/// posição no ranking entre as formas finais e os 3 rankings Top 5 (`PvP`, `Farm`, `Coringas`).
pub fn compute_calc_rankings(
    species_name: &str,
    preset: TierListPreset,
    xp_bonus_mult: f64,
) -> CalcRankingsResponse {
    let farm_list = generate_tier_list_v2(&TierListRequest {
        mode: TierListMode::FarmXp,
        preset,
        final_forms_only: true,
        show_legendaries: false,
    });
    let coringa_list = generate_tier_list_v2(&TierListRequest {
        mode: TierListMode::GeneralStrength,
        preset,
        final_forms_only: true,
        show_legendaries: false,
    });
    let level = preset.level();
    let total_ranked = farm_list.len().max(1);

    // Top 36 formas finais por BST/força para simular duelos PvP 1v1 rápidos e estáveis
    let mut meta_pool: Vec<&SpeciesDef> = all_species()
        .iter()
        .filter(|s| s.is_fully_evolved && !s.is_legendary)
        .collect();
    meta_pool.sort_by(|a, b| b.bst().cmp(&a.bst()).then_with(|| a.dex_id.cmp(&b.dex_id)));
    let meta_opponents: Vec<(&SpeciesDef, ComputedStats, Vec<MoveSpec>)> = meta_pool
        .iter()
        .take(36)
        .map(|&s| {
            let nat = best_nature_for_species(s);
            let st = compute_stats(s, 100, IvSet::uniform(31), Some(nat));
            let mvs = best_pvp_moveset_for_species(s, 100);
            (s, st, mvs)
        })
        .collect();

    let mut pvp_scores: Vec<(f64, &SpeciesDef)> = meta_opponents
        .iter()
        .map(|(s, st, mvs)| {
            let wr = simulate_pvp_win_rate(s, st, mvs, 100, &meta_opponents);
            (wr, *s)
        })
        .collect();
    pvp_scores.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then_with(|| b.1.bst().cmp(&a.1.bst()))
            .then_with(|| a.1.dex_id.cmp(&b.1.dex_id))
    });

    let top_pvp: Vec<CalcLeaderboardRow> = pvp_scores
        .iter()
        .take(5)
        .enumerate()
        .map(|(idx, (wr, s))| {
            let mut types = vec![s.primary.pt_name().to_string()];
            if let Some(sec) = s.secondary {
                types.push(sec.pt_name().to_string());
            }
            CalcLeaderboardRow {
                rank: idx + 1,
                dex_id: s.dex_id,
                species: s.name.clone(),
                types,
                value_label: format!("{wr:.0}%"),
                score: *wr,
            }
        })
        .collect();

    let farm_max = farm_list.first().map(|e| e.score).unwrap_or(1.0).max(1.0);
    let top_farm: Vec<CalcLeaderboardRow> = farm_list
        .iter()
        .take(5)
        .enumerate()
        .map(|(idx, e)| {
            let norm = ((e.score / farm_max) * 1000.0).round() / 10.0;
            CalcLeaderboardRow {
                rank: idx + 1,
                dex_id: e.dex_id,
                species: e.species.clone(),
                types: e.types.clone(),
                value_label: format!("{norm:.1}").replace('.', ","),
                score: norm,
            }
        })
        .collect();

    let coringa_max = coringa_list
        .first()
        .map(|e| e.score)
        .unwrap_or(1.0)
        .max(1.0);
    let top_coringa: Vec<CalcLeaderboardRow> = coringa_list
        .iter()
        .take(5)
        .enumerate()
        .map(|(idx, e)| {
            let norm = ((e.score / coringa_max) * 100.0).round();
            CalcLeaderboardRow {
                rank: idx + 1,
                dex_id: e.dex_id,
                species: e.species.clone(),
                types: e.types.clone(),
                value_label: format!("{norm:.0}"),
                score: norm,
            }
        })
        .collect();

    let base_sp = find_species(species_name)
        .or_else(|| find_species_any(species_name))
        .or_else(|| find_species("Tyranitar"))
        .expect("catálogo não vazio");
    let live_sp = live_species_override(base_sp.dex_id);
    let sp = live_sp.as_ref().unwrap_or(base_sp);
    let nat = best_nature_for_species(sp);
    let stats = compute_stats(sp, level, IvSet::uniform(25), Some(nat));
    let farm_moves = best_moveset_for_species(sp, level);
    let pvp_moves = best_pvp_moveset_for_species(sp, 100);
    // Coringa: prioriza cobertura diversa de tipos distintos (4 tipos se disponível)
    let mut coringa_moves: Vec<MoveSpec> = Vec::with_capacity(4);
    for mv in sp.default_moves() {
        if coringa_moves.len() >= 4 {
            break;
        }
        if mv.power > 0 && !coringa_moves.iter().any(|m| m.move_type == mv.move_type) {
            coringa_moves.push(mv);
        }
    }
    if coringa_moves.len() < 4 {
        for mv in &farm_moves {
            if coringa_moves.len() >= 4 {
                break;
            }
            if !coringa_moves.iter().any(|m| m.name == mv.name) {
                coringa_moves.push(mv.clone());
            }
        }
    }

    let farm_entry = farm_list.iter().find(|e| e.dex_id == sp.dex_id);
    let farm_rank = farm_entry.map(|e| e.rank).unwrap_or(total_ranked);
    let coringa_rank = coringa_list
        .iter()
        .find(|e| e.dex_id == sp.dex_id)
        .map(|e| e.rank)
        .unwrap_or(total_ranked);
    let pvp_stats_100 = compute_stats(sp, 100, IvSet::uniform(31), Some(nat));
    let pvp_win_rate_pct =
        simulate_pvp_win_rate(sp, &pvp_stats_100, &pvp_moves, 100, &meta_opponents);

    let (best_hunt_name, best_hunt_region, base_xp_per_hour) = if let Some(fe) = farm_entry {
        (
            fe.best_hunt_name.clone(),
            fe.best_hunt_region.clone(),
            fe.best_xp_per_hour,
        )
    } else {
        let sim = simulate_hunts(
            &HuntSimRequest {
                pokemon: PokemonSimSpec {
                    species: sp.name.clone(),
                    level,
                    ivs: IvSet::uniform(25),
                    iv_pct: None,
                    nature: Some(nat.to_string()),
                    moves: farm_moves.clone(),
                    vip_active: false,
                    xp_bonus_mult: 1.0,
                    target_level: None,
                    is_shiny: false,
                    label: None,
                    trainer_level: None,
                    exp_share_active: false,
                    exp_share_party_count: 1,
                },
                filters: HuntFilters {
                    regions: preset.regions(),
                    max_risk: Some(RiskLevel::Safe),
                    ..HuntFilters::default()
                },
            },
            &HashMap::new(),
        );
        sim.results
            .first()
            .map(|r| (r.hunt_name.clone(), r.region.clone(), r.model_xp_per_hour))
            .unwrap_or_else(|| ("—".to_string(), "—".to_string(), 0.0))
    };

    let bonus = if xp_bonus_mult.is_finite() && xp_bonus_mult > 0.1 {
        xp_bonus_mult.clamp(0.1, 100.0)
    } else {
        1.0
    };
    let mut types = vec![sp.primary.pt_name().to_string()];
    if let Some(sec) = sp.secondary {
        types.push(sec.pt_name().to_string());
    }
    let preset_label = match preset {
        TierListPreset::Lv100KantoJohto => "Nv. 100 · Kanto e Johto",
        TierListPreset::Lv150Hoenn => "Nv. 150 · até Hoenn",
        TierListPreset::Lv350Outland => "Nv. 350 · até Outland",
        TierListPreset::Lv450Sinnoh => "Nv. 450 · Sinnoh",
    }
    .to_string();

    CalcRankingsResponse {
        dex_id: sp.dex_id,
        species: sp.name.clone(),
        types,
        level,
        preset_label,
        stats,
        recommended_nature: nat.to_string(),
        farm_moves,
        coringa_moves,
        pvp_moves,
        farm_rank,
        coringa_rank,
        total_ranked,
        pvp_win_rate_pct,
        best_hunt_name,
        best_hunt_region,
        base_xp_per_hour,
        bonus_xp_per_hour: (base_xp_per_hour * bonus).round(),
        xp_bonus_mult: bonus,
        top_pvp,
        top_farm,
        top_coringa,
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
        trainer_level: None,
        exp_share_active: false,
        exp_share_party_count: 1,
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
        best_moveset_for_species(sp, spec.level)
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
            trainer_level: None,
            exp_share_active: false,
            exp_share_party_count: 1,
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
                by_build: Vec::new(),
                unattributed_sessions: 3,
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
            trainer_level: None,
            exp_share_active: false,
            exp_share_party_count: 1,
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
            trainer_level: None,
            exp_share_active: false,
            exp_share_party_count: 1,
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
            trainer_level: None,
            exp_share_active: false,
            exp_share_party_count: 1,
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
                    trainer_level: None,
                    exp_share_active: false,
                    exp_share_party_count: 1,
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
                growth_rate: "medium_slow".to_string(),
                is_fully_evolved: true,
                moves: vec![LiveMovePatch {
                    name: "Psychic".to_string(),
                    move_type: "psychic".to_string(),
                    power: 90,
                    category: MoveCategory::Special,
                    cooldown_secs: 3.0,
                    is_aoe: true,
                    accuracy: 100,
                    dodge: true,
                    high_crit: false,
                    multi_hit: 1,
                    learn_level: 36,
                }],
            }],
            moves: vec![LiveMovePatch {
                name: "Hydro Pump".to_string(),
                move_type: "water".to_string(),
                power: 110,
                category: MoveCategory::Special,
                cooldown_secs: 5.5,
                is_aoe: true,
                accuracy: 80,
                dodge: true,
                high_crit: false,
                multi_hit: 1,
                learn_level: 1,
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
                trainer_level: None,
                exp_share_active: false,
                exp_share_party_count: 1,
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

    #[test]
    fn real_pack_rate_hoenn_remap_veteran_xp_route_sim_and_calc_rankings() {
        // 1. Hoenn level remap (vp): Ralts 179 -> 204, Tropius 229 -> 254
        assert_eq!(scale_region_level("hoenn", 179), 204);
        assert_eq!(scale_region_level("hoenn", 229), 254);
        assert_eq!(scale_region_level("johto", 160), 160);
        assert_eq!(hunt_max_pack_size(160), 9);

        // 2. Caso real do usuário: Tyranitar Shiny Nv. 138 em Magcargo · Burned Tower
        //    com +37% de boosts (1.37x) e treinador Nv. 175 (+30% bônus Veterano)
        let tyr_spec = PokemonSimSpec {
            species: "Tyranitar".to_string(),
            level: 138,
            ivs: IvSet::uniform(26),
            iv_pct: None,
            nature: Some("Adamant".to_string()),
            moves: Vec::new(),
            vip_active: true,
            xp_bonus_mult: 1.37,
            target_level: Some(150),
            is_shiny: true,
            label: None,
            trainer_level: Some(175),
            exp_share_active: false,
            exp_share_party_count: 1,
        };
        let sim = simulate_hunts(
            &HuntSimRequest {
                pokemon: tyr_spec.clone(),
                filters: HuntFilters {
                    search: Some("johto-magcargo".to_string()),
                    include_locked_passes: true,
                    ..HuntFilters::default()
                },
            },
            &HashMap::new(),
        );
        let mag = &sim.results[0];
        assert_eq!(mag.horde_size, 9);
        assert!(
            mag.kills_per_hour >= 2600.0 && mag.kills_per_hour <= 2950.0,
            "Abates/h real esperado ~2.820–2.897, obtido {}",
            mag.kills_per_hour
        );
        assert!(
            mag.pokemon_xp_per_hour > mag.model_xp_per_hour * 1.15,
            "XP Pokémon com Veterano (+30%) deveria superar XP Treinador (1.1×): poké={} vs tr={}",
            mag.pokemon_xp_per_hour,
            mag.model_xp_per_hour
        );

        // 3. Simular uma rota + Calculadora 2.6.4 (PvP / Farm / Coringa)
        let route_sim = simulate_route_comparison(
            "johto-magcargo",
            &tyr_spec,
            &[],
            &HuntFilters::default(),
            &HashMap::new(),
        );
        assert!(route_sim.found);
        assert!(route_sim.route.is_some());

        let calc = compute_calc_rankings("Tyranitar", TierListPreset::Lv450Sinnoh, 1.95);
        assert_eq!(calc.species, "Tyranitar");
        assert_eq!(calc.top_pvp.len(), 5);
        assert_eq!(calc.top_farm.len(), 5);
        assert_eq!(calc.top_coringa.len(), 5);
        assert!(!calc.farm_moves.is_empty());
        assert!(!calc.coringa_moves.is_empty());
        assert!(!calc.pvp_moves.is_empty());
        assert!(calc.bonus_xp_per_hour >= calc.base_xp_per_hour);
        assert_ne!(calc.best_hunt_region, "—");
    }

    #[test]
    fn measured_xp_never_contaminates_low_level_or_suicidal_pokemon_in_compare_all() {
        use super::super::models::MeasuredBuildStats;

        let mut trainer = TrainerState::empty(Uuid::new_v4(), 1_700_000_000);
        trainer.trainer_level = Some(160);
        trainer.vip_active = true;
        trainer.party.push(PokemonSnapshot {
            uid: Some("kingdra-1".to_string()),
            species: "Kingdra".to_string(),
            nickname: None,
            level: 135,
            iv_pct: Some(75.0),
            ivs_json: None,
            nature: Some("Modest".to_string()),
            moves: Vec::new(),
            is_shiny: false,
            slot: Some(1),
            storage: "party".to_string(),
        });
        trainer.party.push(PokemonSnapshot {
            uid: Some("larvitar-1".to_string()),
            species: "Larvitar".to_string(),
            nickname: None,
            level: 15,
            iv_pct: Some(53.0),
            ivs_json: None,
            nature: Some("Hardy".to_string()),
            moves: Vec::new(),
            is_shiny: false,
            slot: Some(2),
            storage: "party".to_string(),
        });
        trainer.pc.push(PokemonSnapshot {
            uid: Some("larvitar-shiny".to_string()),
            species: "Larvitar".to_string(),
            nickname: None,
            level: 15,
            iv_pct: Some(73.0),
            ivs_json: None,
            nature: Some("Adamant".to_string()),
            moves: Vec::new(),
            is_shiny: true,
            slot: Some(1),
            storage: "pc".to_string(),
        });

        // Sessão legada (sem pokemon_build) + sessão com build de outro Pokémon em Quilava · Burned Tower
        let mut measured = HashMap::new();
        measured.insert(
            "Quilava · Burned Tower".to_string(),
            MeasuredHuntStats {
                hunt_name: "Quilava · Burned Tower".to_string(),
                session_count: 2,
                total_active_minutes: 60.0,
                total_kills: 2400,
                total_faints: 0,
                avg_xp_per_hour_real: 2_600_000.0,
                avg_xp_per_hour_active: 2_600_000.0,
                avg_kills_per_hour: 2400.0,
                faint_rate_per_hour: 0.0,
                last_recorded_at: 1_700_000_000,
                by_build: Vec::new(),
                unattributed_sessions: 2,
            },
        );
        measured.insert(
            "Magcargo · Burned Tower".to_string(),
            MeasuredHuntStats {
                hunt_name: "Magcargo · Burned Tower".to_string(),
                session_count: 1,
                total_active_minutes: 30.0,
                total_kills: 1200,
                total_faints: 0,
                avg_xp_per_hour_real: 3_900_000.0,
                avg_xp_per_hour_active: 3_900_000.0,
                avg_kills_per_hour: 2400.0,
                faint_rate_per_hour: 0.0,
                last_recorded_at: 1_700_000_000,
                by_build: vec![MeasuredBuildStats {
                    pokemon_build: "Kingdra · Lv135".to_string(),
                    session_count: 1,
                    avg_xp_per_hour_real: 3_900_000.0,
                    avg_kills_per_hour: 2400.0,
                    last_recorded_at: 1_700_000_000,
                }],
                unattributed_sessions: 0,
            },
        );

        let rows = compare_all_trainer_pokemon(&trainer, &HuntFilters::default(), &measured);
        assert_eq!(rows.len(), 3);
        let larvitar = rows
            .iter()
            .find(|r| r.species == "Larvitar" && !r.is_shiny)
            .expect("Larvitar");
        assert_eq!(
            larvitar.risk_level,
            RiskLevel::Safe,
            "Larvitar Nv. 15 deve receber um spot SEGURO, não suicida: {} ({:?}, {}%)",
            larvitar.best_hunt_name,
            larvitar.risk_level,
            larvitar.risk_pct
        );
        assert_ne!(larvitar.best_hunt_name, "Quilava · Burned Tower");
        assert!(
            larvitar.measured_xp_per_hour.is_none(),
            "Sessão de 2,6 mi/h em Quilava não pode contaminar Larvitar Nv. 15"
        );
        assert!(
            larvitar.effective_xp_per_hour < 500_000.0,
            "Larvitar Nv. 15 não pode ter XP/h inflado: {}",
            larvitar.effective_xp_per_hour
        );
    }

    #[test]
    fn real_move_shapes_and_tier_list_lv100_are_accurate() {
        // Golpes dash/leap/rampage NÃO são AoE no pokeafk.io!
        for non_aoe in [
            "Petal Dance",
            "Take Down",
            "Thrash",
            "Skull Bash",
            "Quick Attack",
            "Close Combat",
        ] {
            let mv = super::super::species_catalog::lookup_move_spec(non_aoe)
                .unwrap_or_else(|| panic!("golpe ausente: {non_aoe}"));
            assert!(
                !mv.is_aoe,
                "{non_aoe} tem shape não-AoE no pokeafk.io mas estava is_aoe=true"
            );
        }
        // Golpes cone/circle/area/beam SÃO AoE no pokeafk.io!
        for aoe in [
            "Surf",
            "Earthquake",
            "Psychic",
            "Discharge",
            "Stone Edge",
            "BubbleBeam",
        ] {
            let mv = super::super::species_catalog::lookup_move_spec(aoe)
                .unwrap_or_else(|| panic!("golpe ausente: {aoe}"));
            assert!(mv.is_aoe, "{aoe} deveria ser is_aoe=true");
        }

        // Curva oficial de XP do pokeafk.io (Lv 150 -> 151 ≈ 10,15 mi XP)
        let xp_150 = xp_to_next_level(150);
        assert!(
            (9_500_000.0..=10_800_000.0).contains(&xp_150),
            "XP oficial Nv 150->151 esperado ~10.15M, obtido {xp_150}"
        );

        // Tier List Lv 100 Kanto/Johto: Cherrim e Bellossom NÃO podem estar no Tier S!
        let tier_100 = generate_tier_list_v2(&TierListRequest::default());
        let cherrim = tier_100
            .iter()
            .find(|e| e.species == "Cherrim")
            .expect("Cherrim");
        assert_ne!(
            cherrim.tier, "S",
            "Cherrim não deveria ser Tier S (rank={}, best={})",
            cherrim.rank, cherrim.best_hunt_name
        );
        let bellossom = tier_100
            .iter()
            .find(|e| e.species == "Bellossom")
            .expect("Bellossom");
        assert_ne!(
            bellossom.tier, "S",
            "Bellossom não deveria ser Tier S (rank={}, best={})",
            bellossom.rank, bellossom.best_hunt_name
        );
    }
}
