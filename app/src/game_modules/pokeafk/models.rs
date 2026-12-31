//! Modelos de domínio, serialização JSON/CSV e estruturas de persistência do módulo pokeAFK.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const POKEAFK_BACKUP_SCHEMA_VERSION: u32 = 3;
pub const MAX_DIAGNOSTIC_SAMPLES: i64 = 500;
pub const MIN_MEASURED_SESSION_MINUTES: f64 = 5.0;

/// Modo de encaixe da Central pokeAFK na janela principal.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PokeAfkDockMode {
    #[default]
    Main,
    Panel,
}

impl PokeAfkDockMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Panel => "panel",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "main" | "full" => Ok(Self::Main),
            "panel" | "side" => Ok(Self::Panel),
            other => Err(format!("modo de encaixe pokeAFK inválido: {other}")),
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Main => Self::Panel,
            Self::Panel => Self::Main,
        }
    }
}

/// Preferências de alertas inteligentes de sobrevivência e recursos (Bolsa/Farm/Boosts).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PokeAfkAlertPrefs {
    pub enabled: bool,
    pub min_potions: u64,
    pub min_pokeballs: u64,
    pub max_faint_streak: u32,
    pub boost_ending_mins: u32,
}

impl Default for PokeAfkAlertPrefs {
    fn default() -> Self {
        Self {
            enabled: true,
            min_potions: 50,
            min_pokeballs: 30,
            max_faint_streak: 3,
            boost_ending_mins: 15,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PokemonMove {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub move_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_secs: Option<f64>,
    #[serde(default)]
    pub is_aoe: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PokemonSnapshot {
    /// Identificador do Pokémon no jogo: estável entre reordenações, trocas de nível e evoluções.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    pub species: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nickname: Option<String>,
    pub level: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iv_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ivs_json: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nature: Option<String>,
    #[serde(default)]
    pub moves: Vec<PokemonMove>,
    #[serde(default)]
    pub is_shiny: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<u32>,
    /// `"party"` ou `"pc"`.
    #[serde(default = "default_party_storage")]
    pub storage: String,
}

fn default_party_storage() -> String {
    "party".to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CurrentHuntSnapshot {
    pub hunt_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xp_per_hour_real: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kills_per_hour: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<i64>,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrainerState {
    pub account_id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trainer_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trainer_level: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trainer_xp: Option<u64>,
    #[serde(default)]
    pub vip_active: bool,
    #[serde(default)]
    pub badges: Vec<String>,
    #[serde(default)]
    pub party: Vec<PokemonSnapshot>,
    #[serde(default)]
    pub pc: Vec<PokemonSnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_hunt: Option<CurrentHuntSnapshot>,
    pub updated_at: i64,
}

impl TrainerState {
    pub fn empty(account_id: Uuid, updated_at: i64) -> Self {
        Self {
            account_id,
            trainer_name: None,
            trainer_level: None,
            trainer_xp: None,
            vip_active: false,
            badges: Vec::new(),
            party: Vec::new(),
            pc: Vec::new(),
            current_hunt: None,
            updated_at,
        }
    }

    /// Todos os Pokémon lidos desta conta (Time + PC), pronto para o seletor de Hunts da Fase 4.
    pub fn all_pokemon(&self) -> Vec<&PokemonSnapshot> {
        self.party.iter().chain(self.pc.iter()).collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EncounterKind {
    Capture,
    Flee,
    Shiny,
}

impl EncounterKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Capture => "capture",
            Self::Flee => "flee",
            Self::Shiny => "shiny",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "capture" | "catch" | "caught" => Ok(Self::Capture),
            "flee" | "fled" | "escape" | "escaped" => Ok(Self::Flee),
            "shiny" => Ok(Self::Shiny),
            other => Err(format!("tipo de encontro desconhecido: {other}")),
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Self::Capture => "Captura",
            Self::Flee => "Fuga",
            Self::Shiny => "Shiny",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EncounterRecord {
    pub id: i64,
    pub account_id: Uuid,
    pub kind: EncounterKind,
    pub species: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iv_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nature: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ball: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(default)]
    pub is_shiny: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_meta_json: Option<String>,
    pub occurred_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewEncounterRecord {
    pub account_id: Uuid,
    pub kind: EncounterKind,
    pub species: String,
    pub level: Option<u32>,
    pub iv_pct: Option<f64>,
    pub nature: Option<String>,
    pub ball: Option<String>,
    pub location: Option<String>,
    pub is_shiny: bool,
    pub raw_meta_json: Option<String>,
    pub occurred_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncounterFilter {
    pub account_id: Option<Uuid>,
    pub kind: Option<EncounterKind>,
    pub shiny_only: bool,
    pub species_query: Option<String>,
    pub limit: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncounterSummary {
    pub total: usize,
    pub captures: usize,
    pub flees: usize,
    pub shinies: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct XpSnapshot {
    pub id: i64,
    pub account_id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trainer_level: Option<u32>,
    pub trainer_xp: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hunt_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured_xp_per_hour: Option<f64>,
    pub recorded_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewXpSnapshot {
    pub account_id: Uuid,
    pub trainer_level: Option<u32>,
    pub trainer_xp: u64,
    pub hunt_name: Option<String>,
    pub measured_xp_per_hour: Option<f64>,
    pub recorded_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RadarRule {
    pub id: Uuid,
    pub name: String,
    #[serde(default)]
    pub species_filter: String,
    #[serde(default)]
    pub shiny_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_price_pokedollars: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_price_gems: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_iv: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_level: Option<u32>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MarketListing {
    pub species: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iv_pct: Option<f64>,
    #[serde(default)]
    pub is_shiny: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_pokedollars: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_gems: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seller: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listing_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RadarHit {
    pub id: i64,
    pub rule_id: Uuid,
    pub account_id: Uuid,
    pub species: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iv_pct: Option<f64>,
    #[serde(default)]
    pub is_shiny: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_pokedollars: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_gems: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seller: Option<String>,
    pub listing_fingerprint: String,
    pub seen_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewRadarHit {
    pub rule_id: Uuid,
    pub account_id: Uuid,
    pub species: String,
    pub level: Option<u32>,
    pub iv_pct: Option<f64>,
    pub is_shiny: bool,
    pub price_pokedollars: Option<u64>,
    pub price_gems: Option<u64>,
    pub seller: Option<String>,
    pub listing_fingerprint: String,
    pub seen_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticSample {
    pub id: i64,
    pub account_id: Uuid,
    pub transport: String,
    pub event_name: String,
    pub sanitized_schema_json: String,
    pub captured_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewDiagnosticSample {
    pub account_id: Uuid,
    pub transport: String,
    pub event_name: String,
    pub sanitized_schema_json: String,
    pub captured_at: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FarmSessionSource {
    Auto,
    Analyzer,
    #[default]
    Manual,
}

impl FarmSessionSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Analyzer => "analyzer",
            Self::Manual => "manual",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" | "live" | "automatic" => Ok(Self::Auto),
            "analyzer" | "analisador" | "copy" => Ok(Self::Analyzer),
            "manual" => Ok(Self::Manual),
            other => Err(format!("origem de sessão de farm desconhecida: {other}")),
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Self::Auto => "Automático",
            Self::Analyzer => "Analisador",
            Self::Manual => "Manual",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BagItemEntry {
    pub item_id: String,
    pub name: String,
    pub category: String,
    pub quantity: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountBagState {
    pub account_id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub money_pokedollars: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gems: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diamonds: Option<u64>,
    #[serde(default)]
    pub items: Vec<BagItemEntry>,
    pub updated_at: i64,
}

impl AccountBagState {
    fn total(&self, keep: impl Fn(&BagItemEntry) -> bool) -> u64 {
        self.items
            .iter()
            .filter(|it| keep(it))
            .map(|it| it.quantity)
            .sum()
    }

    /// Itens de cura, sem contar os de reviver.
    pub fn potions(&self) -> u64 {
        self.total(|it| it.category == "healing" && !it.name.to_ascii_lowercase().contains("reviv"))
    }

    pub fn pokeballs(&self) -> u64 {
        self.total(|it| it.category == "pokeballs")
    }

    pub fn empty(account_id: Uuid, updated_at: i64) -> Self {
        Self {
            account_id,
            money_pokedollars: None,
            gems: None,
            diamonds: None,
            items: Vec::new(),
            updated_at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FarmSession {
    pub id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<Uuid>,
    pub hunt_name: String,
    pub source: FarmSessionSource,
    pub active_minutes: f64,
    pub idle_minutes: f64,
    pub kills: u64,
    pub faints: u64,
    pub total_xp: f64,
    pub xp_per_hour_active: f64,
    pub xp_per_hour_real: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_xp_per_hour: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pokemon_build: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pokemon_xp: Option<f64>,
    pub started_at: i64,
    pub ended_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeasuredBuildStats {
    pub pokemon_build: String,
    pub session_count: usize,
    pub avg_xp_per_hour_real: f64,
    pub avg_kills_per_hour: f64,
    pub last_recorded_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeasuredHuntStats {
    pub hunt_name: String,
    pub session_count: usize,
    pub total_active_minutes: f64,
    pub total_kills: u64,
    pub total_faints: u64,
    pub avg_xp_per_hour_real: f64,
    pub avg_xp_per_hour_active: f64,
    pub avg_kills_per_hour: f64,
    pub faint_rate_per_hour: f64,
    pub last_recorded_at: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub by_build: Vec<MeasuredBuildStats>,
    #[serde(default)]
    pub unattributed_sessions: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineCacheEntry {
    pub cache_key: String,
    pub payload_json: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_version: Option<String>,
    pub updated_at: i64,
}

/// Pacote completo de backup/restauração JSON da Central pokeAFK.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PokeAfkBackupBundle {
    #[serde(default = "default_backup_version")]
    pub schema_version: u32,
    pub exported_at: i64,
    #[serde(default)]
    pub trainer_states: Vec<TrainerState>,
    #[serde(default)]
    pub encounters: Vec<EncounterRecord>,
    #[serde(default)]
    pub xp_snapshots: Vec<XpSnapshot>,
    #[serde(default)]
    pub radar_rules: Vec<RadarRule>,
    #[serde(default)]
    pub radar_hits: Vec<RadarHit>,
    #[serde(default)]
    pub farm_sessions: Vec<FarmSession>,
    #[serde(default)]
    pub bag_states: Vec<AccountBagState>,
}

fn default_backup_version() -> u32 {
    POKEAFK_BACKUP_SCHEMA_VERSION
}

/// Resumo retornado após restaurar um backup JSON da Central pokeAFK.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PokeAfkBackupImportReport {
    pub trainer_states: usize,
    pub encounters: usize,
    pub xp_snapshots: usize,
    pub radar_rules: usize,
    pub radar_hits: usize,
    pub farm_sessions: usize,
    pub bag_states_imported: usize,
}

/// Escapa um campo conforme RFC 4180 para exportação CSV.
pub fn escape_csv_field(raw: &str) -> String {
    let needs_quotes = raw.contains(',')
        || raw.contains('"')
        || raw.contains('\n')
        || raw.contains('\r')
        || raw.starts_with(' ')
        || raw.ends_with(' ');
    if !needs_quotes {
        return raw.to_string();
    }
    let doubled = raw.replace('"', "\"\"");
    format!("\"{doubled}\"")
}

/// Exporta o histórico de encontros para CSV RFC 4180 com cabeçalhos em pt-BR.
pub fn export_encounters_csv(
    encounters: &[EncounterRecord],
    account_names: &HashMap<Uuid, String>,
) -> String {
    let mut out = String::from(
        "Data/Hora (UTC),Conta,Tipo,Espécie,Nível,IV %,Natureza,Pokébola,Local,Shiny\r\n",
    );
    for enc in encounters {
        let acc_name = account_names
            .get(&enc.account_id)
            .cloned()
            .unwrap_or_else(|| enc.account_id.to_string());
        let level = enc.level.map(|v| v.to_string()).unwrap_or_default();
        let iv = enc.iv_pct.map(|v| format!("{v:.1}")).unwrap_or_default();
        let nature = enc.nature.as_deref().unwrap_or("");
        let ball = enc.ball.as_deref().unwrap_or("");
        let location = enc.location.as_deref().unwrap_or("");
        let shiny = if enc.is_shiny { "Sim" } else { "Não" };
        let fields = [
            enc.occurred_at.to_string(),
            acc_name,
            enc.kind.display_label().to_string(),
            enc.species.clone(),
            level,
            iv,
            nature.to_string(),
            ball.to_string(),
            location.to_string(),
            shiny.to_string(),
        ];
        let line = fields
            .iter()
            .map(|f| escape_csv_field(f))
            .collect::<Vec<_>>()
            .join(",");
        out.push_str(&line);
        out.push_str("\r\n");
    }
    out
}
