//! Motor de Efetividade de 19 Tipos do pokeAFK e Tabela Completa de 25 Naturezas Pokémon.
//!
//! Suporta todos os 18 tipos clássicos + o 19º tipo oficial do pokeAFK (`Cristal` / `Crystal`),
//! com a matriz 19×19 exata do cliente do jogo, calculadora de defesa (tipo simples e duplo:
//! 4×, 2×, 1×, ½×, ¼× e Imune 0×), cobertura ofensiva e multiplicadores das 25 naturezas.

use serde::{Deserialize, Serialize};

pub const NUM_POKEMON_TYPES: usize = 19;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PokemonType {
    Normal = 0,
    Fire = 1,
    Water = 2,
    Grass = 3,
    Electric = 4,
    Ice = 5,
    Fighting = 6,
    Poison = 7,
    Ground = 8,
    Flying = 9,
    Psychic = 10,
    Bug = 11,
    Rock = 12,
    Ghost = 13,
    Dragon = 14,
    Dark = 15,
    Steel = 16,
    Fairy = 17,
    Crystal = 18,
}

pub const ALL_TYPES: [PokemonType; NUM_POKEMON_TYPES] = [
    PokemonType::Normal,
    PokemonType::Fire,
    PokemonType::Water,
    PokemonType::Grass,
    PokemonType::Electric,
    PokemonType::Ice,
    PokemonType::Fighting,
    PokemonType::Poison,
    PokemonType::Ground,
    PokemonType::Flying,
    PokemonType::Psychic,
    PokemonType::Bug,
    PokemonType::Rock,
    PokemonType::Ghost,
    PokemonType::Dragon,
    PokemonType::Dark,
    PokemonType::Steel,
    PokemonType::Fairy,
    PokemonType::Crystal,
];

impl PokemonType {
    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Fire => "fire",
            Self::Water => "water",
            Self::Grass => "grass",
            Self::Electric => "electric",
            Self::Ice => "ice",
            Self::Fighting => "fighting",
            Self::Poison => "poison",
            Self::Ground => "ground",
            Self::Flying => "flying",
            Self::Psychic => "psychic",
            Self::Bug => "bug",
            Self::Rock => "rock",
            Self::Ghost => "ghost",
            Self::Dragon => "dragon",
            Self::Dark => "dark",
            Self::Steel => "steel",
            Self::Fairy => "fairy",
            Self::Crystal => "crystal",
        }
    }

    pub const fn pt_name(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Fire => "Fogo",
            Self::Water => "Água",
            Self::Grass => "Planta",
            Self::Electric => "Elétrico",
            Self::Ice => "Gelo",
            Self::Fighting => "Lutador",
            Self::Poison => "Venenoso",
            Self::Ground => "Terra",
            Self::Flying => "Voador",
            Self::Psychic => "Psíquico",
            Self::Bug => "Inseto",
            Self::Rock => "Pedra",
            Self::Ghost => "Fantasma",
            Self::Dragon => "Dragão",
            Self::Dark => "Sombrio",
            Self::Steel => "Aço",
            Self::Fairy => "Fada",
            Self::Crystal => "Cristal",
        }
    }

    pub const fn en_name(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Fire => "Fire",
            Self::Water => "Water",
            Self::Grass => "Grass",
            Self::Electric => "Electric",
            Self::Ice => "Ice",
            Self::Fighting => "Fighting",
            Self::Poison => "Poison",
            Self::Ground => "Ground",
            Self::Flying => "Flying",
            Self::Psychic => "Psychic",
            Self::Bug => "Bug",
            Self::Rock => "Rock",
            Self::Ghost => "Ghost",
            Self::Dragon => "Dragon",
            Self::Dark => "Dark",
            Self::Steel => "Steel",
            Self::Fairy => "Fairy",
            Self::Crystal => "Crystal",
        }
    }

    pub const fn color_hex(self) -> &'static str {
        match self {
            Self::Normal => "#9ca3af",
            Self::Fire => "#f97316",
            Self::Water => "#3b82f6",
            Self::Grass => "#22c55e",
            Self::Electric => "#eab308",
            Self::Ice => "#38bdf8",
            Self::Fighting => "#dc2626",
            Self::Poison => "#a855f7",
            Self::Ground => "#ca8a04",
            Self::Flying => "#818cf8",
            Self::Psychic => "#ec4899",
            Self::Bug => "#84cc16",
            Self::Rock => "#a16207",
            Self::Ghost => "#7c3aed",
            Self::Dragon => "#4f46e5",
            Self::Dark => "#52525b",
            Self::Steel => "#64748b",
            Self::Fairy => "#f472b6",
            Self::Crystal => "#06b6d4",
        }
    }
}

