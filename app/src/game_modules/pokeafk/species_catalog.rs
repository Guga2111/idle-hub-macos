//! Catálogo oficial extraído diretamente dos módulos públicos do `pokeafk.io`
//! (`roster-*.js` e `socialLinks-*.js` — apenas espécies efetivamente liberadas no jogo,
//! seus golpes/cooldowns/AoE reais e as 677 caçadas oficiais por região).

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

use serde::{Deserialize, Serialize};

use super::types_chart::{parse_type, PokemonType};

const REAL_DATA_JSON: &str = include_str!("../../../assets/pokeafk/real_data.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MoveCategory {
    Physical,
    Special,
}

fn default_move_accuracy() -> u8 {
    100
}

fn default_move_multi_hit() -> u8 {
    1
}

fn default_move_learn_level() -> u16 {
    1
}

fn default_growth_rate() -> String {
    "medium_fast".to_string()
}

fn default_unit_f64() -> f64 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MoveSpec {
    pub name: String,
    pub move_type: PokemonType,
    pub power: u32,
    pub category: MoveCategory,
    pub cooldown_secs: f64,
    pub is_aoe: bool,
    #[serde(default = "default_move_accuracy")]
    pub accuracy: u8,
    #[serde(default)]
    pub dodge: bool,
    #[serde(default)]
    pub high_crit: bool,
    #[serde(default = "default_move_multi_hit")]
    pub multi_hit: u8,
    #[serde(default = "default_move_learn_level")]
    pub learn_level: u16,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpeciesDef {
    pub dex_id: u16,
    pub name: String,
    pub primary: PokemonType,
    pub secondary: Option<PokemonType>,
    pub hp: u16,
    pub atk: u16,
    pub def: u16,
    pub spa: u16,
    pub spd: u16,
    pub spe: u16,
    pub exp_yield: u16,
    pub growth_rate: String,
    pub is_fully_evolved: bool,
    pub is_legendary: bool,
    pub region: &'static str,
    pub moves: Vec<MoveSpec>,
}

pub const LEGENDARY_DEX_IDS: &[u16] = &[
    144, 145, 146, 150, 151, 243, 244, 245, 249, 250, 251, 377, 378, 379, 380, 381, 382, 383, 384,
    385, 386, 480, 481, 482, 483, 484, 485, 486, 487, 488, 489, 490, 491, 492, 493,
];

pub fn is_legendary_dex(dex_id: u16) -> bool {
    LEGENDARY_DEX_IDS.contains(&dex_id)
}

impl SpeciesDef {
    pub fn bst(&self) -> u16 {
        self.hp + self.atk + self.def + self.spa + self.spd + self.spe
    }

    pub fn default_moves(&self) -> Vec<MoveSpec> {
        if !self.moves.is_empty() {
            return self.moves.clone();
        }
        vec![MoveSpec {
            name: "Tackle".to_string(),
            move_type: self.primary,
            power: 40,
            category: if self.spa > self.atk {
                MoveCategory::Special
            } else {
                MoveCategory::Physical
            },
            cooldown_secs: 1.5,
            is_aoe: false,
            accuracy: 100,
            dodge: false,
            high_crit: false,
            multi_hit: 1,
            learn_level: 1,
        }]
    }

    /// Golpes de dano aprendidos até `level` (ordenados como no catálogo). Se o Pokémon
    /// ainda não atingiu o nível de nenhum golpe do catálogo, retorna os de menor nível.
    pub fn moves_at_level(&self, level: u16) -> Vec<MoveSpec> {
        let lvl = level.max(1);
        let learned: Vec<MoveSpec> = self
            .moves
            .iter()
            .filter(|m| m.power > 1 && m.learn_level <= lvl)
            .cloned()
            .collect();
        if !learned.is_empty() {
            return learned;
        }
        let mut fallback = self.default_moves();
        fallback.sort_by_key(|m| m.learn_level);
        fallback.truncate(4);
        fallback
    }

    /// Até 4 últimos golpes aprendidos por nível até `level` (espelha `ECe(species, lv)` do `pokeafk.io`
    /// para inimigos selvagens em combate).
    pub fn wild_moves_at_level(&self, level: u16) -> Vec<MoveSpec> {
        let lvl = level.max(1);
        let mut learned: Vec<MoveSpec> = self
            .moves
            .iter()
            .filter(|m| m.power > 1 && m.learn_level <= lvl)
            .cloned()
            .collect();
        if learned.is_empty() {
            return self.moves_at_level(lvl);
        }
        learned.sort_by_key(|m| m.learn_level);
        let start = learned.len().saturating_sub(4);
        learned.split_off(start)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RealHuntSlot {
    pub dex: u16,
    pub min_lv: u16,
    pub max_lv: u16,
    pub weight: f64,
    pub exp_yield: u16,
    pub hp: u16,
    pub atk: u16,
    pub def: u16,
    pub spa: u16,
    pub spd: u16,
    pub spe: u16,
    pub primary: PokemonType,
    pub secondary: Option<PokemonType>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RealHuntDef {
    pub id: String,
    pub name: String,
    pub region_id: String,
    pub region: String,
    pub main_dex: u16,
    pub enemy_species: String,
    pub enemy_primary: PokemonType,
    pub enemy_secondary: Option<PokemonType>,
    pub min_lv: u16,
    pub max_lv: u16,
    pub rec_lv: u16,
    pub trainer_level_req: u16,
    pub badges_req: u8,
    pub mode: Option<String>,
    pub rod: Option<String>,
    pub bulk_mult: f64,
    pub xp_mult: f64,
    pub dmg_mult: f64,
    pub slots: Vec<RealHuntSlot>,
}

#[derive(Debug, Clone)]
pub struct RealRegionDef {
    pub id: String,
    pub name: String,
}

#[derive(Debug)]
pub struct RealPokeAfkDataset {
    pub ko_exp_mult: f64,
    pub ko_exp_cut: HashMap<u16, f64>,
    pub ko_exp_floor: HashMap<String, f64>,
    pub regions: Vec<RealRegionDef>,
    /// 456 espécies não-lendárias efetivamente liberadas no jogo (padrão).
    pub species: Vec<SpeciesDef>,
    /// Todas as espécies incluindo lendários/míticos Gen 1–4 (exibidas apenas quando solicitado).
    pub species_with_legendaries: Vec<SpeciesDef>,
    pub hunts: Vec<RealHuntDef>,
    moves_by_norm_name: HashMap<String, MoveSpec>,
    species_by_dex: HashMap<u16, usize>,
    species_by_norm_name: HashMap<String, usize>,
    all_species_by_dex: HashMap<u16, usize>,
    all_species_by_norm_name: HashMap<String, usize>,
}

#[derive(Deserialize)]
struct RawDataset {
    ko_exp_mult: f64,
    ko_exp_cut: HashMap<String, f64>,
    ko_exp_floor: HashMap<String, f64>,
    regions: Vec<RawRegion>,
    #[serde(default)]
    moves: Vec<RawMove>,
    species: Vec<RawSpecies>,
    hunts: Vec<RawHunt>,
}

#[derive(Deserialize)]
struct RawRegion {
    id: String,
    name: String,
}

#[derive(Deserialize)]
struct RawMove {
    name: String,
    move_type: String,
    power: u32,
    category: MoveCategory,
    cooldown_secs: f64,
    is_aoe: bool,
    #[serde(default = "default_move_accuracy")]
    accuracy: u8,
    #[serde(default)]
    dodge: bool,
    #[serde(default)]
    high_crit: bool,
    #[serde(default = "default_move_multi_hit")]
    multi_hit: u8,
    #[serde(default = "default_move_learn_level")]
    learn_level: u16,
}

#[derive(Deserialize)]
struct RawSpecies {
    dex_id: u16,
    name: String,
    primary: String,
    secondary: Option<String>,
    hp: u16,
    atk: u16,
    def: u16,
    spa: u16,
    spd: u16,
    spe: u16,
    exp_yield: u16,
    #[serde(default = "default_growth_rate")]
    growth_rate: String,
    is_fully_evolved: bool,
    #[serde(default)]
    is_legendary: bool,
    moves: Vec<RawMove>,
}

#[derive(Deserialize)]
struct RawHuntSlot {
    dex: u16,
    min_lv: u16,
    max_lv: u16,
    w: f64,
    exp_yield: u16,
    hp: u16,
    atk: u16,
    def: u16,
    spa: u16,
    spd: u16,
    spe: u16,
    primary: String,
    secondary: Option<String>,
}

#[derive(Deserialize)]
struct RawHunt {
    id: String,
    name: String,
    region_id: String,
    region: String,
    main_dex: u16,
    enemy_species: String,
    enemy_primary: String,
    enemy_secondary: Option<String>,
    min_lv: u16,
    max_lv: u16,
    rec_lv: u16,
    trainer_level_req: u16,
    badges_req: u8,
    mode: Option<String>,
    rod: Option<String>,
    bulk_mult: f64,
    xp_mult: f64,
    #[serde(default = "default_unit_f64")]
    dmg_mult: f64,
    slots: Vec<RawHuntSlot>,
}

fn region_for_dex(dex_id: u16) -> &'static str {
    match dex_id {
        1..=151 => "Kanto",
        152..=251 => "Johto",
        252..=386 => "Hoenn",
        _ => "Sinnoh",
    }
}

fn load_real_dataset() -> RealPokeAfkDataset {
    let raw: RawDataset =
        serde_json::from_str(REAL_DATA_JSON).expect("real_data.json do pokeafk.io inválido");

    let ko_exp_cut = raw
        .ko_exp_cut
        .into_iter()
        .filter_map(|(k, v)| k.parse::<u16>().ok().map(|id| (id, v)))
        .collect();

    let regions = raw
        .regions
        .into_iter()
        .map(|r| RealRegionDef {
            id: r.id,
            name: r.name,
        })
        .collect();

    let mut species = Vec::with_capacity(raw.species.len());
    let mut species_by_dex = HashMap::with_capacity(raw.species.len());
    let mut species_by_norm_name = HashMap::with_capacity(raw.species.len());

    let mut species_with_legendaries =
        Vec::with_capacity(raw.species.len() + LEGENDARY_DEX_IDS.len());
    let mut all_species_by_dex =
        HashMap::with_capacity(raw.species.len() + LEGENDARY_DEX_IDS.len());
    let mut all_species_by_norm_name =
        HashMap::with_capacity(raw.species.len() + LEGENDARY_DEX_IDS.len());

    let mut moves_by_norm_name: HashMap<String, MoveSpec> = HashMap::with_capacity(raw.moves.len());
    for rm in raw.moves {
        let spec = MoveSpec {
            name: rm.name,
            move_type: parse_type(&rm.move_type).unwrap_or(PokemonType::Normal),
            power: rm.power,
            category: rm.category,
            cooldown_secs: rm.cooldown_secs.clamp(0.4, 30.0),
            is_aoe: rm.is_aoe,
            accuracy: rm.accuracy,
            dodge: rm.dodge,
            high_crit: rm.high_crit,
            multi_hit: rm.multi_hit.max(1),
            learn_level: rm.learn_level.max(1),
        };
        let norm = normalize_move_key(&spec.name);
        if !norm.is_empty() {
            moves_by_norm_name.insert(norm, spec);
        }
    }

    for rs in raw.species {
        let primary = parse_type(&rs.primary).unwrap_or(PokemonType::Normal);
        let secondary = rs.secondary.as_deref().and_then(parse_type);
        let moves: Vec<MoveSpec> = rs
            .moves
            .into_iter()
            .map(|m| {
                let spec = MoveSpec {
                    name: m.name,
                    move_type: parse_type(&m.move_type).unwrap_or(primary),
                    power: m.power,
                    category: m.category,
                    cooldown_secs: m.cooldown_secs,
                    is_aoe: m.is_aoe,
                    accuracy: m.accuracy,
                    dodge: m.dodge,
                    high_crit: m.high_crit,
                    multi_hit: m.multi_hit.max(1),
                    learn_level: m.learn_level.max(1),
                };
                let norm = normalize_move_key(&spec.name);
                if !norm.is_empty() {
                    moves_by_norm_name
                        .entry(norm)
                        .or_insert_with(|| spec.clone());
                }
                spec
            })
            .collect();
        let is_legendary = rs.is_legendary || is_legendary_dex(rs.dex_id);
        let def = SpeciesDef {
            dex_id: rs.dex_id,
            name: rs.name,
            primary,
            secondary,
            hp: rs.hp,
            atk: rs.atk,
            def: rs.def,
            spa: rs.spa,
            spd: rs.spd,
            spe: rs.spe,
            exp_yield: rs.exp_yield,
            growth_rate: rs.growth_rate,
            is_fully_evolved: rs.is_fully_evolved,
            is_legendary,
            region: region_for_dex(rs.dex_id),
            moves,
        };
        let norm_name = normalize_species_name(&def.name);
        let all_idx = species_with_legendaries.len();
        all_species_by_dex.insert(def.dex_id, all_idx);
        all_species_by_norm_name.insert(norm_name.clone(), all_idx);
        species_with_legendaries.push(def.clone());

        if !def.is_legendary {
            let idx = species.len();
            species_by_dex.insert(def.dex_id, idx);
            species_by_norm_name.insert(norm_name, idx);
            species.push(def);
        }
    }

    for leg in build_gen1_to_4_legendaries() {
        if all_species_by_dex.contains_key(&leg.dex_id) {
            continue;
        }
        let norm_name = normalize_species_name(&leg.name);
        let all_idx = species_with_legendaries.len();
        all_species_by_dex.insert(leg.dex_id, all_idx);
        all_species_by_norm_name.insert(norm_name, all_idx);
        species_with_legendaries.push(leg);
    }

    let hunts = raw
        .hunts
        .into_iter()
        .map(|rh| RealHuntDef {
            id: rh.id,
            name: rh.name,
            region_id: rh.region_id,
            region: rh.region,
            main_dex: rh.main_dex,
            enemy_species: rh.enemy_species,
            enemy_primary: parse_type(&rh.enemy_primary).unwrap_or(PokemonType::Normal),
            enemy_secondary: rh.enemy_secondary.as_deref().and_then(parse_type),
            min_lv: rh.min_lv,
            max_lv: rh.max_lv,
            rec_lv: rh.rec_lv,
            trainer_level_req: rh.trainer_level_req,
            badges_req: rh.badges_req,
            mode: rh.mode,
            rod: rh.rod,
            bulk_mult: if rh.bulk_mult > 0.0 {
                rh.bulk_mult
            } else {
                1.0
            },
            xp_mult: if rh.xp_mult > 0.0 { rh.xp_mult } else { 1.0 },
            dmg_mult: if rh.dmg_mult.is_finite() && rh.dmg_mult > 0.05 {
                rh.dmg_mult
            } else {
                1.0
            },
            slots: rh
                .slots
                .into_iter()
                .map(|s| RealHuntSlot {
                    dex: s.dex,
                    min_lv: s.min_lv,
                    max_lv: s.max_lv,
                    weight: s.w.max(1.0),
                    exp_yield: s.exp_yield,
                    hp: s.hp,
                    atk: s.atk,
                    def: s.def,
                    spa: s.spa,
                    spd: s.spd,
                    spe: s.spe,
                    primary: parse_type(&s.primary).unwrap_or(PokemonType::Normal),
                    secondary: s.secondary.as_deref().and_then(parse_type),
                })
                .collect(),
        })
        .collect();

    RealPokeAfkDataset {
        ko_exp_mult: raw.ko_exp_mult,
        ko_exp_cut,
        ko_exp_floor: raw.ko_exp_floor,
        regions,
        species,
        species_with_legendaries,
        hunts,
        moves_by_norm_name,
        species_by_dex,
        species_by_norm_name,
        all_species_by_dex,
        all_species_by_norm_name,
    }
}

fn mv(
    name: &str,
    move_type: PokemonType,
    power: u32,
    category: MoveCategory,
    cooldown_secs: f64,
    is_aoe: bool,
) -> MoveSpec {
    MoveSpec {
        name: name.to_string(),
        move_type,
        power,
        category,
        cooldown_secs,
        is_aoe,
        accuracy: 100,
        dodge: is_aoe,
        high_crit: false,
        multi_hit: 1,
        learn_level: 1,
    }
}

#[allow(clippy::too_many_arguments)]
fn leg(
    dex_id: u16,
    name: &str,
    primary: PokemonType,
    secondary: Option<PokemonType>,
    hp: u16,
    atk: u16,
    def: u16,
    spa: u16,
    spd: u16,
    spe: u16,
    moves: Vec<MoveSpec>,
) -> SpeciesDef {
    SpeciesDef {
        dex_id,
        name: name.to_string(),
        primary,
        secondary,
        hp,
        atk,
        def,
        spa,
        spd,
        spe,
        exp_yield: 260,
        growth_rate: "slow".to_string(),
        is_fully_evolved: true,
        is_legendary: true,
        region: region_for_dex(dex_id),
        moves,
    }
}

/// Definições oficiais dos 35 lendários/míticos Gen 1–4 (`is_legendary = true`),
/// exibidos apenas quando o usuário marca `mostrar lendários` na Tier List.
fn build_gen1_to_4_legendaries() -> Vec<SpeciesDef> {
    use MoveCategory::{Physical as Phy, Special as Spc};
    use PokemonType as T;
    vec![
        leg(
            144,
            "Articuno",
            T::Ice,
            Some(T::Flying),
            90,
            85,
            100,
            95,
            125,
            85,
            vec![
                mv("Blizzard", T::Ice, 110, Spc, 5.5, true),
                mv("Ice Beam", T::Ice, 90, Spc, 3.5, true),
                mv("Hurricane", T::Flying, 110, Spc, 5.0, true),
                mv("Air Slash", T::Flying, 75, Spc, 2.5, true),
            ],
        ),
        leg(
            145,
            "Zapdos",
            T::Electric,
            Some(T::Flying),
            90,
            90,
            85,
            125,
            90,
            100,
            vec![
                mv("Discharge", T::Electric, 80, Spc, 4.0, true),
                mv("Thunderbolt", T::Electric, 95, Spc, 4.0, true),
                mv("Drill Peck", T::Flying, 80, Phy, 2.0, false),
                mv("Heat Wave", T::Fire, 95, Spc, 4.5, true),
            ],
        ),
        leg(
            146,
            "Moltres",
            T::Fire,
            Some(T::Flying),
            90,
            100,
            90,
            125,
            85,
            90,
            vec![
                mv("Heat Wave", T::Fire, 95, Spc, 4.0, true),
                mv("Flamethrower", T::Fire, 95, Spc, 4.0, true),
                mv("Air Slash", T::Flying, 75, Spc, 2.5, true),
                mv("SolarBeam", T::Grass, 120, Spc, 6.0, true),
            ],
        ),
        leg(
            150,
            "Mewtwo",
            T::Psychic,
            None,
            106,
            110,
            90,
            154,
            90,
            130,
            vec![
                mv("Psychic", T::Psychic, 90, Spc, 4.5, true),
                mv("Aura Sphere", T::Fighting, 80, Spc, 2.8, false),
                mv("Shadow Ball", T::Ghost, 80, Spc, 3.0, true),
                mv("Ice Beam", T::Ice, 90, Spc, 3.5, true),
            ],
        ),
        leg(
            151,
            "Mew",
            T::Psychic,
            None,
            100,
            100,
            100,
            100,
            100,
            100,
            vec![
                mv("Psychic", T::Psychic, 90, Spc, 4.5, true),
                mv("Aura Sphere", T::Fighting, 80, Spc, 2.8, false),
                mv("Surf", T::Water, 95, Spc, 4.0, true),
                mv("Flamethrower", T::Fire, 95, Spc, 4.0, true),
            ],
        ),
        leg(
            243,
            "Raikou",
            T::Electric,
            None,
            90,
            85,
            75,
            115,
            100,
            115,
            vec![
                mv("Thunderbolt", T::Electric, 95, Spc, 4.0, true),
                mv("Discharge", T::Electric, 80, Spc, 4.0, true),
                mv("Extrasensory", T::Psychic, 80, Spc, 2.4, false),
                mv("Shadow Ball", T::Ghost, 80, Spc, 3.0, true),
            ],
        ),
        leg(
            244,
            "Entei",
            T::Fire,
            None,
            115,
            115,
            85,
            90,
            75,
            100,
            vec![
                mv("Flare Blitz", T::Fire, 120, Phy, 3.5, true),
                mv("Flamethrower", T::Fire, 95, Spc, 4.0, true),
                mv("Stone Edge", T::Rock, 100, Phy, 5.0, true),
                mv("Iron Head", T::Steel, 80, Phy, 2.5, false),
            ],
        ),
        leg(
            245,
            "Suicune",
            T::Water,
            None,
            100,
            75,
            115,
            90,
            115,
            85,
            vec![
                mv("Surf", T::Water, 95, Spc, 4.0, true),
                mv("Ice Beam", T::Ice, 90, Spc, 3.5, true),
                mv("Hydro Pump", T::Water, 120, Spc, 7.0, true),
                mv("Extrasensory", T::Psychic, 80, Spc, 2.4, false),
            ],
        ),
        leg(
            249,
            "Lugia",
            T::Psychic,
            Some(T::Flying),
            106,
            90,
            130,
            90,
            154,
            110,
            vec![
                mv("Aeroblast", T::Flying, 100, Spc, 4.5, true),
                mv("Psychic", T::Psychic, 90, Spc, 4.5, true),
                mv("Ice Beam", T::Ice, 90, Spc, 3.5, true),
                mv("Earth Power", T::Ground, 90, Spc, 5.0, true),
            ],
        ),
        leg(
            250,
            "Ho-Oh",
            T::Fire,
            Some(T::Flying),
            106,
            130,
            90,
            110,
            154,
            90,
            vec![
                mv("Sacred Fire", T::Fire, 100, Phy, 4.0, true),
                mv("Brave Bird", T::Flying, 120, Phy, 4.5, true),
                mv("Earthquake", T::Ground, 100, Phy, 5.5, true),
                mv("Flamethrower", T::Fire, 95, Spc, 4.0, true),
            ],
        ),
        leg(
            251,
            "Celebi",
            T::Psychic,
            Some(T::Grass),
            100,
            100,
            100,
            100,
            100,
            100,
            vec![
                mv("Leaf Storm", T::Grass, 120, Spc, 5.5, true),
                mv("Psychic", T::Psychic, 90, Spc, 4.5, true),
                mv("Energy Ball", T::Grass, 90, Spc, 3.5, false),
                mv("Earth Power", T::Ground, 90, Spc, 5.0, true),
            ],
        ),
        leg(
            377,
            "Regirock",
            T::Rock,
            None,
            80,
            100,
            200,
            50,
            100,
            50,
            vec![
                mv("Stone Edge", T::Rock, 100, Phy, 5.0, true),
                mv("Rock Slide", T::Rock, 75, Phy, 3.2, true),
                mv("Earthquake", T::Ground, 100, Phy, 5.5, true),
                mv("Superpower", T::Fighting, 120, Phy, 5.0, false),
            ],
        ),
        leg(
            378,
            "Regice",
            T::Ice,
            None,
            80,
            50,
            100,
            100,
            200,
            50,
            vec![
                mv("Ice Beam", T::Ice, 90, Spc, 3.5, true),
                mv("Blizzard", T::Ice, 110, Spc, 5.5, true),
                mv("Thunderbolt", T::Electric, 95, Spc, 4.0, true),
                mv("Focus Blast", T::Fighting, 120, Spc, 6.0, true),
            ],
        ),
        leg(
            379,
            "Registeel",
            T::Steel,
            None,
            80,
            75,
            150,
            75,
            150,
            50,
            vec![
                mv("Flash Cannon", T::Steel, 80, Spc, 3.2, true),
                mv("Iron Head", T::Steel, 80, Phy, 2.5, false),
                mv("Earthquake", T::Ground, 100, Phy, 5.5, true),
                mv("Hammer Arm", T::Fighting, 100, Phy, 4.0, false),
            ],
        ),
        leg(
            380,
            "Latias",
            T::Dragon,
            Some(T::Psychic),
            80,
            80,
            90,
            110,
            130,
            110,
            vec![
                mv("Dragon Pulse", T::Dragon, 85, Spc, 3.2, true),
                mv("Psychic", T::Psychic, 90, Spc, 4.5, true),
                mv("Surf", T::Water, 95, Spc, 4.0, true),
                mv("Ice Beam", T::Ice, 90, Spc, 3.5, true),
            ],
        ),
        leg(
            381,
            "Latios",
            T::Dragon,
            Some(T::Psychic),
            80,
            90,
            80,
            130,
            110,
            110,
            vec![
                mv("Draco Meteor", T::Dragon, 130, Spc, 6.0, true),
                mv("Dragon Pulse", T::Dragon, 85, Spc, 3.2, true),
                mv("Psychic", T::Psychic, 90, Spc, 4.5, true),
                mv("Surf", T::Water, 95, Spc, 4.0, true),
            ],
        ),
        leg(
            382,
            "Kyogre",
            T::Water,
            None,
            100,
            100,
            90,
            150,
            140,
            90,
            vec![
                mv("Water Spout", T::Water, 150, Spc, 6.0, true),
                mv("Surf", T::Water, 95, Spc, 4.0, true),
                mv("Ice Beam", T::Ice, 90, Spc, 3.5, true),
                mv("Thunder", T::Electric, 120, Spc, 5.5, true),
            ],
        ),
        leg(
            383,
            "Groudon",
            T::Ground,
            None,
            100,
            150,
            140,
            100,
            90,
            90,
            vec![
                mv("Earthquake", T::Ground, 100, Phy, 4.5, true),
                mv("Precipice Blades", T::Ground, 120, Phy, 5.5, true),
                mv("Fire Punch", T::Fire, 75, Phy, 2.2, false),
                mv("Stone Edge", T::Rock, 100, Phy, 5.0, true),
            ],
        ),
        leg(
            384,
            "Rayquaza",
            T::Dragon,
            Some(T::Flying),
            105,
            150,
            90,
            150,
            90,
            95,
            vec![
                mv("Outrage", T::Dragon, 120, Phy, 4.5, true),
                mv("Dragon Pulse", T::Dragon, 85, Spc, 3.2, true),
                mv("Air Slash", T::Flying, 75, Spc, 2.5, true),
                mv("Earthquake", T::Ground, 100, Phy, 5.5, true),
            ],
        ),
        leg(
            385,
            "Jirachi",
            T::Steel,
            Some(T::Psychic),
            100,
            100,
            100,
            100,
            100,
            100,
            vec![
                mv("Doom Desire", T::Steel, 120, Spc, 5.5, true),
                mv("Psychic", T::Psychic, 90, Spc, 4.5, true),
                mv("Iron Head", T::Steel, 80, Phy, 2.5, false),
                mv("Thunderbolt", T::Electric, 95, Spc, 4.0, true),
            ],
        ),
        leg(
            386,
            "Deoxys",
            T::Psychic,
            None,
            50,
            150,
            50,
            150,
            50,
            150,
            vec![
                mv("Psycho Boost", T::Psychic, 140, Spc, 6.0, true),
                mv("Psychic", T::Psychic, 90, Spc, 4.5, true),
                mv("Ice Beam", T::Ice, 90, Spc, 3.5, true),
                mv("Superpower", T::Fighting, 120, Phy, 5.0, false),
            ],
        ),
        leg(
            480,
            "Uxie",
            T::Psychic,
            None,
            75,
            75,
            130,
            75,
            130,
            95,
            vec![
                mv("Psychic", T::Psychic, 90, Spc, 4.5, true),
                mv("Extrasensory", T::Psychic, 80, Spc, 2.4, false),
                mv("Energy Ball", T::Grass, 90, Spc, 3.5, false),
                mv("Thunderbolt", T::Electric, 95, Spc, 4.0, true),
            ],
        ),
        leg(
            481,
            "Mesprit",
            T::Psychic,
            None,
            80,
            105,
            105,
            105,
            105,
            80,
            vec![
                mv("Psychic", T::Psychic, 90, Spc, 4.5, true),
                mv("Ice Beam", T::Ice, 90, Spc, 3.5, true),
                mv("Thunderbolt", T::Electric, 95, Spc, 4.0, true),
                mv("Energy Ball", T::Grass, 90, Spc, 3.5, false),
            ],
        ),
        leg(
            482,
            "Azelf",
            T::Psychic,
            None,
            75,
            125,
            70,
            125,
            70,
            115,
            vec![
                mv("Psychic", T::Psychic, 90, Spc, 4.5, true),
                mv("Flamethrower", T::Fire, 95, Spc, 4.0, true),
                mv("Thunderbolt", T::Electric, 95, Spc, 4.0, true),
                mv("Shadow Ball", T::Ghost, 80, Spc, 3.0, true),
            ],
        ),
        leg(
            483,
            "Dialga",
            T::Steel,
            Some(T::Dragon),
            100,
            120,
            120,
            150,
            100,
            90,
            vec![
                mv("Roar of Time", T::Dragon, 150, Spc, 6.5, true),
                mv("Flash Cannon", T::Steel, 80, Spc, 3.2, true),
                mv("Earth Power", T::Ground, 90, Spc, 5.0, true),
                mv("Flamethrower", T::Fire, 95, Spc, 4.0, true),
            ],
        ),
        leg(
            484,
            "Palkia",
            T::Water,
            Some(T::Dragon),
            90,
            120,
            100,
            150,
            120,
            100,
            vec![
                mv("Spacial Rend", T::Dragon, 100, Spc, 4.0, true),
                mv("Surf", T::Water, 95, Spc, 4.0, true),
                mv("Flamethrower", T::Fire, 95, Spc, 4.0, true),
                mv("Thunderbolt", T::Electric, 95, Spc, 4.0, true),
            ],
        ),
        leg(
            485,
            "Heatran",
            T::Fire,
            Some(T::Steel),
            91,
            90,
            106,
            130,
            106,
            77,
            vec![
                mv("Lava Plume", T::Fire, 80, Spc, 3.0, true),
                mv("Heat Wave", T::Fire, 95, Spc, 4.0, true),
                mv("Flash Cannon", T::Steel, 80, Spc, 3.2, true),
                mv("Earth Power", T::Ground, 90, Spc, 5.0, true),
            ],
        ),
        leg(
            486,
            "Regigigas",
            T::Normal,
            None,
            110,
            160,
            110,
            80,
            110,
            100,
            vec![
                mv("Crush Grip", T::Normal, 120, Phy, 4.5, false),
                mv("Earthquake", T::Ground, 100, Phy, 5.5, true),
                mv("Drain Punch", T::Fighting, 75, Phy, 2.5, false),
                mv("Stone Edge", T::Rock, 100, Phy, 5.0, true),
            ],
        ),
        leg(
            487,
            "Giratina",
            T::Ghost,
            Some(T::Dragon),
            150,
            100,
            120,
            100,
            120,
            90,
            vec![
                mv("Shadow Force", T::Ghost, 120, Phy, 5.0, true),
                mv("Dragon Pulse", T::Dragon, 85, Spc, 3.2, true),
                mv("Earth Power", T::Ground, 90, Spc, 5.0, true),
                mv("Aura Sphere", T::Fighting, 80, Spc, 2.8, false),
            ],
        ),
        leg(
            488,
            "Cresselia",
            T::Psychic,
            None,
            120,
            70,
            120,
            75,
            130,
            85,
            vec![
                mv("Psychic", T::Psychic, 90, Spc, 4.5, true),
                mv("Moonblast", T::Fairy, 95, Spc, 3.2, false),
                mv("Ice Beam", T::Ice, 90, Spc, 3.5, true),
                mv("Energy Ball", T::Grass, 90, Spc, 3.5, false),
            ],
        ),
        leg(
            489,
            "Phione",
            T::Water,
            None,
            80,
            80,
            80,
            80,
            80,
            80,
            vec![
                mv("Surf", T::Water, 95, Spc, 4.0, true),
                mv("Ice Beam", T::Ice, 90, Spc, 3.5, true),
                mv("BubbleBeam", T::Water, 65, Spc, 2.8, true),
                mv("Energy Ball", T::Grass, 90, Spc, 3.5, false),
            ],
        ),
        leg(
            490,
            "Manaphy",
            T::Water,
            None,
            100,
            100,
            100,
            100,
            100,
            100,
            vec![
                mv("Surf", T::Water, 95, Spc, 4.0, true),
                mv("Ice Beam", T::Ice, 90, Spc, 3.5, true),
                mv("Energy Ball", T::Grass, 90, Spc, 3.5, false),
                mv("Psychic", T::Psychic, 90, Spc, 4.5, true),
            ],
        ),
        leg(
            491,
            "Darkrai",
            T::Dark,
            None,
            70,
            90,
            90,
            135,
            90,
            125,
            vec![
                mv("Dark Pulse", T::Dark, 80, Spc, 3.0, true),
                mv("Ice Beam", T::Ice, 90, Spc, 3.5, true),
                mv("Sludge Bomb", T::Poison, 90, Spc, 3.5, true),
                mv("Focus Blast", T::Fighting, 120, Spc, 6.0, true),
            ],
        ),
        leg(
            492,
            "Shaymin",
            T::Grass,
            None,
            100,
            100,
            100,
            100,
            100,
            100,
            vec![
                mv("Seed Flare", T::Grass, 120, Spc, 5.0, true),
                mv("Energy Ball", T::Grass, 90, Spc, 3.5, false),
                mv("Earth Power", T::Ground, 90, Spc, 5.0, true),
                mv("Air Slash", T::Flying, 75, Spc, 2.5, true),
            ],
        ),
        leg(
            493,
            "Arceus",
            T::Normal,
            None,
            120,
            120,
            120,
            120,
            120,
            120,
            vec![
                mv("Judgment", T::Normal, 100, Spc, 3.5, true),
                mv("Earthquake", T::Ground, 100, Phy, 5.0, true),
                mv("Ice Beam", T::Ice, 90, Spc, 3.5, true),
                mv("Flamethrower", T::Fire, 95, Spc, 4.0, true),
            ],
        ),
    ]
}

/// Constantes oficiais de combate extraídas ao vivo de `socialLinks-*.js` (`se.combat` + XP).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveCombatConstants {
    pub dmg_scale: f64,
    pub area_factor: f64,
    pub gcd_base_secs: f64,
    pub gcd_min_secs: f64,
    pub gcd_max_secs: f64,
    pub pack_spawn_from: u8,
    pub ko_exp_mult: f64,
    pub ko_exp_cut: HashMap<u16, f64>,
    pub ko_exp_floor: HashMap<String, f64>,
}

impl LiveCombatConstants {
    pub fn from_bundled() -> Self {
        let ds = real_dataset();
        Self {
            dmg_scale: 0.6,
            area_factor: 0.75,
            gcd_base_secs: 1.2,
            gcd_min_secs: 0.7,
            gcd_max_secs: 2.0,
            pack_spawn_from: 4,
            ko_exp_mult: ds.ko_exp_mult,
            ko_exp_cut: ds.ko_exp_cut.clone(),
            ko_exp_floor: ds.ko_exp_floor.clone(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LiveCombatPatch {
    pub dmg_scale: Option<f64>,
    pub area_factor: Option<f64>,
    pub gcd_base_ms: Option<f64>,
    pub gcd_min_ms: Option<f64>,
    pub gcd_max_ms: Option<f64>,
    pub pack_spawn_from: Option<u8>,
    pub ko_exp_mult: Option<f64>,
    #[serde(default)]
    pub ko_exp_cut: HashMap<String, f64>,
    #[serde(default)]
    pub ko_exp_floor: HashMap<String, f64>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LiveMovePatch {
    pub name: String,
    pub move_type: String,
    pub power: u32,
    pub category: MoveCategory,
    pub cooldown_secs: f64,
    pub is_aoe: bool,
    #[serde(default = "default_move_accuracy")]
    pub accuracy: u8,
    #[serde(default)]
    pub dodge: bool,
    #[serde(default)]
    pub high_crit: bool,
    #[serde(default = "default_move_multi_hit")]
    pub multi_hit: u8,
    #[serde(default = "default_move_learn_level")]
    pub learn_level: u16,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LiveSpeciesPatch {
    pub dex_id: u16,
    pub name: String,
    pub primary: String,
    pub secondary: Option<String>,
    pub hp: u16,
    pub atk: u16,
    pub def: u16,
    pub spa: u16,
    pub spd: u16,
    pub spe: u16,
    pub exp_yield: u16,
    #[serde(default = "default_growth_rate")]
    pub growth_rate: String,
    pub is_fully_evolved: bool,
    #[serde(default)]
    pub moves: Vec<LiveMovePatch>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LiveRegionPatch {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LiveHuntSlotPatch {
    pub dex: u16,
    pub min_lv: u16,
    pub max_lv: u16,
    pub w: f64,
    pub exp_yield: u16,
    pub hp: u16,
    pub atk: u16,
    pub def: u16,
    pub spa: u16,
    pub spd: u16,
    pub spe: u16,
    pub primary: String,
    pub secondary: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LiveHuntPatch {
    pub id: String,
    pub name: String,
    pub region_id: String,
    pub region: String,
    pub main_dex: u16,
    pub enemy_species: String,
    pub enemy_primary: String,
    pub enemy_secondary: Option<String>,
    pub min_lv: u16,
    pub max_lv: u16,
    pub rec_lv: u16,
    pub trainer_level_req: u16,
    pub badges_req: u8,
    pub mode: Option<String>,
    pub rod: Option<String>,
    pub bulk_mult: f64,
    pub xp_mult: f64,
    #[serde(default = "default_unit_f64")]
    pub dmg_mult: f64,
    pub slots: Vec<LiveHuntSlotPatch>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LiveBundlePatch {
    pub game_version: Option<String>,
    pub combat: Option<LiveCombatPatch>,
    #[serde(default)]
    pub species: Vec<LiveSpeciesPatch>,
    #[serde(default)]
    pub moves: Vec<LiveMovePatch>,
    #[serde(default)]
    pub regions: Vec<LiveRegionPatch>,
    #[serde(default)]
    pub hunts: Vec<LiveHuntPatch>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveBundleSyncSummary {
    pub game_version: Option<String>,
    pub species_updated: usize,
    pub hunts_updated: usize,
    pub combat_updated: bool,
}

#[derive(Debug)]
struct LiveOverlay {
    combat: LiveCombatConstants,
    species_by_dex: HashMap<u16, SpeciesDef>,
    moves_by_norm_name: HashMap<String, MoveSpec>,
    regions: Vec<String>,
    hunts: Vec<RealHuntDef>,
}

static REAL_DATASET: OnceLock<RealPokeAfkDataset> = OnceLock::new();
static LIVE_OVERLAY: OnceLock<RwLock<Option<Arc<LiveOverlay>>>> = OnceLock::new();

fn live_overlay_lock() -> &'static RwLock<Option<Arc<LiveOverlay>>> {
    LIVE_OVERLAY.get_or_init(|| RwLock::new(None))
}

impl LiveBundlePatch {
    /// Todos os módulos do jogo foram extraídos. Só um patch completo pode substituir o atual.
    pub fn is_complete(&self) -> bool {
        self.combat.is_some()
            && !self.species.is_empty()
            && !self.moves.is_empty()
            && !self.hunts.is_empty()
    }
}

/// Aplica em tempo de execução o patch extraído dos módulos públicos do `pokeafk.io`
/// (`roster-*.js` + `socialLinks-*.js`), atualizando constantes de combate e espécies.
pub fn apply_live_bundle_patch(patch: LiveBundlePatch) -> LiveBundleSyncSummary {
    let mut combat = LiveCombatConstants::from_bundled();
    let mut combat_updated = false;
    if let Some(c) = patch.combat {
        if let Some(v) = c
            .dmg_scale
            .filter(|v| v.is_finite() && *v > 0.05 && *v < 5.0)
        {
            combat.dmg_scale = v;
            combat_updated = true;
        }
        if let Some(v) = c
            .area_factor
            .filter(|v| v.is_finite() && *v > 0.1 && *v <= 2.0)
        {
            combat.area_factor = v;
            combat_updated = true;
        }
        if let Some(v) = c
            .gcd_base_ms
            .filter(|v| v.is_finite() && *v >= 200.0 && *v <= 5000.0)
        {
            combat.gcd_base_secs = v / 1000.0;
            combat_updated = true;
        }
        if let Some(v) = c
            .gcd_min_ms
            .filter(|v| v.is_finite() && *v >= 100.0 && *v <= 3000.0)
        {
            combat.gcd_min_secs = v / 1000.0;
            combat_updated = true;
        }
        if let Some(v) = c
            .gcd_max_ms
            .filter(|v| v.is_finite() && *v >= 500.0 && *v <= 10000.0)
        {
            combat.gcd_max_secs = v / 1000.0;
            combat_updated = true;
        }
        if let Some(v) = c.pack_spawn_from.filter(|v| (1..=6).contains(v)) {
            combat.pack_spawn_from = v;
            combat_updated = true;
        }
        if let Some(v) = c
            .ko_exp_mult
            .filter(|v| v.is_finite() && *v > 0.01 && *v < 10.0)
        {
            combat.ko_exp_mult = v;
            combat_updated = true;
        }
        if !c.ko_exp_cut.is_empty() {
            let parsed: HashMap<u16, f64> = c
                .ko_exp_cut
                .into_iter()
                .filter_map(|(k, v)| {
                    (v.is_finite() && v > 0.0 && v <= 5.0)
                        .then(|| k.parse::<u16>().ok().map(|id| (id, v)))
                        .flatten()
                })
                .collect();
            if !parsed.is_empty() {
                combat.ko_exp_cut = parsed;
                combat_updated = true;
            }
        }
        if !c.ko_exp_floor.is_empty() {
            let parsed: HashMap<String, f64> = c
                .ko_exp_floor
                .into_iter()
                .filter(|(_, v)| v.is_finite() && *v >= 0.0)
                .collect();
            if !parsed.is_empty() {
                combat.ko_exp_floor = parsed;
                combat_updated = true;
            }
        }
    }

    let mut species_by_dex = HashMap::with_capacity(patch.species.len());
    for sp in patch.species {
        if sp.dex_id == 0 || sp.dex_id > 493 || sp.name.trim().is_empty() {
            continue;
        }
        let primary = parse_type(&sp.primary).unwrap_or(PokemonType::Normal);
        let secondary = sp.secondary.as_deref().and_then(parse_type);
        let moves = sp
            .moves
            .into_iter()
            .filter(|m| m.power > 1)
            .map(|m| MoveSpec {
                name: m.name,
                move_type: parse_type(&m.move_type).unwrap_or(primary),
                power: m.power,
                category: m.category,
                cooldown_secs: m.cooldown_secs.clamp(0.4, 30.0),
                is_aoe: m.is_aoe,
                accuracy: m.accuracy,
                dodge: m.dodge,
                high_crit: m.high_crit,
                multi_hit: m.multi_hit.max(1),
                learn_level: m.learn_level.max(1),
            })
            .collect();
        let def = SpeciesDef {
            dex_id: sp.dex_id,
            name: sp.name,
            primary,
            secondary,
            hp: sp.hp.max(1),
            atk: sp.atk.max(1),
            def: sp.def.max(1),
            spa: sp.spa.max(1),
            spd: sp.spd.max(1),
            spe: sp.spe.max(1),
            exp_yield: sp.exp_yield.max(1),
            growth_rate: sp.growth_rate,
            is_fully_evolved: sp.is_fully_evolved,
            is_legendary: is_legendary_dex(sp.dex_id),
            region: region_for_dex(sp.dex_id),
            moves,
        };
        species_by_dex.insert(def.dex_id, def);
    }

    let bundled_multipliers: HashMap<&str, (f64, f64, f64)> = real_dataset()
        .hunts
        .iter()
        .map(|h| (h.id.as_str(), (h.bulk_mult, h.xp_mult, h.dmg_mult)))
        .collect();
    let mut live_hunts: Vec<RealHuntDef> = Vec::with_capacity(patch.hunts.len());
    for rh in patch.hunts {
        if rh.id.trim().is_empty()
            || rh.name.trim().is_empty()
            || rh.slots.is_empty()
            || rh.region_id.eq_ignore_ascii_case("castelo")
        {
            continue;
        }
        let slots: Vec<RealHuntSlot> = rh
            .slots
            .into_iter()
            .filter(|s| s.dex > 0)
            .map(|s| RealHuntSlot {
                dex: s.dex,
                min_lv: s.min_lv.max(1),
                max_lv: s.max_lv.max(s.min_lv.max(1)),
                weight: if s.w.is_finite() && s.w > 0.0 {
                    s.w
                } else {
                    100.0
                },
                exp_yield: s.exp_yield.max(1),
                hp: s.hp.max(1),
                atk: s.atk.max(1),
                def: s.def.max(1),
                spa: s.spa.max(1),
                spd: s.spd.max(1),
                spe: s.spe.max(1),
                primary: parse_type(&s.primary).unwrap_or(PokemonType::Normal),
                secondary: s.secondary.as_deref().and_then(parse_type),
            })
            .collect();
        if slots.is_empty() {
            continue;
        }
        let (fallback_bulk, fallback_xp, fallback_dmg) = bundled_multipliers
            .get(rh.id.as_str())
            .copied()
            .unwrap_or((1.0, 1.0, 1.0));
        let bulk_mult =
            if rh.bulk_mult.is_finite() && rh.bulk_mult > 0.05 && (rh.bulk_mult - 1.0).abs() > 1e-4
            {
                rh.bulk_mult
            } else {
                fallback_bulk
            };
        let xp_mult =
            if rh.xp_mult.is_finite() && rh.xp_mult > 0.05 && (rh.xp_mult - 1.0).abs() > 1e-4 {
                rh.xp_mult
            } else {
                fallback_xp
            };
        let dmg_mult =
            if rh.dmg_mult.is_finite() && rh.dmg_mult > 0.05 && (rh.dmg_mult - 1.0).abs() > 1e-4 {
                rh.dmg_mult
            } else {
                fallback_dmg
            };
        live_hunts.push(RealHuntDef {
            id: rh.id,
            name: rh.name,
            region_id: rh.region_id,
            region: rh.region,
            main_dex: rh.main_dex,
            enemy_species: rh.enemy_species,
            enemy_primary: parse_type(&rh.enemy_primary).unwrap_or(PokemonType::Normal),
            enemy_secondary: rh.enemy_secondary.as_deref().and_then(parse_type),
            min_lv: rh.min_lv.max(1),
            max_lv: rh.max_lv.max(rh.min_lv.max(1)),
            rec_lv: rh.rec_lv.max(1),
            trainer_level_req: rh.trainer_level_req,
            badges_req: rh.badges_req,
            mode: rh.mode,
            rod: rh.rod,
            bulk_mult,
            xp_mult,
            dmg_mult,
            slots,
        });
    }

    let mut moves_by_norm_name: HashMap<String, MoveSpec> = HashMap::new();
    for lm in patch.moves {
        if lm.name.trim().is_empty() {
            continue;
        }
        let spec = MoveSpec {
            name: lm.name,
            move_type: parse_type(&lm.move_type).unwrap_or(PokemonType::Normal),
            power: lm.power,
            category: lm.category,
            cooldown_secs: lm.cooldown_secs.clamp(0.4, 30.0),
            is_aoe: lm.is_aoe,
            accuracy: lm.accuracy,
            dodge: lm.dodge,
            high_crit: lm.high_crit,
            multi_hit: lm.multi_hit.max(1),
            learn_level: lm.learn_level.max(1),
        };
        let norm = normalize_move_key(&spec.name);
        if !norm.is_empty() {
            moves_by_norm_name.insert(norm, spec);
        }
    }
    for sp in species_by_dex.values() {
        for mv in &sp.moves {
            let norm = normalize_move_key(&mv.name);
            if !norm.is_empty() {
                moves_by_norm_name.entry(norm).or_insert_with(|| mv.clone());
            }
        }
    }

    let mut live_regions: Vec<String> = Vec::new();
    for r in patch.regions {
        if r.id.eq_ignore_ascii_case("castelo") {
            continue;
        }
        if !r.name.trim().is_empty()
            && !live_regions.iter().any(|x| x.eq_ignore_ascii_case(&r.name))
        {
            live_regions.push(r.name);
        }
    }
    for h in &live_hunts {
        if !h.region.trim().is_empty()
            && !live_regions
                .iter()
                .any(|x| x.eq_ignore_ascii_case(&h.region))
        {
            live_regions.push(h.region.clone());
        }
    }

    let species_updated = species_by_dex.len();
    let hunts_updated = live_hunts.len();
    let game_version = patch.game_version.clone();
    if let Ok(mut guard) = live_overlay_lock().write() {
        *guard = Some(Arc::new(LiveOverlay {
            combat,
            species_by_dex,
            moves_by_norm_name,
            regions: live_regions,
            hunts: live_hunts,
        }));
    }

    LiveBundleSyncSummary {
        game_version,
        species_updated,
        hunts_updated,
        combat_updated,
    }
}

fn normalize_move_key(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Resolve um golpe pelo nome ou ID (ex.: `"Hydro Pump"`, `"hydro-pump"`, `"Surf"`)
/// usando primeiro o catálogo vivo de 471 golpes do `pokeafk.io` e depois o catálogo embutido.
pub fn lookup_move_spec(name_or_id: &str) -> Option<MoveSpec> {
    let key = normalize_move_key(name_or_id);
    if key.is_empty() {
        return None;
    }
    if let Ok(guard) = live_overlay_lock().read() {
        if let Some(overlay) = guard.as_ref() {
            if let Some(mv) = overlay.moves_by_norm_name.get(&key) {
                return Some(mv.clone());
            }
        }
    }
    let ds = real_dataset();
    if let Some(mv) = ds.moves_by_norm_name.get(&key) {
        return Some(mv.clone());
    }
    for sp in &ds.species_with_legendaries {
        for mv in &sp.moves {
            if normalize_move_key(&mv.name) == key {
                return Some(mv.clone());
            }
        }
    }
    None
}

/// Lista ordenada dos nomes de todos os golpes de dano conhecidos (vivos + embutidos)
/// para autocompletar no editor de golpes da Central pokeAFK.
pub fn all_known_move_names() -> Vec<String> {
    let mut seen: HashMap<String, String> = HashMap::new();
    if let Ok(guard) = live_overlay_lock().read() {
        if let Some(overlay) = guard.as_ref() {
            for (k, mv) in &overlay.moves_by_norm_name {
                if mv.power > 1 {
                    seen.entry(k.clone()).or_insert_with(|| mv.name.clone());
                }
            }
        }
    }
    for (k, mv) in &real_dataset().moves_by_norm_name {
        if mv.power > 1 {
            seen.entry(k.clone()).or_insert_with(|| mv.name.clone());
        }
    }
    for sp in &real_dataset().species_with_legendaries {
        for mv in &sp.moves {
            if mv.power > 0 {
                let k = normalize_move_key(&mv.name);
                seen.entry(k).or_insert_with(|| mv.name.clone());
            }
        }
    }
    let mut out: Vec<String> = seen.into_values().collect();
    out.sort();
    out
}

/// Retorna todas as regiões ativas (vivas extraídas do `pokeafk.io` ou fallback embutido),
/// preservando a ordem canônica e garantindo que todas as regiões das hunts estejam listadas.
pub fn active_regions() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Ok(guard) = live_overlay_lock().read() {
        if let Some(overlay) = guard.as_ref() {
            for r in &overlay.regions {
                if !out.iter().any(|x| x.eq_ignore_ascii_case(r)) {
                    out.push(r.clone());
                }
            }
        }
    }
    if out.is_empty() {
        for r in &real_dataset().regions {
            if !out.iter().any(|x| x.eq_ignore_ascii_case(&r.name)) {
                out.push(r.name.clone());
            }
        }
    }
    for h in active_real_hunts() {
        if !h.region.trim().is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(&h.region)) {
            out.push(h.region);
        }
    }
    out
}

/// Retorna as caçadas vivas extraídas do bundle do `pokeafk.io` (ex.: 701 caçadas)
/// ou o catálogo embutido de `real_data.json` como fallback offline.
pub fn active_real_hunts() -> Vec<RealHuntDef> {
    if let Ok(guard) = live_overlay_lock().read() {
        if let Some(overlay) = guard.as_ref() {
            if !overlay.hunts.is_empty() {
                return overlay.hunts.clone();
            }
        }
    }
    real_dataset().hunts.clone()
}

pub fn live_combat_constants() -> LiveCombatConstants {
    if let Ok(guard) = live_overlay_lock().read() {
        if let Some(overlay) = guard.as_ref() {
            return overlay.combat.clone();
        }
    }
    LiveCombatConstants::from_bundled()
}

pub fn live_species_override(dex_id: u16) -> Option<SpeciesDef> {
    let guard = live_overlay_lock().read().ok()?;
    guard.as_ref()?.species_by_dex.get(&dex_id).cloned()
}

#[cfg(test)]
pub fn clear_live_bundle_overlay() {
    if let Ok(mut guard) = live_overlay_lock().write() {
        *guard = None;
    }
}

pub fn real_dataset() -> &'static RealPokeAfkDataset {
    REAL_DATASET.get_or_init(load_real_dataset)
}

pub fn all_species() -> &'static [SpeciesDef] {
    &real_dataset().species
}

pub fn all_species_including_legendaries() -> &'static [SpeciesDef] {
    &real_dataset().species_with_legendaries
}

pub fn all_real_hunts() -> &'static [RealHuntDef] {
    &real_dataset().hunts
}

pub fn find_species_by_dex(dex_id: u16) -> Option<&'static SpeciesDef> {
    let ds = real_dataset();
    ds.species_by_dex
        .get(&dex_id)
        .and_then(|&idx| ds.species.get(idx))
        .or_else(|| {
            ds.all_species_by_dex
                .get(&dex_id)
                .and_then(|&idx| ds.species_with_legendaries.get(idx))
        })
}

pub fn species_name_for_dex(dex_id: u16) -> String {
    if let Some(sp) = find_species_by_dex(dex_id) {
        return sp.name.clone();
    }
    format!("Pokémon #{dex_id}")
}

/// Busca espécie entre as 456 espécies liberadas (exclui lendários bloqueados por padrão).
pub fn find_species(name: &str) -> Option<&'static SpeciesDef> {
    let q = normalize_species_name(name);
    if q.is_empty() {
        return None;
    }
    let ds = real_dataset();
    if let Some(&idx) = ds.species_by_norm_name.get(&q) {
        return ds.species.get(idx);
    }
    ds.species
        .iter()
        .find(|s| normalize_species_name(&s.name).starts_with(&q))
}

/// Busca espécie incluindo lendários Gen 1–4 (usado quando o usuário habilita `mostrar lendários`).
pub fn find_species_any(name: &str) -> Option<&'static SpeciesDef> {
    let q = normalize_species_name(name);
    if q.is_empty() {
        return None;
    }
    let ds = real_dataset();
    if let Some(&idx) = ds.all_species_by_norm_name.get(&q) {
        return ds.species_with_legendaries.get(idx);
    }
    ds.species_with_legendaries
        .iter()
        .find(|s| normalize_species_name(&s.name).starts_with(&q))
}

fn normalize_species_name(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '♀' || *c == '♂')
        .map(|c| c.to_ascii_lowercase())
        .collect()
}
