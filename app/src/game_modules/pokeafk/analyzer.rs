//! Motor de Farm XP, importador do Analisador (`H → COPIAR`) e rastreador automático
//! de sessões ao vivo ("Caçando agora" ≥ 5 min → promovido para coluna Medido).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::models::{
    CurrentHuntSnapshot, FarmSession, FarmSessionSource, MIN_MEASURED_SESSION_MINUTES,
};

/// Duração mínima contínua (em segundos) para promover automaticamente uma sessão
/// "Caçando agora" para o histórico persistido (`pokeafk_farm_sessions`) e coluna Medido.
pub const AUTO_PROMOTE_MIN_SECS: i64 = 300;
const AUTO_REFLUSH_INTERVAL_SECS: i64 = 60;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParsedAnalyzerReport {
    pub hunt_name: String,
    pub active_minutes: f64,
    pub idle_minutes: f64,
    pub kills: u64,
    pub faints: u64,
    pub total_xp: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pokemon_xp: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pokemon_build: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reported_xp_per_hour: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pokedollars: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes_summary: Option<String>,
    pub raw_excerpt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FarmMetrics {
    pub active_minutes: f64,
    pub idle_minutes: f64,
    pub total_minutes: f64,
    pub kills: u64,
    pub faints: u64,
    pub total_xp: f64,
    pub xp_per_hour_active: f64,
    pub xp_per_hour_real: f64,
    pub kills_per_hour_active: f64,
    pub kills_per_hour_real: f64,
    pub faints_per_hour: f64,
    pub idle_loss_pct: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_xp_per_hour: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub real_vs_model_pct: Option<f64>,
    pub primary_loss_source: String,
    pub diagnosis: String,
}

/// Calcula métricas completas de Farm XP (XP/h ativo, XP/h real incluindo tempo parado,
/// perda por tempo parado, comparativo Real vs Modelo e diagnóstico claro em pt-BR).
pub fn compute_farm_metrics(
    active_minutes: f64,
    idle_minutes: f64,
    kills: u64,
    faints: u64,
    total_xp: f64,
    model_xp_per_hour: Option<f64>,
) -> FarmMetrics {
    let active = active_minutes.max(0.0);
    let idle = idle_minutes.max(0.0);
    let total_minutes = active + idle;
    let clean_xp = total_xp.max(0.0);

    let xp_per_hour_active = if active > 0.0 {
        clean_xp / (active / 60.0)
    } else {
        0.0
    };
    let xp_per_hour_real = if total_minutes > 0.0 {
        clean_xp / (total_minutes / 60.0)
    } else {
        0.0
    };
    let kills_per_hour_active = if active > 0.0 {
        kills as f64 / (active / 60.0)
    } else {
        0.0
    };
    let kills_per_hour_real = if total_minutes > 0.0 {
        kills as f64 / (total_minutes / 60.0)
    } else {
        0.0
    };
    let faints_per_hour = if total_minutes > 0.0 {
        faints as f64 / (total_minutes / 60.0)
    } else {
        0.0
    };
    let idle_loss_pct = if total_minutes > 0.0 {
        (idle / total_minutes) * 100.0
    } else {
        0.0
    };

    let clean_model = model_xp_per_hour.filter(|v| v.is_finite() && *v > 0.0);
    let real_vs_model_pct = clean_model.map(|m| (xp_per_hour_real / m) * 100.0);

    let (primary_loss_source, diagnosis) = build_diagnosis(
        idle_loss_pct,
        faints,
        faints_per_hour,
        xp_per_hour_active,
        xp_per_hour_real,
        clean_model,
        real_vs_model_pct,
    );

    FarmMetrics {
        active_minutes: round2(active),
        idle_minutes: round2(idle),
        total_minutes: round2(total_minutes),
        kills,
        faints,
        total_xp: clean_xp.round(),
        xp_per_hour_active: xp_per_hour_active.round(),
        xp_per_hour_real: xp_per_hour_real.round(),
        kills_per_hour_active: round1(kills_per_hour_active),
        kills_per_hour_real: round1(kills_per_hour_real),
        faints_per_hour: round2(faints_per_hour),
        idle_loss_pct: round1(idle_loss_pct),
        model_xp_per_hour: clean_model.map(|m| m.round()),
        real_vs_model_pct: real_vs_model_pct.map(round1),
        primary_loss_source,
        diagnosis,
    }
}

fn build_diagnosis(
    idle_loss_pct: f64,
    faints: u64,
    faints_per_hour: f64,
    xp_active: f64,
    xp_real: f64,
    model_xp: Option<f64>,
    real_vs_model_pct: Option<f64>,
) -> (String, String) {
    if idle_loss_pct >= 15.0 {
        let model_note = match real_vs_model_pct {
            Some(pct) => format!(" O rendimento real ficou em {pct:.1}% do modelo."),
            None => String::new(),
        };
        return (
            "tempo_parado".to_string(),
            format!(
                "Principal perda no tempo parado ({idle_loss_pct:.1}% da sessão ociosa): o XP/h caiu de {} (ativo) para {} (real).{model_note}",
                format_compact(xp_active),
                format_compact(xp_real),
            ),
        );
    }

    if faints > 0 && faints_per_hour >= 1.5 {
        return (
            "desmaios".to_string(),
            format!(
                "Desmaios frequentes ({faints} na sessão, {faints_per_hour:.1}/h) estão reduzindo o XP/h real e quebrando o ritmo da caçada. Considere subir nível, melhorar defesa ou trocar para uma hunt segura (risco ≤ 25%)."
            ),
        );
    }

    if let (Some(model), Some(pct)) = (model_xp, real_vs_model_pct) {
        if pct < 85.0 {
            let gap = 100.0 - pct;
            let active_vs_model = if model > 0.0 {
                (xp_active / model) * 100.0
            } else {
                100.0
            };
            if active_vs_model >= 92.0 && idle_loss_pct > 5.0 {
                return (
                    "tempo_parado".to_string(),
                    format!(
                        "O ritmo ativo ({active_vs_model:.1}% do modelo) está bom, mas o tempo parado ({idle_loss_pct:.1}%) derrubou o XP/h real em {gap:.1}%."
                    ),
                );
            }
            return (
                "ritmo_abate".to_string(),
                format!(
                    "XP/h real está {gap:.1}% abaixo do modelo ({pct:.1}%): a perda vem principalmente do ritmo de abate/recarga de golpes, latência ou cura entre batalhas."
                ),
            );
        }
        return (
            "eficiente".to_string(),
            format!(
                "Sessão eficiente: XP/h real em {pct:.1}% do modelo com apenas {idle_loss_pct:.1}% de tempo parado."
            ),
        );
    }

    if faints > 0 {
        return (
            "desmaios".to_string(),
            format!(
                "Sessão com {faints} desmaio(s) ({faints_per_hour:.1}/h) e {idle_loss_pct:.1}% de tempo parado. Acompanhe o risco da hunt para evitar quedas."
            ),
        );
    }

    (
        "eficiente".to_string(),
        format!(
            "Ritmo consistente ({} XP/h real) com {idle_loss_pct:.1}% de tempo parado e zero desmaios.",
            format_compact(xp_real),
        ),
    )
}

/// Faz o parse resiliente do texto copiado pelo Analisador do pokeAFK (`H → COPIAR`),
/// suportando o formato oficial completo (`Sessão de caça — ...`, `Tempo: HH:MM:SS (Xh Ymin fora do jogo)`,
/// `XP treinador`, `XP Pokémon`, `Pokémon observado`, `Abates · Capturas`, `Reviver`, `Saldo estimado` e
/// `Boosts da sessão`), além de formatos curtos em pt-BR e EN.
pub fn parse_analyzer_text(raw: &str) -> Result<ParsedAnalyzerReport, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Cole o texto copiado do Analisador (H → COPIAR) antes de importar.".into());
    }

    let mut hunt_name: Option<String> = None;
    let mut active_minutes: Option<f64> = None;
    let mut total_minutes: Option<f64> = None;
    let mut idle_minutes: Option<f64> = None;
    let mut kills: Option<u64> = None;
    let mut faints: Option<u64> = None;
    let mut revives_fallback: Option<u64> = None;
    let mut total_xp: Option<f64> = None;
    let mut pokemon_xp: Option<f64> = None;
    let mut pokemon_build: Option<String> = None;
    let mut pokemon_name_hint: Option<String> = None;
    let mut xp_per_hour: Option<f64> = None;
    let mut pokedollars: Option<u64> = None;
    let mut in_boosts_section = false;
    let mut active_boosts: Vec<String> = Vec::new();

    for raw_line in trimmed.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let line_norm = normalize_label(line);

        if line_norm.starts_with("boosts da sessao") || line_norm.starts_with("session boosts") {
            in_boosts_section = true;
            continue;
        }
        if in_boosts_section {
            if let Some((boost_lbl, boost_val)) = split_label_value(line) {
                let b_norm = normalize_label(boost_lbl);
                if !b_norm.starts_with("total dos boosts") && !boost_val.trim().is_empty() {
                    active_boosts.push(boost_lbl.trim().to_string());
                }
            }
            continue;
        }

        // Permite linhas com múltiplos campos separados por '|', '•' ou '·' (quando há novo rótulo ':')
        for segment in split_segments(line) {
            let seg = segment.trim();
            if seg.is_empty() {
                continue;
            }
            let (label_raw, value_raw) = match split_label_value(seg) {
                Some(pair) => pair,
                None => {
                    // Linha de título: "Sessão de caça — Machamp · Mt. Ember" ou "Analisador - Magcargo"
                    if hunt_name.is_none() {
                        if let Some(candidate) = extract_title_hunt_name(seg) {
                            hunt_name = Some(candidate);
                        }
                    }
                    continue;
                }
            };
            let label = normalize_label(label_raw);
            let val = value_raw.trim();
            if val.is_empty() {
                continue;
            }

            // Ignora linhas auxiliares que contêm "xp", "tempo", "capturas", etc. sem ser a métrica principal
            if label.starts_with("proximo nivel")
                || label.starts_with("next level")
                || label.starts_with("exp. share")
                || label.starts_with("exp share")
                || label.starts_with("shinies vistos")
                || label.starts_with("poke balls")
                || label.starts_with("pokeballs")
                || label.starts_with("pocoes")
                || label.starts_with("outras curas")
                || label.starts_with("custo de reposicao")
                || label.starts_with("capturas")
                || label.starts_with("boost")
                || label.starts_with("buff")
                || label.starts_with("total dos boosts")
            {
                continue;
            }

            if label.starts_with("saldo estimado") {
                if let Some(n) = parse_scaled_number(val) {
                    pokedollars = Some(n.max(0.0).round() as u64);
                }
                continue;
            }

            if label.starts_with("pokemon observado") || label.starts_with("observed pokemon") {
                pokemon_build = Some(val.to_string());
                continue;
            }

            if label.starts_with("xp pokemon") || label.starts_with("pokemon xp") {
                if let Some(n) = parse_scaled_number(val) {
                    pokemon_xp = Some(n);
                }
                if pokemon_name_hint.is_none() {
                    if let (Some(l), Some(r)) = (label_raw.find('('), label_raw.find(')')) {
                        if r > l + 1 {
                            let sp = label_raw[l + 1..r].trim();
                            if !sp.is_empty() {
                                pokemon_name_hint = Some(sp.to_string());
                            }
                        }
                    }
                }
                continue;
            }

            if label.starts_with("xp treinador") || label.starts_with("trainer xp") {
                if let Some(n) = parse_scaled_number(val) {
                    total_xp = Some(n);
                }
                if xp_per_hour.is_none() {
                    if let Some(rate) = extract_paren_rate_per_hour(val) {
                        xp_per_hour = Some(rate);
                    }
                }
                continue;
            }

            if matches_any(
                &label,
                &[
                    "hunt", "local", "mapa", "map", "zona", "zone", "area", "cacada", "location",
                    "spot", "rota", "route",
                ],
            ) {
                if hunt_name.is_none() {
                    hunt_name = Some(val.trim_matches(|c| c == '"' || c == '\'').to_string());
                }
                continue;
            }

            if matches_any(
                &label,
                &[
                    "xp/h",
                    "xp / h",
                    "exp/h",
                    "exp / h",
                    "xp por hora",
                    "xp per hour",
                    "taxa de xp",
                    "xp rate",
                ],
            ) {
                if let Some(n) = parse_scaled_number(val) {
                    xp_per_hour = Some(n);
                }
                continue;
            }

            if matches_any(
                &label,
                &[
                    "tempo parado",
                    "parado",
                    "idle",
                    "tempo ocioso",
                    "ocioso",
                    "pausado",
                    "paused",
                    "afk",
                    "downtime",
                    "fora do jogo",
                ],
            ) {
                if let Some(mins) = parse_duration_minutes(val) {
                    idle_minutes = Some(mins);
                }
                continue;
            }

            if matches_any(
                &label,
                &[
                    "tempo ativo",
                    "cacando",
                    "tempo cacando",
                    "active time",
                    "active",
                    "hunting time",
                    "hunting",
                ],
            ) {
                if let Some(mins) = parse_duration_minutes(val) {
                    active_minutes = Some(mins);
                }
                continue;
            }

            if matches_any(
                &label,
                &[
                    "tempo total",
                    "duracao",
                    "duration",
                    "tempo",
                    "time",
                    "sessao",
                    "session",
                ],
            ) {
                // Formato oficial pokeAFK: "Tempo: 290:50:03 (67h 13min fora do jogo)"
                // O primeiro bloco é o tempo caçando (ativo), e o parêntese traz o tempo fora do jogo (idle).
                if let Some((before_paren, inside_paren)) = split_parenthetical(val) {
                    let inside_norm = normalize_label(inside_paren);
                    let paren_is_idle = inside_norm.contains("fora do jogo")
                        || inside_norm.contains("parado")
                        || inside_norm.contains("idle")
                        || inside_norm.contains("offline")
                        || inside_norm.contains("ocioso");
                    if let Some(primary_mins) = parse_duration_minutes(before_paren) {
                        if paren_is_idle {
                            active_minutes = Some(primary_mins);
                            if let Some(idle_m) = parse_duration_minutes(inside_paren) {
                                idle_minutes = Some(idle_m);
                            }
                        } else {
                            total_minutes = Some(primary_mins);
                        }
                    }
                } else if let Some(mins) = parse_duration_minutes(val) {
                    total_minutes = Some(mins);
                }
                continue;
            }

            if matches_any(
                &label,
                &[
                    "abates",
                    "abate",
                    "kills",
                    "kill",
                    "derrotados",
                    "defeated",
                    "inimigos",
                    "batalhas",
                    "battles",
                ],
            ) && !label.contains("/h")
            {
                if let Some(n) = parse_scaled_number(val) {
                    kills = Some(n.max(0.0).round() as u64);
                }
                continue;
            }

            if matches_any(
                &label,
                &[
                    "desmaios", "desmaio", "faints", "faint", "mortes", "morte", "deaths", "death",
                    "kos",
                ],
            ) {
                if let Some(n) = parse_scaled_number(val) {
                    faints = Some(n.max(0.0).round() as u64);
                }
                continue;
            }

            if label == "reviver" || label == "revive" || label == "revives" {
                if let Some(n) = parse_scaled_number(val) {
                    revives_fallback = Some(n.max(0.0).round() as u64);
                }
                continue;
            }

            if total_xp.is_none()
                && matches_any(
                    &label,
                    &[
                        "xp ganho",
                        "xp total",
                        "total xp",
                        "experiencia",
                        "experience",
                        "exp ganho",
                        "exp total",
                        "xp",
                        "exp",
                    ],
                )
            {
                if let Some(n) = parse_scaled_number(val) {
                    total_xp = Some(n);
                }
                if xp_per_hour.is_none() {
                    if let Some(rate) = extract_paren_rate_per_hour(val) {
                        xp_per_hour = Some(rate);
                    }
                }
                continue;
            }

            if pokedollars.is_none()
                && matches_any(
                    &label,
                    &[
                        "gold do loot",
                        "ouro",
                        "gold",
                        "pokedollars",
                        "pokedolar",
                        "dinheiro",
                        "money",
                        "₽",
                        "moedas",
                        "coins",
                    ],
                )
            {
                if let Some(n) = parse_scaled_number(val) {
                    pokedollars = Some(n.max(0.0).round() as u64);
                }
                continue;
            }
        }
    }

    let idle = idle_minutes.unwrap_or(0.0).max(0.0);
    let active = match (active_minutes, total_minutes) {
        (Some(a), _) => a.max(0.0),
        (None, Some(t)) => (t - idle).max(0.0),
        (None, None) => {
            if let (Some(xp), Some(rate)) = (total_xp, xp_per_hour) {
                if rate > 0.0 {
                    (xp / rate) * 60.0
                } else {
                    0.0
                }
            } else {
                0.0
            }
        }
    };

    let xp = match (total_xp, xp_per_hour) {
        (Some(x), _) => x.max(0.0),
        (None, Some(rate)) if active > 0.0 => (rate * active / 60.0).max(0.0),
        _ => 0.0,
    };

    let has_any_metric =
        active > 0.0 || xp > 0.0 || kills.unwrap_or(0) > 0 || xp_per_hour.unwrap_or(0.0) > 0.0;
    if !has_any_metric {
        return Err(
            "Não foi possível reconhecer dados de XP, tempo ou abates no texto colado. Copie diretamente do Analisador (H → COPIAR) ou use rótulos como 'Hunt:', 'Tempo ativo:', 'XP:'."
                .into(),
        );
    }

    let final_build = pokemon_build.or(pokemon_name_hint);
    let mut note_parts: Vec<String> = Vec::new();
    if !active_boosts.is_empty() {
        note_parts.push(format!("Boosts: {}", active_boosts.join(" · ")));
    }
    if let Some(pd) = pokedollars {
        if pd > 0 {
            note_parts.push(format!("Saldo: ₽{pd}"));
        }
    }
    let notes_summary = (!note_parts.is_empty()).then(|| note_parts.join(" | "));

    let excerpt: String = trimmed.chars().take(220).collect();

    Ok(ParsedAnalyzerReport {
        hunt_name: hunt_name.unwrap_or_else(|| "Hunt do Analisador".to_string()),
        active_minutes: round2(active),
        idle_minutes: round2(idle),
        kills: kills.unwrap_or(0),
        faints: faints.or(revives_fallback).unwrap_or(0),
        total_xp: xp.round(),
        pokemon_xp: pokemon_xp.map(|v| v.round()),
        pokemon_build: final_build,
        reported_xp_per_hour: xp_per_hour.map(|v| v.round()),
        pokedollars,
        notes_summary,
        raw_excerpt: excerpt,
    })
}