/// Matriz completa 19×19 `[ataque][defesa]` extraída exatamente do cliente `pokeafk.io`.
/// Ordem: Normal, Fire, Water, Grass, Electric, Ice, Fighting, Poison, Ground,
/// Flying, Psychic, Bug, Rock, Ghost, Dragon, Dark, Steel, Fairy, Crystal.
const TYPE_CHART: [[f64; NUM_POKEMON_TYPES]; NUM_POKEMON_TYPES] = [
    // Normal
    [
        1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.5, 0.0, 1.0, 1.0, 0.5, 1.0,
        0.5,
    ],
    // Fire
    [
        1.0, 0.5, 0.5, 2.0, 1.0, 2.0, 1.0, 1.0, 1.0, 1.0, 1.0, 2.0, 0.5, 1.0, 0.5, 1.0, 2.0, 1.0,
        2.0,
    ],
    // Water
    [
        1.0, 2.0, 0.5, 0.5, 1.0, 1.0, 1.0, 1.0, 2.0, 1.0, 1.0, 1.0, 2.0, 1.0, 0.5, 1.0, 1.0, 1.0,
        0.5,
    ],
    // Grass
    [
        1.0, 0.5, 2.0, 0.5, 1.0, 1.0, 1.0, 0.5, 2.0, 0.5, 1.0, 0.5, 2.0, 1.0, 0.5, 1.0, 0.5, 1.0,
        2.0,
    ],
    // Electric
    [
        1.0, 1.0, 2.0, 0.5, 0.5, 1.0, 1.0, 1.0, 0.0, 2.0, 1.0, 1.0, 1.0, 1.0, 0.5, 1.0, 1.0, 1.0,
        0.0,
    ],
    // Ice
    [
        1.0, 0.5, 0.5, 2.0, 1.0, 0.5, 1.0, 1.0, 2.0, 2.0, 1.0, 1.0, 1.0, 1.0, 2.0, 1.0, 0.5, 1.0,
        0.5,
    ],
    // Fighting
    [
        2.0, 1.0, 1.0, 1.0, 1.0, 2.0, 1.0, 0.5, 1.0, 0.5, 0.5, 0.5, 2.0, 0.0, 1.0, 2.0, 2.0, 0.5,
        2.0,
    ],
    // Poison
    [
        1.0, 1.0, 1.0, 2.0, 1.0, 1.0, 1.0, 0.5, 0.5, 1.0, 1.0, 1.0, 0.5, 0.5, 1.0, 1.0, 0.0, 2.0,
        2.0,
    ],
    // Ground
    [
        1.0, 2.0, 1.0, 0.5, 2.0, 1.0, 1.0, 2.0, 1.0, 0.0, 1.0, 0.5, 2.0, 1.0, 1.0, 1.0, 2.0, 1.0,
        2.0,
    ],
    // Flying
    [
        1.0, 1.0, 1.0, 2.0, 0.5, 1.0, 2.0, 1.0, 1.0, 1.0, 1.0, 2.0, 0.5, 1.0, 1.0, 1.0, 0.5, 1.0,
        0.5,
    ],
    // Psychic
    [
        1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 2.0, 2.0, 1.0, 1.0, 0.5, 1.0, 1.0, 1.0, 1.0, 0.0, 0.5, 1.0,
        0.5,
    ],
    // Bug
    [
        1.0, 0.5, 1.0, 2.0, 1.0, 1.0, 0.5, 0.5, 1.0, 0.5, 2.0, 1.0, 1.0, 0.5, 1.0, 2.0, 0.5, 0.5,
        1.0,
    ],
    // Rock
    [
        1.0, 2.0, 1.0, 1.0, 1.0, 2.0, 0.5, 1.0, 0.5, 2.0, 1.0, 2.0, 1.0, 1.0, 1.0, 1.0, 0.5, 1.0,
        0.5,
    ],
    // Ghost
    [
        0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 2.0, 1.0, 1.0, 2.0, 1.0, 0.5, 0.5, 1.0,
        1.0,
    ],
    // Dragon
    [
        1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 2.0, 1.0, 0.5, 0.0,
        0.5,
    ],
    // Dark
    [
        1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.5, 1.0, 1.0, 1.0, 2.0, 1.0, 1.0, 2.0, 1.0, 0.5, 0.5, 0.5,
        1.0,
    ],
    // Steel
    [
        1.0, 0.5, 0.5, 1.0, 0.5, 2.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 2.0, 1.0, 1.0, 1.0, 0.5, 2.0,
        2.0,
    ],
    // Fairy
    [
        1.0, 0.5, 1.0, 1.0, 1.0, 1.0, 2.0, 0.5, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 2.0, 2.0, 0.5, 1.0,
        1.0,
    ],
    // Crystal (Cristal): ataques do tipo Cristal são neutros (1×) contra todos os 19 tipos
    [
        1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0,
        1.0,
    ],
];