fn split_segments(line: &str) -> Vec<&str> {
    if line.contains('|') {
        line.split('|').collect()
    } else if line.contains('•') {
        line.split('•').collect()
    } else if line.contains('·') {
        // Só divide por '·' se houver múltiplos campos "Rótulo: valor" na mesma linha
        // (ex.: "Abates: 828.942 · Capturas: 0"), preservando "Sessão de caça — Machamp · Mt. Ember"
        // e "Pokémon observado: Alakazam · Lv150".
        let parts: Vec<&str> = line.split('·').collect();
        let with_colon = parts
            .iter()
            .filter(|p| split_label_value(p.trim()).is_some())
            .count();
        if with_colon >= 2 {
            parts
        } else {
            vec![line]
        }
    } else {
        vec![line]
    }
}

fn split_parenthetical(val: &str) -> Option<(&str, &str)> {
    let open = val.find('(')?;
    let close = val[open + 1..].find(')')? + open + 1;
    let before = val[..open].trim();
    let inside = val[open + 1..close].trim();
    if before.is_empty() || inside.is_empty() {
        return None;
    }
    Some((before, inside))
}

fn extract_paren_rate_per_hour(val: &str) -> Option<f64> {
    let (_, inside) = split_parenthetical(val)?;
    if !inside.to_ascii_lowercase().contains("/h") {
        return None;
    }
    parse_scaled_number(inside)
}

fn split_label_value(seg: &str) -> Option<(&str, &str)> {
    // Evita quebrar em ':' que pertence a um horário tipo "01:23:45" sem rótulo antes
    if let Some(idx) = seg.find(':') {
        let left = seg[..idx].trim();
        let right = seg[idx + 1..].trim();
        let left_is_only_digits = !left.is_empty() && left.chars().all(|c| c.is_ascii_digit());
        if !left.is_empty() && !left_is_only_digits && !right.is_empty() {
            return Some((left, right));
        }
    }
    if let Some(idx) = seg.find('=') {
        let left = seg[..idx].trim();
        let right = seg[idx + 1..].trim();
        if !left.is_empty() && !right.is_empty() {
            return Some((left, right));
        }
    }
    None
}

fn extract_title_hunt_name(seg: &str) -> Option<String> {
    let clean = seg.trim_matches(|c: char| c == '[' || c == ']' || c == '—' || c == '-');
    let lower = normalize_label(clean);
    if lower.starts_with("sessao de caca")
        || lower.starts_with("hunting session")
        || lower.starts_with("analisador")
        || lower.starts_with("analyzer")
    {
        let after = clean
            .split_once('—')
            .or_else(|| clean.split_once(" - "))
            .or_else(|| clean.split_once('-'))
            .or_else(|| clean.split_once(':'))
            .map(|(_, r)| r.trim())
            .filter(|s| !s.is_empty());
        return after.map(String::from);
    }
    None
}