pub fn all_types() -> &'static [PokemonType] {
    &ALL_TYPES
}

pub fn parse_type(raw: &str) -> Option<PokemonType> {
    let norm = normalize_ascii_lower(raw);
    match norm.as_str() {
        "normal" => Some(PokemonType::Normal),
        "fire" | "fogo" => Some(PokemonType::Fire),
        "water" | "agua" => Some(PokemonType::Water),
        "grass" | "planta" | "grama" => Some(PokemonType::Grass),
        "electric" | "eletrico" => Some(PokemonType::Electric),
        "ice" | "gelo" => Some(PokemonType::Ice),
        "fighting" | "lutador" => Some(PokemonType::Fighting),
        "poison" | "venenoso" | "veneno" => Some(PokemonType::Poison),
        "ground" | "terra" | "terrestre" | "solo" => Some(PokemonType::Ground),
        "flying" | "voador" => Some(PokemonType::Flying),
        "psychic" | "psiquico" => Some(PokemonType::Psychic),
        "bug" | "inseto" => Some(PokemonType::Bug),
        "rock" | "pedra" | "rocha" => Some(PokemonType::Rock),
        "ghost" | "fantasma" => Some(PokemonType::Ghost),
        "dragon" | "dragao" => Some(PokemonType::Dragon),
        "dark" | "sombrio" | "noturno" => Some(PokemonType::Dark),
        "steel" | "aco" | "metal" => Some(PokemonType::Steel),
        "fairy" | "fada" => Some(PokemonType::Fairy),
        "crystal" | "cristal" => Some(PokemonType::Crystal),
        _ => None,
    }
}

pub fn type_effectiveness(attack: PokemonType, defend: PokemonType) -> f64 {
    TYPE_CHART[attack.index()][defend.index()]
}