fn normalize_label(raw: &str) -> String {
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

fn matches_any(label: &str, patterns: &[&str]) -> bool {
    patterns
        .iter()
        .any(|p| label == *p || label.starts_with(p) || label.contains(p))
}

/// Faz o parse de durações em minutos: `01:23:45`, `12:30`, `1h 25m 30s`, `45 min`, `2.5h`, `90s`.
pub fn parse_duration_minutes(raw: &str) -> Option<f64> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return None;
    }

    // Formato HH:MM:SS ou MM:SS
    if trimmed.contains(':') && !trimmed.contains('h') && !trimmed.contains('m') {
        let token = trimmed.split_whitespace().next()?;
        let parts: Vec<&str> = token.split(':').collect();
        if parts.len() == 3 {
            let h: f64 = parts[0].parse().ok()?;
            let m: f64 = parts[1].parse().ok()?;
            let s: f64 = parts[2].parse().ok()?;
            return Some(h * 60.0 + m + s / 60.0);
        } else if parts.len() == 2 {
            let m: f64 = parts[0].parse().ok()?;
            let s: f64 = parts[1].parse().ok()?;
            return Some(m + s / 60.0);
        }
    }

    // Formato composto "1h 23m 45s" / "45 min" / "1.5 horas"
    let mut total_mins = 0.0;
    let mut matched = false;
    let chars: Vec<char> = trimmed.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_digit() || chars[i] == '.' || chars[i] == ',')
            {
                i += 1;
            }
            let num_str: String = chars[start..i]
                .iter()
                .map(|&c| if c == ',' { '.' } else { c })
                .collect();
            let Ok(num) = num_str.parse::<f64>() else {
                continue;
            };
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            let unit_start = i;
            while i < chars.len() && chars[i].is_alphabetic() {
                i += 1;
            }
            let unit: String = chars[unit_start..i].iter().collect();
            if unit.starts_with('h') {
                total_mins += num * 60.0;
                matched = true;
            } else if unit.starts_with('m') || unit.is_empty() {
                total_mins += num;
                matched = true;
            } else if unit.starts_with('s') {
                total_mins += num / 60.0;
                matched = true;
            }
        } else {
            i += 1;
        }
    }

    if matched {
        Some(total_mins)
    } else {
        None
    }
}

/// Faz o parse de números formatados em pt-BR/EN com separadores de milhar ou sufixos (`mil`, `mi`, `bi`, `tri`, `k`, `m`, `b`, `t`).
pub fn parse_scaled_number(raw: &str) -> Option<f64> {
    let start = raw.find(|c: char| c.is_ascii_digit())?;
    let rest = &raw[start..];
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
        .unwrap_or(rest.len());
    let token = rest[..end].trim_end_matches(['.', ',']);
    // A unidade é a palavra inteira ("850 mil"), nunca a primeira letra da palavra seguinte.
    let unit: String = rest[end..]
        .trim_start()
        .chars()
        .take_while(|c| c.is_alphabetic())
        .flat_map(char::to_lowercase)
        .collect();
    if token.is_empty() {
        return None;
    }

    let cleaned = normalize_numeric_separators(token);
    let base: f64 = cleaned.parse().ok()?;
    let mult = match unit.as_str() {
        "k" | "mil" => 1e3,
        "m" | "mi" | "milhão" | "milhões" | "milhao" | "milhoes" => 1e6,
        "b" | "bi" => 1e9,
        "t" | "tri" => 1e12,
        _ => 1.0,
    };
    Some(base * mult)
}

fn normalize_numeric_separators(token: &str) -> String {
    let trimmed = token.trim_matches(|c| c == '.' || c == ',');
    let dots = trimmed.matches('.').count();
    let commas = trimmed.matches(',').count();

    if dots > 0 && commas > 0 {
        let last_dot = trimmed.rfind('.').unwrap_or(0);
        let last_comma = trimmed.rfind(',').unwrap_or(0);
        if last_comma > last_dot {
            // pt-BR: 1.250.000,50
            trimmed.replace('.', "").replace(',', ".")
        } else {
            // EN: 1,250,000.50
            trimmed.replace(',', "")
        }
    } else if dots > 1 {
        // 1.250.000
        trimmed.replace('.', "")
    } else if commas > 1 {
        // 1,250,000
        trimmed.replace(',', "")
    } else if dots == 1 {
        let after = trimmed.split('.').nth(1).unwrap_or("");
        if after.len() == 3 {
            // 1.385 -> milhar em pt-BR
            trimmed.replace('.', "")
        } else {
            trimmed.to_string()
        }
    } else if commas == 1 {
        let after = trimmed.split(',').nth(1).unwrap_or("");
        if after.len() == 3 {
            trimmed.replace(',', "")
        } else {
            trimmed.replace(',', ".")
        }
    } else {
        trimmed.to_string()
    }
}

// ---------------------------------------------------------------------------
// Rastreador ao vivo de "Caçando agora" (auto-promoção ≥ 5 min para coluna Medido)

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveHuntStatus {
    pub account_id: Uuid,
    pub hunt_name: String,
    pub started_at: i64,
    pub last_seen_at: i64,
    pub elapsed_minutes: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_xp_per_hour: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_kills_per_hour: Option<f64>,
    pub promoted_to_measured: bool,
    pub session_id: Uuid,
}

#[derive(Debug, Clone)]
struct ActiveHuntTrack {
    account_id: Uuid,
    hunt_name: String,
    pokemon_build: Option<String>,
    started_at: i64,
    last_seen_at: i64,
    xp_rate_sum: f64,
    xp_rate_samples: u32,
    last_xp_per_hour: Option<f64>,
    kills_rate_sum: f64,
    kills_rate_samples: u32,
    last_kills_per_hour: Option<f64>,
    session_id: Uuid,
    promoted: bool,
    last_persisted_at: i64,
}

impl ActiveHuntTrack {
    fn new(
        account_id: Uuid,
        hunt: &CurrentHuntSnapshot,
        pokemon_build: Option<String>,
        now: i64,
    ) -> Self {
        let started = hunt
            .started_at
            .filter(|&s| s > 0 && s <= now)
            .unwrap_or(now);
        let mut track = Self {
            account_id,
            hunt_name: hunt.hunt_name.trim().to_string(),
            pokemon_build,
            started_at: started,
            last_seen_at: now,
            xp_rate_sum: 0.0,
            xp_rate_samples: 0,
            last_xp_per_hour: None,
            kills_rate_sum: 0.0,
            kills_rate_samples: 0,
            last_kills_per_hour: None,
            session_id: Uuid::new_v4(),
            promoted: false,
            last_persisted_at: 0,
        };
        track.record_sample(hunt, now);
        track
    }