pub fn dual_type_effectiveness(
    attack: PokemonType,
    defend_primary: PokemonType,
    defend_secondary: Option<PokemonType>,
) -> f64 {
    let first = type_effectiveness(attack, defend_primary);
    match defend_secondary {
        Some(second) if second != defend_primary => first * type_effectiveness(attack, second),
        _ => first,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TypeBadge {
    pub id: String,
    pub pt_name: String,
    pub en_name: String,
    pub color: String,
    pub multiplier: f64,
}

impl TypeBadge {
    pub fn from_type(t: PokemonType, multiplier: f64) -> Self {
        Self {
            id: t.id().to_string(),
            pt_name: t.pt_name().to_string(),
            en_name: t.en_name().to_string(),
            color: t.color_hex().to_string(),
            multiplier,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DefenseMatchups {
    pub primary: TypeBadge,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secondary: Option<TypeBadge>,
    pub quad_weak: Vec<TypeBadge>,
    pub double_weak: Vec<TypeBadge>,
    pub neutral: Vec<TypeBadge>,
    pub half_resist: Vec<TypeBadge>,
    pub quarter_resist: Vec<TypeBadge>,
    pub immune: Vec<TypeBadge>,
}

pub fn defense_matchups(primary: PokemonType, secondary: Option<PokemonType>) -> DefenseMatchups {
    let clean_secondary = secondary.filter(|&s| s != primary);
    let mut quad_weak = Vec::new();
    let mut double_weak = Vec::new();
    let mut neutral = Vec::new();
    let mut half_resist = Vec::new();
    let mut quarter_resist = Vec::new();
    let mut immune = Vec::new();

    for &atk in &ALL_TYPES {
        let mult = dual_type_effectiveness(atk, primary, clean_secondary);
        let badge = TypeBadge::from_type(atk, mult);
        if mult == 0.0 {
            immune.push(badge);
        } else if (mult - 4.0).abs() < 0.001 {
            quad_weak.push(badge);
        } else if (mult - 2.0).abs() < 0.001 {
            double_weak.push(badge);
        } else if (mult - 0.5).abs() < 0.001 {
            half_resist.push(badge);
        } else if (mult - 0.25).abs() < 0.001 {
            quarter_resist.push(badge);
        } else {
            neutral.push(badge);
        }
    }

    DefenseMatchups {
        primary: TypeBadge::from_type(primary, 1.0),
        secondary: clean_secondary.map(|t| TypeBadge::from_type(t, 1.0)),
        quad_weak,
        double_weak,
        neutral,
        half_resist,
        quarter_resist,
        immune,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AttackMatchups {
    pub attack_type: TypeBadge,
    pub super_effective: Vec<TypeBadge>,
    pub neutral: Vec<TypeBadge>,
    pub not_very_effective: Vec<TypeBadge>,
    pub no_effect: Vec<TypeBadge>,
}

pub fn attack_matchups(move_type: PokemonType) -> AttackMatchups {
    let mut super_effective = Vec::new();
    let mut neutral = Vec::new();
    let mut not_very_effective = Vec::new();
    let mut no_effect = Vec::new();

    for &def in &ALL_TYPES {
        let mult = type_effectiveness(move_type, def);
        let badge = TypeBadge::from_type(def, mult);
        if mult == 0.0 {
            no_effect.push(badge);
        } else if (mult - 2.0).abs() < 0.001 {
            super_effective.push(badge);
        } else if (mult - 0.5).abs() < 0.001 {
            not_very_effective.push(badge);
        } else {
            neutral.push(badge);
        }
    }

    AttackMatchups {
        attack_type: TypeBadge::from_type(move_type, 1.0),
        super_effective,
        neutral,
        not_very_effective,
        no_effect,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TypeMatrixPayload {
    pub types: Vec<TypeBadge>,
    pub matrix: Vec<Vec<f64>>,
}

pub fn full_type_matrix() -> TypeMatrixPayload {
    let types = ALL_TYPES
        .iter()
        .map(|&t| TypeBadge::from_type(t, 1.0))
        .collect();
    let matrix = TYPE_CHART.iter().map(|row| row.to_vec()).collect();
    TypeMatrixPayload { types, matrix }
}

// ---------------------------------------------------------------------------
// 25 Naturezas Pokémon

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatKind {
    Hp,
    Atk,
    Def,
    SpA,
    SpD,
    Spe,
}

impl StatKind {
    pub const fn pt_label(self) -> &'static str {
        match self {
            Self::Hp => "HP",
            Self::Atk => "Ataque",
            Self::Def => "Defesa",
            Self::SpA => "Atq. Esp.",
            Self::SpD => "Def. Esp.",
            Self::Spe => "Velocidade",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct NatureInfo {
    pub name_en: &'static str,
    pub name_pt: &'static str,
    pub increased: Option<StatKind>,
    pub decreased: Option<StatKind>,
    pub is_neutral: bool,
}

pub const ALL_NATURES: [NatureInfo; 25] = [
    NatureInfo {
        name_en: "Hardy",
        name_pt: "Forte (Hardy)",
        increased: None,
        decreased: None,
        is_neutral: true,
    },
    NatureInfo {
        name_en: "Lonely",
        name_pt: "Solitária (Lonely)",
        increased: Some(StatKind::Atk),
        decreased: Some(StatKind::Def),
        is_neutral: false,
    },
    NatureInfo {
        name_en: "Brave",
        name_pt: "Corajosa (Brave)",
        increased: Some(StatKind::Atk),
        decreased: Some(StatKind::Spe),
        is_neutral: false,
    },
    NatureInfo {
        name_en: "Adamant",
        name_pt: "Firme (Adamant)",
        increased: Some(StatKind::Atk),
        decreased: Some(StatKind::SpA),
        is_neutral: false,
    },
    NatureInfo {
        name_en: "Naughty",
        name_pt: "Travessa (Naughty)",
        increased: Some(StatKind::Atk),
        decreased: Some(StatKind::SpD),
        is_neutral: false,
    },
    NatureInfo {
        name_en: "Bold",
        name_pt: "Ousada (Bold)",
        increased: Some(StatKind::Def),
        decreased: Some(StatKind::Atk),
        is_neutral: false,
    },
    NatureInfo {
        name_en: "Docile",
        name_pt: "Dócil (Docile)",
        increased: None,
        decreased: None,
        is_neutral: true,
    },
    NatureInfo {
        name_en: "Relaxed",
        name_pt: "Relaxada (Relaxed)",
        increased: Some(StatKind::Def),
        decreased: Some(StatKind::Spe),
        is_neutral: false,
    },
    NatureInfo {
        name_en: "Impish",
        name_pt: "Agitada (Impish)",
        increased: Some(StatKind::Def),
        decreased: Some(StatKind::SpA),
        is_neutral: false,
    },
    NatureInfo {
        name_en: "Lax",
        name_pt: "Negligente (Lax)",
        increased: Some(StatKind::Def),
        decreased: Some(StatKind::SpD),
        is_neutral: false,
    },
    NatureInfo {
        name_en: "Timid",
        name_pt: "Tímida (Timid)",
        increased: Some(StatKind::Spe),
        decreased: Some(StatKind::Atk),
        is_neutral: false,
    },
    NatureInfo {
        name_en: "Hasty",
        name_pt: "Apressada (Hasty)",
        increased: Some(StatKind::Spe),
        decreased: Some(StatKind::Def),
        is_neutral: false,
    },
    NatureInfo {
        name_en: "Serious",
        name_pt: "Séria (Serious)",
        increased: None,
        decreased: None,
        is_neutral: true,
    },
    NatureInfo {
        name_en: "Jolly",
        name_pt: "Alegre (Jolly)",
        increased: Some(StatKind::Spe),
        decreased: Some(StatKind::SpA),
        is_neutral: false,
    },
    NatureInfo {
        name_en: "Naive",
        name_pt: "Ingênua (Naive)",
        increased: Some(StatKind::Spe),
        decreased: Some(StatKind::SpD),
        is_neutral: false,
    },
    NatureInfo {
        name_en: "Modest",
        name_pt: "Modesta (Modest)",
        increased: Some(StatKind::SpA),
        decreased: Some(StatKind::Atk),
        is_neutral: false,
    },
    NatureInfo {
        name_en: "Mild",
        name_pt: "Suave (Mild)",
        increased: Some(StatKind::SpA),
        decreased: Some(StatKind::Def),
        is_neutral: false,
    },
    NatureInfo {
        name_en: "Quiet",
        name_pt: "Quieta (Quiet)",
        increased: Some(StatKind::SpA),
        decreased: Some(StatKind::Spe),
        is_neutral: false,
    },
    NatureInfo {
        name_en: "Bashful",
        name_pt: "Acanhada (Bashful)",
        increased: None,
        decreased: None,
        is_neutral: true,
    },
    NatureInfo {
        name_en: "Rash",
        name_pt: "Imprudente (Rash)",
        increased: Some(StatKind::SpA),
        decreased: Some(StatKind::SpD),
        is_neutral: false,
    },
    NatureInfo {
        name_en: "Calm",
        name_pt: "Calma (Calm)",
        increased: Some(StatKind::SpD),
        decreased: Some(StatKind::Atk),
        is_neutral: false,
    },
    NatureInfo {
        name_en: "Gentle",
        name_pt: "Gentil (Gentle)",
        increased: Some(StatKind::SpD),
        decreased: Some(StatKind::Def),
        is_neutral: false,
    },
    NatureInfo {
        name_en: "Sassy",
        name_pt: "Atrevida (Sassy)",
        increased: Some(StatKind::SpD),
        decreased: Some(StatKind::Spe),
        is_neutral: false,
    },
    NatureInfo {
        name_en: "Careful",
        name_pt: "Cuidadosa (Careful)",
        increased: Some(StatKind::SpD),
        decreased: Some(StatKind::SpA),
        is_neutral: false,
    },
    NatureInfo {
        name_en: "Quirky",
        name_pt: "Peculiar (Quirky)",
        increased: None,
        decreased: None,
        is_neutral: true,
    },
];

pub fn all_natures() -> &'static [NatureInfo] {
    &ALL_NATURES
}

pub fn find_nature(raw: &str) -> Option<&'static NatureInfo> {
    let norm = normalize_ascii_lower(raw);
    if norm.is_empty() {
        return None;
    }
    ALL_NATURES.iter().find(|n| {
        let en = n.name_en.to_ascii_lowercase();
        let pt_head = n
            .name_pt
            .split('(')
            .next()
            .map(normalize_ascii_lower)
            .unwrap_or_default();
        norm == en || norm == pt_head || norm.contains(&en)
    })
}

pub fn nature_multiplier(nature: Option<&str>, stat: StatKind) -> f64 {
    if stat == StatKind::Hp {
        return 1.0;
    }
    let Some(info) = nature.and_then(find_nature) else {
        return 1.0;
    };
    if info.increased == Some(stat) {
        1.1
    } else if info.decreased == Some(stat) {
        0.9
    } else {
        1.0
    }
}

fn normalize_ascii_lower(raw: &str) -> String {
    raw.trim()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'Á' | 'À' | 'Â' | 'Ã' => 'a',
            'é' | 'è' | 'ê' | 'É' | 'È' | 'Ê' => 'e',
            'í' | 'ì' | 'î' | 'Í' | 'Ì' | 'Î' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'Ó' | 'Ò' | 'Ô' | 'Õ' => 'o',
            'ú' | 'ù' | 'û' | 'Ú' | 'Ù' | 'Û' => 'u',
            'ç' | 'Ç' => 'c',
            other => other.to_ascii_lowercase(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn includes_all_19_types_with_crystal_and_pt_en_parsing() {
        assert_eq!(all_types().len(), 19);
        assert!(all_types().contains(&PokemonType::Crystal));
        assert_eq!(parse_type("Cristal"), Some(PokemonType::Crystal));
        assert_eq!(parse_type("crystal"), Some(PokemonType::Crystal));
        assert_eq!(parse_type("Água"), Some(PokemonType::Water));
        assert_eq!(parse_type("Elétrico"), Some(PokemonType::Electric));
        assert_eq!(parse_type("Dragão"), Some(PokemonType::Dragon));
        assert_eq!(parse_type("Aço"), Some(PokemonType::Steel));
        assert_eq!(parse_type("desconhecido"), None);

        let matrix = full_type_matrix();
        assert_eq!(matrix.types.len(), 19);
        assert_eq!(matrix.matrix.len(), 19);
        assert!(matrix.matrix.iter().all(|row| row.len() == 19));

        // Cristal no pokeafk.io: Elétrico é imune (0×), Fogo/Planta/Lutador/Venenoso/Terra/Aço dão 2×,
        // Normal/Água/Gelo/Voador/Psíquico/Pedra/Dragão dão 0.5×, e Cristal atacando é neutro (1×).
        assert_eq!(
            type_effectiveness(PokemonType::Electric, PokemonType::Crystal),
            0.0
        );
        assert_eq!(
            type_effectiveness(PokemonType::Fire, PokemonType::Crystal),
            2.0
        );
        assert_eq!(
            type_effectiveness(PokemonType::Water, PokemonType::Crystal),
            0.5
        );
        for &def in all_types() {
            assert_eq!(type_effectiveness(PokemonType::Crystal, def), 1.0);
        }
    }

    #[test]
    fn dual_type_defense_covers_4x_2x_1x_half_quarter_and_0x() {
        // Charizard (Fire/Flying): Rock 4×, Water 2×, Normal 1×, Fire ½×, Grass ¼×, Ground 0×
        assert_eq!(
            dual_type_effectiveness(
                PokemonType::Rock,
                PokemonType::Fire,
                Some(PokemonType::Flying)
            ),
            4.0
        );
        assert_eq!(
            dual_type_effectiveness(
                PokemonType::Water,
                PokemonType::Fire,
                Some(PokemonType::Flying)
            ),
            2.0
        );
        assert_eq!(
            dual_type_effectiveness(
                PokemonType::Normal,
                PokemonType::Fire,
                Some(PokemonType::Flying)
            ),
            1.0
        );
        assert_eq!(
            dual_type_effectiveness(
                PokemonType::Fire,
                PokemonType::Fire,
                Some(PokemonType::Flying)
            ),
            0.5
        );
        assert_eq!(
            dual_type_effectiveness(
                PokemonType::Grass,
                PokemonType::Fire,
                Some(PokemonType::Flying)
            ),
            0.25
        );
        assert_eq!(
            dual_type_effectiveness(
                PokemonType::Ground,
                PokemonType::Fire,
                Some(PokemonType::Flying)
            ),
            0.0
        );

        let charizard_def = defense_matchups(PokemonType::Fire, Some(PokemonType::Flying));
        assert!(charizard_def.quad_weak.iter().any(|b| b.id == "rock"));
        assert!(charizard_def.quarter_resist.iter().any(|b| b.id == "grass"));
        assert!(charizard_def.immune.iter().any(|b| b.id == "ground"));

        // Magcargo (Fire/Rock) vs Water = 4×
        assert_eq!(
            dual_type_effectiveness(
                PokemonType::Water,
                PokemonType::Fire,
                Some(PokemonType::Rock)
            ),
            4.0
        );

        // Gengar (Ghost/Poison) vs Normal = 0× e Fighting = 0×
        assert_eq!(
            dual_type_effectiveness(
                PokemonType::Normal,
                PokemonType::Ghost,
                Some(PokemonType::Poison)
            ),
            0.0
        );
        assert_eq!(
            dual_type_effectiveness(
                PokemonType::Fighting,
                PokemonType::Ghost,
                Some(PokemonType::Poison)
            ),
            0.0
        );
    }

    #[test]
    fn verifies_all_25_natures_and_stat_multipliers() {
        let natures = all_natures();
        assert_eq!(natures.len(), 25);

        let neutral_count = natures.iter().filter(|n| n.is_neutral).count();
        assert_eq!(neutral_count, 5);

        let mut pairs = HashSet::new();
        for n in natures {
            if n.is_neutral {
                assert_eq!(n.increased, None);
                assert_eq!(n.decreased, None);
            } else {
                let inc = n.increased.expect("natureza não neutra deve ter +stat");
                let dec = n.decreased.expect("natureza não neutra deve ter -stat");
                assert_ne!(inc, dec);
                assert_ne!(inc, StatKind::Hp);
                assert_ne!(dec, StatKind::Hp);
                assert!(pairs.insert((inc, dec)), "par duplicado em {}", n.name_en);
            }
        }
        assert_eq!(pairs.len(), 20);

        // Modest (+SpA, -Atk) e Adamant (+Atk, -SpA), lookup PT/EN
        assert_eq!(nature_multiplier(Some("Modest"), StatKind::SpA), 1.1);
        assert_eq!(nature_multiplier(Some("Modest"), StatKind::Atk), 0.9);
        assert_eq!(nature_multiplier(Some("Modest"), StatKind::Hp), 1.0);
        assert_eq!(nature_multiplier(Some("Modesta"), StatKind::SpA), 1.1);
        assert_eq!(nature_multiplier(Some("Adamant"), StatKind::Atk), 1.1);
        assert_eq!(nature_multiplier(Some("Adamant"), StatKind::SpA), 0.9);
        assert_eq!(nature_multiplier(Some("Hardy"), StatKind::Atk), 1.0);
        assert_eq!(nature_multiplier(None, StatKind::Spe), 1.0);
    }
}