    fn record_sample(&mut self, hunt: &CurrentHuntSnapshot, now: i64) {
        self.last_seen_at = now.max(self.last_seen_at);
        if let Some(xp_h) = hunt.xp_per_hour_real.filter(|v| v.is_finite() && *v > 0.0) {
            self.xp_rate_sum += xp_h;
            self.xp_rate_samples += 1;
            self.last_xp_per_hour = Some(xp_h);
        }
        if let Some(k_h) = hunt.kills_per_hour.filter(|v| v.is_finite() && *v > 0.0) {
            self.kills_rate_sum += k_h;
            self.kills_rate_samples += 1;
            self.last_kills_per_hour = Some(k_h);
        }
    }

    fn elapsed_secs(&self) -> i64 {
        (self.last_seen_at - self.started_at).max(0)
    }

    fn avg_xp_per_hour(&self) -> f64 {
        if self.xp_rate_samples > 0 {
            self.xp_rate_sum / f64::from(self.xp_rate_samples)
        } else {
            self.last_xp_per_hour.unwrap_or(0.0)
        }
    }

    fn avg_kills_per_hour(&self) -> f64 {
        if self.kills_rate_samples > 0 {
            self.kills_rate_sum / f64::from(self.kills_rate_samples)
        } else {
            self.last_kills_per_hour.unwrap_or(0.0)
        }
    }

    fn to_farm_session(&self, model_xp_per_hour: Option<f64>) -> Option<FarmSession> {
        let elapsed_secs = self.elapsed_secs();
        let active_minutes = elapsed_secs as f64 / 60.0;
        if active_minutes < MIN_MEASURED_SESSION_MINUTES {
            return None;
        }
        let xp_h = self.avg_xp_per_hour();
        let kills_h = self.avg_kills_per_hour();
        if xp_h <= 0.0 && kills_h <= 0.0 {
            return None;
        }
        let total_xp = (xp_h * active_minutes / 60.0).round();
        let kills = (kills_h * active_minutes / 60.0).round().max(0.0) as u64;
        Some(FarmSession {
            id: self.session_id,
            account_id: Some(self.account_id),
            hunt_name: self.hunt_name.clone(),
            source: FarmSessionSource::Auto,
            active_minutes: round2(active_minutes),
            idle_minutes: 0.0,
            kills,
            faints: 0,
            total_xp,
            xp_per_hour_active: xp_h.round(),
            xp_per_hour_real: xp_h.round(),
            model_xp_per_hour: model_xp_per_hour.map(|v| v.round()),
            notes: Some("Promovida automaticamente de Caçando agora (≥ 5 min).".to_string()),
            pokemon_build: self.pokemon_build.clone(),
            pokemon_xp: None,
            started_at: self.started_at,
            ended_at: self.last_seen_at,
        })
    }

    fn to_status(&self) -> LiveHuntStatus {
        LiveHuntStatus {
            account_id: self.account_id,
            hunt_name: self.hunt_name.clone(),
            started_at: self.started_at,
            last_seen_at: self.last_seen_at,
            elapsed_minutes: round1(self.elapsed_secs() as f64 / 60.0),
            current_xp_per_hour: self.last_xp_per_hour.map(|v| v.round()),
            current_kills_per_hour: self.last_kills_per_hour.map(round1),
            promoted_to_measured: self.promoted,
            session_id: self.session_id,
        }
    }
}

/// Sem leitura da caçada por mais que isso, a próxima leitura é outra sessão: o tempo parado
/// (app fechado, painel recolhido) não conta como caça.
pub const HUNT_IDLE_GAP_SECS: i64 = 600;

#[derive(Debug, Default)]
pub struct LiveHuntTracker {
    active_by_account: HashMap<Uuid, ActiveHuntTrack>,
}

impl LiveHuntTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Processa uma atualização passiva de `current_hunt` da conta.
    ///
    /// Quando uma sessão contínua atinge ≥ 5 minutos (`>= 300 s`), retorna um `FarmSession`
    /// (`source = Auto`) pronto para ser persistido em `pokeafk_farm_sessions` e alimentar
    /// imediatamente a coluna **Medido** na aba Hunts (atribuído ao Pokémon líder quando conhecido).
    pub fn on_hunt_update(
        &mut self,
        account_id: Uuid,
        hunt: &CurrentHuntSnapshot,
        now: i64,
        model_xp_per_hour: Option<f64>,
    ) -> Option<FarmSession> {
        self.on_hunt_update_with_build(account_id, hunt, now, model_xp_per_hour, None)
    }

    pub fn on_hunt_update_with_build(
        &mut self,
        account_id: Uuid,
        hunt: &CurrentHuntSnapshot,
        now: i64,
        model_xp_per_hour: Option<f64>,
        pokemon_build: Option<String>,
    ) -> Option<FarmSession> {
        let hunt_name = hunt.hunt_name.trim();
        if hunt_name.is_empty() {
            return None;
        }
        let clean_build = pokemon_build
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let switched = self.active_by_account.get(&account_id).is_some_and(|prev| {
            let hunt_changed = !prev.hunt_name.eq_ignore_ascii_case(hunt_name);
            let gap_exceeded = now - prev.last_seen_at > HUNT_IDLE_GAP_SECS;
            let species_changed = match (&prev.pokemon_build, &clean_build) {
                (Some(a), Some(b)) => {
                    let sp_a = a.split('·').next().unwrap_or(a).trim();
                    let sp_b = b.split('·').next().unwrap_or(b).trim();
                    !sp_a.eq_ignore_ascii_case(sp_b)
                }
                _ => false,
            };
            hunt_changed || gap_exceeded || species_changed
        });

        let mut promoted_session = None;
        if switched {
            if let Some(prev) = self.active_by_account.remove(&account_id) {
                promoted_session = prev.to_farm_session(None);
            }
        }

        let entry = self
            .active_by_account
            .entry(account_id)
            .or_insert_with(|| ActiveHuntTrack::new(account_id, hunt, clean_build.clone(), now));
        if let Some(b) = clean_build {
            entry.pokemon_build = Some(b);
        }
        entry.record_sample(hunt, now);

        if entry.elapsed_secs() >= AUTO_PROMOTE_MIN_SECS {
            let should_flush =
                !entry.promoted || (now - entry.last_persisted_at >= AUTO_REFLUSH_INTERVAL_SECS);
            if should_flush {
                if let Some(session) = entry.to_farm_session(model_xp_per_hour) {
                    entry.promoted = true;
                    entry.last_persisted_at = now;
                    return Some(session);
                }
            }
        }

        promoted_session
    }

    pub fn active_statuses(&self, now: i64) -> Vec<LiveHuntStatus> {
        let mut out: Vec<LiveHuntStatus> = self
            .active_by_account
            .values()
            .filter(|t| now - t.last_seen_at <= HUNT_IDLE_GAP_SECS)
            .map(ActiveHuntTrack::to_status)
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.last_seen_at));
        out
    }

    pub fn clear_account(&mut self, account_id: Uuid) -> Option<FarmSession> {
        self.active_by_account
            .remove(&account_id)
            .and_then(|t| t.to_farm_session(None))
    }
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn format_compact(v: f64) -> String {
    if v >= 1_000_000.0 {
        format!("{:.2}M", v / 1_000_000.0)
    } else if v >= 1_000.0 {
        format!("{:.1}k", v / 1_000.0)
    } else {
        format!("{:.0}", v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_analyzer_text_in_ptbr_and_en() {
        let pt_text = "\
Analisador - Magcargo
Tempo ativo: 1h 30m
Tempo parado: 15 min
Abates: 2.075
Desmaios: 2
XP total: 1.800.000
XP/h: 1,2M
";
        let pt = parse_analyzer_text(pt_text).expect("parse pt-BR");
        assert_eq!(pt.hunt_name, "Magcargo");
        assert!((pt.active_minutes - 90.0).abs() < 0.01);
        assert!((pt.idle_minutes - 15.0).abs() < 0.01);
        assert_eq!(pt.kills, 2075);
        assert_eq!(pt.faints, 2);
        assert!((pt.total_xp - 1_800_000.0).abs() < 1.0);
        assert_eq!(pt.reported_xp_per_hour, Some(1_200_000.0));

        let en_text = "\
Hunt: Cerulean Cave (Rhydon)
Duration: 01:00:00
Idle: 10m
Kills: 1,200
Faints: 0
Total XP: 950k
";
        let en = parse_analyzer_text(en_text).expect("parse EN");
        assert_eq!(en.hunt_name, "Cerulean Cave (Rhydon)");
        assert!((en.active_minutes - 50.0).abs() < 0.01);
        assert!((en.idle_minutes - 10.0).abs() < 0.01);
        assert_eq!(en.kills, 1200);
        assert_eq!(en.faints, 0);
        assert!((en.total_xp - 950_000.0).abs() < 1.0);

        assert!(parse_analyzer_text("   ").is_err());
    }

    #[test]
    fn parses_real_pokeafk_h_copy_analyzer_report_accurately() {
        let real_copy = "\
Sessão de caça — Machamp · Mt. Ember
Tempo: 290:50:03 (67h 13min fora do jogo)
XP treinador: 458.798.942 (1.577.527/h)
Próximo nível treinador: Estimativa: 4h23 de caça
XP Pokémon (Alakazam): 375.139.724 (1.289.875/h na sessão)
Exp. Share: +89.796.314 XP
Pokémon observado: Alakazam · Lv150
Próximo nível Pokémon: Estimativa: 1h04 de caça (ritmo observado deste Pokémon)
Gold do loot (Poké Mart): ₽69.299.708
Capturas (Poké Mart): ₽0
Abates: 828.942 · Capturas: 0
Shinies vistos: 435 · capturados: 0
  Machamp ★ · 434 vistos · nenhum capturado
Poké Balls: 626 (₽133.890)
Poções: 26.658 (₽4.226.180)
Reviver: 0 (₽0)
Outras curas: 9.418 (₽94.000)
Custo de reposição: ₽4.454.070
Saldo estimado da sessão: ₽64.845.638 (₽222.964/h estimados)
Boosts da sessão (contados só enquanto cada um estava ativo):
VIP: ativo por 290h 49min. +70.770.275 XP treinador. +71.836.190 XP Pokémon.
Boost de XP: ativo por 44h 49min. +21.947.007 XP treinador. +22.041.524 XP Pokémon.
Voto no TopIdle: ativo por 160h 02min. +7.792.787 XP treinador. +7.910.576 XP Pokémon.
Boost da Guilda: ativo por 157h 14min. +13.217.480 XP treinador. +13.163.339 XP Pokémon.
Total dos boosts: +113.727.549 XP de treinador, +114.951.630 XP de Pokémon.
";
        let rep = parse_analyzer_text(real_copy).expect("parse real pokeAFK H -> COPIAR");
        assert_eq!(rep.hunt_name, "Machamp · Mt. Ember");
        assert!((rep.active_minutes - 17_450.05).abs() < 0.05);
        assert!((rep.idle_minutes - 4_033.0).abs() < 0.05);
        assert_eq!(rep.total_xp, 458_798_942.0);
        assert_eq!(rep.reported_xp_per_hour, Some(1_577_527.0));
        assert_eq!(rep.pokemon_xp, Some(375_139_724.0));
        assert_eq!(rep.pokemon_build.as_deref(), Some("Alakazam · Lv150"));
        assert_eq!(rep.kills, 828_942);
        assert_eq!(rep.faints, 0);
        assert_eq!(rep.pokedollars, Some(64_845_638));
        assert!(rep.notes_summary.as_deref().unwrap_or("").contains("VIP"));
    }

    #[test]
    fn computes_real_xp_with_idle_time_and_loss_breakdown() {
        // 45 min ativo + 15 min parado (25% ocioso), 900k XP -> 1.2M ativo, 900k real
        let idle_heavy = compute_farm_metrics(45.0, 15.0, 900, 0, 900_000.0, Some(1_200_000.0));
        assert_eq!(idle_heavy.xp_per_hour_active, 1_200_000.0);
        assert_eq!(idle_heavy.xp_per_hour_real, 900_000.0);
        assert!((idle_heavy.idle_loss_pct - 25.0).abs() < 0.1);
        assert_eq!(idle_heavy.real_vs_model_pct, Some(75.0));
        assert_eq!(idle_heavy.primary_loss_source, "tempo_parado");

        // Muitos desmaios com pouco tempo parado -> "desmaios"
        let faint_heavy = compute_farm_metrics(58.0, 2.0, 600, 5, 600_000.0, Some(1_000_000.0));
        assert_eq!(faint_heavy.primary_loss_source, "desmaios");

        // Zero desmaios, pouco parado, mas abaixo de 85% do modelo -> "ritmo_abate"
        let slow_kill = compute_farm_metrics(60.0, 0.0, 700, 0, 700_000.0, Some(1_000_000.0));
        assert_eq!(slow_kill.primary_loss_source, "ritmo_abate");

        // Sessão eficiente (>= 85% do modelo, baixo tempo parado, 0 desmaios)
        let efficient = compute_farm_metrics(58.0, 2.0, 1300, 0, 960_000.0, Some(1_000_000.0));
        assert_eq!(efficient.primary_loss_source, "eficiente");
    }

    #[test]
    fn live_hunt_tracker_promotes_only_at_or_after_300_seconds() {
        let mut tracker = LiveHuntTracker::new();
        let acc = Uuid::new_v4();

        let snap = |t: i64, xp: f64, kph: f64| CurrentHuntSnapshot {
            hunt_name: "Magcargo".to_string(),
            map_name: Some("Mt. Ember".to_string()),
            xp_per_hour_real: Some(xp),
            kills_per_hour: Some(kph),
            started_at: Some(1_000),
            updated_at: t,
        };

        // Em 0s e 299s: NÃO promove ainda
        assert!(tracker
            .on_hunt_update(
                acc,
                &snap(1_000, 1_200_000.0, 1380.0),
                1_000,
                Some(1_250_000.0)
            )
            .is_none());
        assert!(tracker
            .on_hunt_update(
                acc,
                &snap(1_299, 1_220_000.0, 1390.0),
                1_299,
                Some(1_250_000.0)
            )
            .is_none());
        let statuses = tracker.active_statuses(1_300);
        assert_eq!(statuses.len(), 1);
        assert!(!statuses[0].promoted_to_measured);

        // Em 300s exatos (5 min): promove para FarmSession(Auto)
        let promoted = tracker
            .on_hunt_update(
                acc,
                &snap(1_300, 1_240_000.0, 1385.0),
                1_300,
                Some(1_250_000.0),
            )
            .expect("deveria promover em >= 300s");
        assert_eq!(promoted.source, FarmSessionSource::Auto);
        assert_eq!(promoted.hunt_name, "Magcargo");
        assert!(promoted.active_minutes >= MIN_MEASURED_SESSION_MINUTES);
        assert!(promoted.xp_per_hour_real > 0.0);

        let statuses_after = tracker.active_statuses(1_300);
        assert!(statuses_after[0].promoted_to_measured);
    }

    #[test]
    fn scaled_numbers_read_the_whole_unit() {
        for (raw, expected) in [
            ("850 mil", 850e3),
            ("6,2 mi", 6.2e6),
            ("1,5 bi", 1.5e9),
            ("1,5B", 1.5e9),
            ("2 tri", 2e12),
            ("250M", 250e6),
            ("12k", 12e3),
            ("₽500.000 Menor em gemas", 500e3),
            ("1.234 bolas", 1234.0),
        ] {
            assert_eq!(parse_scaled_number(raw), Some(expected), "{raw}");
        }
    }

    #[test]
    fn long_gap_starts_another_live_session() {
        let mut tracker = LiveHuntTracker::new();
        let hunt = |started: i64, t: i64| CurrentHuntSnapshot {
            hunt_name: "Magcargo · Burned Tower".to_string(),
            map_name: None,
            xp_per_hour_real: Some(1e6),
            kills_per_hour: None,
            started_at: Some(started),
            updated_at: t,
        };
        let acc = Uuid::new_v4();
        assert!(tracker.on_hunt_update(acc, &hunt(0, 0), 0, None).is_none());
        assert!(tracker.active_statuses(100_000).is_empty());
        assert!(tracker
            .on_hunt_update(acc, &hunt(36_000, 36_000), 36_000, None)
            .is_none());
        assert_eq!(tracker.active_statuses(36_000)[0].elapsed_minutes, 0.0);
    }
}
