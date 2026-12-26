//! Ponte estritamente passiva do pokeAFK: sanitização de payloads de diagnóstico e
//! parser tolerante para eventos Socket.IO, envelopes WebSocket JSON, respostas REST e DOM.

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::{Map, Value};
use uuid::Uuid;

use super::analyzer::HUNT_IDLE_GAP_SECS;
use super::models::{
    AccountBagState, BagItemEntry, CurrentHuntSnapshot, EncounterKind, MarketListing, PokemonMove,
    PokemonSnapshot, TrainerState,
};
use super::species_catalog::{find_species_by_dex, species_name_for_dex};
use super::types_chart::ALL_NATURES;

/// Nome do `WKScriptMessageHandler` injetado exclusivamente em abas `pokeafk.io`.
pub const POKEAFK_MESSAGE_HANDLER_NAME: &str = "idleHubPokeAfk";

/// Script passivo embutido no binário (`AtDocumentStart`, apenas `pokeafk.io`).
pub const POKEAFK_OBSERVER_JS: &str = include_str!("../../../assets/pokeafk/observer.js");

const MAX_SANITIZE_DEPTH: usize = 8;
const MAX_SANITIZE_ARRAY_ITEMS: usize = 25;
const MAX_SANITIZE_STRING_CHARS: usize = 240;

const SENSITIVE_KEY_SUBSTRINGS: &[&str] = &[
    "token",
    "password",
    "passwd",
    "secret",
    "email",
    "mail",
    "cookie",
    "auth",
    "jwt",
    "session",
    "bearer",
    "refresh",
    "apikey",
    "api_key",
    "credential",
    "private",
    "csrf",
    "xsrf",
    "signature",
];

pub fn build_set_diagnostic_js(enabled: bool) -> String {
    format!(
        "window.__idleHubPokeAfkSetDiagnostic && window.__idleHubPokeAfkSetDiagnostic({});",
        if enabled { "true" } else { "false" }
    )
}

pub fn build_inspect_now_js() -> &'static str {
    "window.__idleHubPokeAfkInspectNow && window.__idleHubPokeAfkInspectNow();"
}

/// Redige recursivamente campos sensíveis (tokens, senhas, e-mails, cookies, JWTs, sessões)
/// e limita arrays/strings extensos para manter o diagnóstico local seguro e compacto.
pub fn sanitize_json_value(value: &Value) -> Value {
    sanitize_inner(value, 0)
}

fn is_sensitive_key(key: &str) -> bool {
    let lower = key.trim().to_ascii_lowercase();
    SENSITIVE_KEY_SUBSTRINGS
        .iter()
        .any(|needle| lower.contains(needle))
}

fn sanitize_string_value(raw: &str) -> String {
    let trimmed = raw.trim();
    // JWT (três segmentos base64url separados por '.', começando por eyJ)
    if trimmed.starts_with("eyJ") && trimmed.split('.').count() == 3 && trimmed.len() >= 30 {
        return "[REDIGIDO:jwt]".to_string();
    }
    // Bearer token
    if trimmed.len() > 16 && trimmed.to_ascii_lowercase().starts_with("bearer ") {
        return "[REDIGIDO:bearer]".to_string();
    }
    // E-mail simples
    if let Some(at_pos) = trimmed.find('@') {
        let before = &trimmed[..at_pos];
        let after = &trimmed[at_pos + 1..];
        if !before.is_empty()
            && !before.contains(' ')
            && !after.contains(' ')
            && after.contains('.')
            && after.len() >= 3
        {
            return "[REDIGIDO:email]".to_string();
        }
    }
    // Mascara e-mails embutidos em frases
    let masked = mask_embedded_emails(raw);
    let char_count = masked.chars().count();
    if char_count > MAX_SANITIZE_STRING_CHARS {
        let prefix: String = masked.chars().take(MAX_SANITIZE_STRING_CHARS).collect();
        format!(
            "{prefix}… (+{} chars)",
            char_count - MAX_SANITIZE_STRING_CHARS
        )
    } else {
        masked
    }
}

fn mask_embedded_emails(input: &str) -> String {
    if !input.contains('@') {
        return input.to_string();
    }
    input
        .split(' ')
        .map(|part| {
            let clean = part.trim_matches(|c: char| ",;()[]{}<>\"'".contains(c));
            if let Some(at) = clean.find('@') {
                let left = &clean[..at];
                let right = &clean[at + 1..];
                if !left.is_empty() && right.contains('.') && right.len() >= 3 {
                    return part.replace(clean, "[REDIGIDO:email]");
                }
            }
            part.to_string()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn sanitize_inner(value: &Value, depth: usize) -> Value {
    if depth >= MAX_SANITIZE_DEPTH {
        return Value::String("[profundidade máxima]".to_string());
    }
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) => value.clone(),
        Value::String(s) => Value::String(sanitize_string_value(s)),
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len().min(MAX_SANITIZE_ARRAY_ITEMS + 1));
            for item in items.iter().take(MAX_SANITIZE_ARRAY_ITEMS) {
                out.push(sanitize_inner(item, depth + 1));
            }
            if items.len() > MAX_SANITIZE_ARRAY_ITEMS {
                out.push(Value::String(format!(
                    "... (+{} itens)",
                    items.len() - MAX_SANITIZE_ARRAY_ITEMS
                )));
            }
            Value::Array(out)
        }
        Value::Object(map) => {
            let mut out = Map::with_capacity(map.len());
            for (k, v) in map {
                if is_sensitive_key(k) {
                    out.insert(k.clone(), Value::String("[REDIGIDO]".to_string()));
                } else {
                    out.insert(k.clone(), sanitize_inner(v, depth + 1));
                }
            }
            Value::Object(out)
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrainerPatch {
    pub trainer_name: Option<String>,
    pub trainer_level: Option<u32>,
    pub trainer_xp: Option<u64>,
    pub vip_active: Option<bool>,
    pub badges: Option<Vec<String>>,
}

impl TrainerPatch {
    pub fn is_empty(&self) -> bool {
        self.trainer_name.is_none()
            && self.trainer_level.is_none()
            && self.trainer_xp.is_none()
            && self.vip_active.is_none()
            && self.badges.is_none()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedEncounter {
    pub kind: EncounterKind,
    pub species: String,
    pub level: Option<u32>,
    pub iv_pct: Option<f64>,
    pub nature: Option<String>,
    pub ball: Option<String>,
    pub location: Option<String>,
    pub is_shiny: bool,
    pub raw_meta_json: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedXpSample {
    pub trainer_level: Option<u32>,
    pub trainer_xp: u64,
    pub hunt_name: Option<String>,
    pub measured_xp_per_hour: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BagPatch {
    pub money_pokedollars: Option<u64>,
    pub gems: Option<u64>,
    pub diamonds: Option<u64>,
    pub items: Vec<BagItemEntry>,
}

impl BagPatch {
    pub fn is_empty(&self) -> bool {
        self.money_pokedollars.is_none()
            && self.gems.is_none()
            && self.diamonds.is_none()
            && self.items.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedPokeAfkUpdate {
    pub transport: String,
    pub event_name: String,
    pub captured_at: i64,
    pub trainer_patch: Option<TrainerPatch>,
    pub bag_patch: Option<BagPatch>,
    pub party: Option<Vec<PokemonSnapshot>>,
    pub pc: Option<Vec<PokemonSnapshot>>,
    /// `party` traz o time inteiro (e não só o Pokémon principal do HUD).
    pub party_complete: bool,
    /// `pc` traz a caixa inteira (e não uma página ou um filtro).
    pub pc_complete: bool,
    pub current_hunt: Option<CurrentHuntSnapshot>,
    pub encounters: Vec<ParsedEncounter>,
    pub market_listings: Vec<MarketListing>,
    pub xp_sample: Option<ParsedXpSample>,
    pub sanitized_payload: Value,
}

impl ParsedPokeAfkUpdate {
    pub fn has_domain_data(&self) -> bool {
        self.trainer_patch.is_some()
            || self.bag_patch.is_some()
            || self.party.is_some()
            || self.pc.is_some()
            || self.current_hunt.is_some()
            || !self.encounters.is_empty()
            || !self.market_listings.is_empty()
            || self.xp_sample.is_some()
    }
}

#[derive(Debug, Deserialize)]
struct ObserverEnvelope {
    transport: Option<String>,
    url: Option<String>,
    event: Option<String>,
    payload: Value,
    #[serde(rename = "capturedAt")]
    captured_at: Option<i64>,
}

/// Faz o parse tolerante de qualquer mensagem enviada pelo `observer.js` (Socket.IO, WS JSON,
/// REST JSON ou DOM passivo).
pub fn parse_incoming_payload(raw_json: &str) -> Option<ParsedPokeAfkUpdate> {
    let envelope: ObserverEnvelope = serde_json::from_str(raw_json).ok()?;
    let transport = normalize_transport(envelope.transport.as_deref().unwrap_or("ws"));
    let url = envelope.url.unwrap_or_default();
    let captured_at = envelope.captured_at.unwrap_or(0);

    let (derived_event, body_value) = match envelope.payload {
        Value::String(ref text) => decode_text_payload(text)?,
        other => (None, other),
    };

    let event_name = envelope
        .event
        .filter(|e| !e.trim().is_empty())
        .or(derived_event)
        .or_else(|| infer_event_from_envelope(&body_value))
        .or_else(|| infer_event_from_url(&url))
        .unwrap_or_else(|| format!("{transport}_message"));

    let sanitized_payload = sanitize_json_value(&body_value);
    let effective_data = unwrap_data_envelope(&body_value);

    let mut update = ParsedPokeAfkUpdate {
        transport,
        event_name: event_name.clone(),
        captured_at,
        trainer_patch: None,
        bag_patch: None,
        party: None,
        pc: None,
        party_complete: false,
        pc_complete: false,
        current_hunt: None,
        encounters: Vec::new(),
        market_listings: Vec::new(),
        xp_sample: None,
        sanitized_payload,
    };

    let event_lower = event_name.to_ascii_lowercase();
    let url_lower = url.to_ascii_lowercase();

    // 1. Extrai perfil do treinador
    if let Some(patch) = extract_trainer_patch(&body_value, effective_data) {
        if let Some(xp) = patch.trainer_xp {
            update.xp_sample = Some(ParsedXpSample {
                trainer_level: patch.trainer_level,
                trainer_xp: xp,
                hunt_name: None,
                measured_xp_per_hour: None,
            });
        }
        update.trainer_patch = Some(patch);
    }

    // 2. Extrai Party & PC
    if let Some(party) = extract_pokemon_collection(
        effective_data,
        &["party", "team", "activeTeam", "active_team", "squad"],
        "party",
    ) {
        update.party = Some(party);
    }
    if let Some(pc) = extract_pokemon_collection(
        effective_data,
        &["pc", "box", "boxes", "storage", "pcPokemons", "pc_pokemon"],
        "pc",
    ) {
        update.pc = Some(pc);
    }
    // Fora do DOM as mensagens trazem as coleções completas; no DOM quem sabe é o observer.
    let from_dom = update.transport == "dom";
    let flag = |key: &str| effective_data.get(key).and_then(Value::as_bool);
    update.party_complete = flag("partyComplete").unwrap_or(!from_dom);
    update.pc_complete = flag("pcComplete").unwrap_or(!from_dom);
    // Se a resposta REST de /party ou /pc vier como array direto
    if update.party.is_none()
        && (url_lower.contains("/party")
            || url_lower.contains("/team")
            || event_lower.contains("party")
            || event_lower.contains("team"))
    {
        if let Some(arr) = effective_data.as_array() {
            let parsed = parse_pokemon_array(arr, "party");
            if !parsed.is_empty() {
                update.party = Some(parsed);
            }
        }
    }
    if update.pc.is_none()
        && (url_lower.contains("/pc")
            || url_lower.contains("/box")
            || url_lower.contains("/storage")
            || event_lower.contains("box")
            || event_lower == "pc")
    {
        if let Some(arr) = effective_data.as_array() {
            let parsed = parse_pokemon_array(arr, "pc");
            if !parsed.is_empty() {
                update.pc = Some(parsed);
            }
        }
    }

    // 3. Extrai hunt atual / analisador
    if let Some(hunt) = extract_current_hunt(effective_data, &event_lower, captured_at) {
        if let Some(ref mut sample) = update.xp_sample {
            sample.hunt_name = Some(hunt.hunt_name.clone());
            sample.measured_xp_per_hour = hunt.xp_per_hour_real;
        }
        update.current_hunt = Some(hunt);
    }

    // 4. Extrai encontros (captura / fuga / shiny)
    update.encounters = extract_encounters(effective_data, &event_lower, &url_lower);

    // 5. Extrai anúncios do Mercado (para o Radar passivo)
    update.market_listings = extract_market_listings(effective_data, &event_lower, &url_lower);

    // 6. Extrai Bolsa e moedas do HUD (₽, gemas, diamantes, itens visíveis)
    if !event_lower.contains("market") && !url_lower.contains("market") {
        update.bag_patch = extract_bag_patch(&body_value, effective_data);
    }

    Some(update)
}

/// Categoriza um item da bolsa do pokeAFK em `pokeballs`, `healing`, `berries` ou `other`.
pub fn categorize_bag_item(item_id: &str, name: &str) -> &'static str {
    let id_l = item_id.trim().to_ascii_lowercase();
    let nm_l = name.trim().to_ascii_lowercase();
    let combined = format!("{id_l} {nm_l}");

    // Exclui itens segurados com "ball" no nome que não são Pokébolas
    let is_held_ball = combined.contains("smoke-ball")
        || combined.contains("smoke ball")
        || combined.contains("iron-ball")
        || combined.contains("iron ball")
        || combined.contains("light-ball")
        || combined.contains("light ball")
        || combined.contains("snowball");

    if !is_held_ball
        && (combined.contains("ball")
            || combined.contains("pokébola")
            || combined.contains("pokebola")
            || combined.contains("bola"))
    {
        return "pokeballs";
    }

    if combined.contains("potion")
        || combined.contains("poção")
        || combined.contains("pocao")
        || combined.contains("superpo")
        || combined.contains("hiperpo")
        || combined.contains("revive")
        || combined.contains("reviver")
        || combined.contains("full-restore")
        || combined.contains("full restore")
        || combined.contains("elixir")
        || combined.contains("ether")
        || combined.contains("antidote")
        || combined.contains("antídoto")
        || combined.contains("heal")
        || combined.contains("cura")
    {
        return "healing";
    }

    if combined.contains("berry") || combined.contains("fruta") || combined.contains("baga") {
        return "berries";
    }

    "other"
}

fn bag_category_order(cat: &str) -> u8 {
    match cat {
        "pokeballs" => 0,
        "healing" => 1,
        "berries" => 2,
        _ => 3,
    }
}

/// Mescla uma leitura parcial de moedas/itens da Bolsa sem apagar itens lidos em outras abas.
pub fn merge_bag_state(
    existing: Option<AccountBagState>,
    account_id: Uuid,
    patch: &BagPatch,
    now: i64,
) -> AccountBagState {
    let mut state = existing.unwrap_or_else(|| AccountBagState::empty(account_id, now));
    state.updated_at = now;

    if let Some(pd) = patch.money_pokedollars {
        state.money_pokedollars = Some(pd);
    }
    if let Some(g) = patch.gems {
        state.gems = Some(g);
    }
    if let Some(d) = patch.diamonds {
        state.diamonds = Some(d);
    }

    for incoming in &patch.items {
        if incoming.item_id.trim().is_empty() && incoming.name.trim().is_empty() {
            continue;
        }
        let norm_id = if incoming.item_id.trim().is_empty() {
            incoming.name.trim().to_ascii_lowercase()
        } else {
            incoming.item_id.trim().to_ascii_lowercase()
        };
        let cat = if matches!(
            incoming.category.as_str(),
            "pokeballs" | "healing" | "berries" | "other"
        ) {
            incoming.category.clone()
        } else {
            categorize_bag_item(&norm_id, &incoming.name).to_string()
        };

        if let Some(existing_item) = state
            .items
            .iter_mut()
            .find(|it| it.item_id.eq_ignore_ascii_case(&norm_id))
        {
            if !incoming.name.trim().is_empty() {
                existing_item.name = incoming.name.trim().to_string();
            }
            existing_item.category = cat;
            existing_item.quantity = incoming.quantity;
        } else {
            state.items.push(BagItemEntry {
                item_id: norm_id,
                name: if incoming.name.trim().is_empty() {
                    incoming.item_id.trim().to_string()
                } else {
                    incoming.name.trim().to_string()
                },
                category: cat,
                quantity: incoming.quantity,
            });
        }
    }

    state.items.sort_by(|a, b| {
        bag_category_order(&a.category)
            .cmp(&bag_category_order(&b.category))
            .then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
    });

    state
}

fn extract_bag_patch(root: &Value, inner: &Value) -> Option<BagPatch> {
    let mut patch = BagPatch::default();
    let candidates = [
        inner.get("bag"),
        root.get("bag"),
        inner.get("inventory"),
        inner.get("me").and_then(|m| m.get("bag")),
        Some(inner),
    ];

    for cand_opt in candidates {
        let Some(cand) = cand_opt else {
            continue;
        };
        let Some(obj) = cand.as_object() else {
            continue;
        };
        let is_bag_obj = obj.contains_key("items")
            || obj.contains_key("moneyPokedollars")
            || obj.contains_key("money_pokedollars")
            || obj.contains_key("diamonds");

        if patch.money_pokedollars.is_none() {
            patch.money_pokedollars = first_u64(
                obj,
                &[
                    "moneyPokedollars",
                    "money_pokedollars",
                    "pokedollars",
                    "money",
                ],
            );
        }
        if patch.gems.is_none() && (is_bag_obj || obj.contains_key("gems")) {
            patch.gems = first_u64(obj, &["gems", "gemas"]);
        }
        if patch.diamonds.is_none() {
            patch.diamonds = first_u64(obj, &["diamonds", "diamantes"]);
        }

        if patch.items.is_empty() {
            if let Some(arr) = obj.get("items").and_then(Value::as_array) {
                for item in arr {
                    let Some(m) = item.as_object() else {
                        continue;
                    };
                    let item_id = first_string(m, &["itemId", "item_id", "id", "card"]);
                    let name = first_string(m, &["name", "label", "nm"]);
                    let Some(qty) = first_u64(m, &["quantity", "qty", "count", "amount", "n"])
                    else {
                        continue;
                    };
                    let Some(resolved_id) = item_id
                        .clone()
                        .or_else(|| name.clone().map(|n| n.to_ascii_lowercase()))
                    else {
                        continue;
                    };
                    let resolved_name = name.unwrap_or_else(|| resolved_id.clone());
                    let raw_cat = first_string(m, &["category", "cat"]).unwrap_or_default();
                    let category = if matches!(
                        raw_cat.as_str(),
                        "pokeballs" | "healing" | "berries" | "other"
                    ) {
                        raw_cat
                    } else {
                        categorize_bag_item(&resolved_id, &resolved_name).to_string()
                    };
                    patch.items.push(BagItemEntry {
                        item_id: resolved_id,
                        name: resolved_name,
                        category,
                        quantity: qty,
                    });
                }
            }
        }
    }

    if patch.is_empty() {
        None
    } else {
        Some(patch)
    }
}

/// Posição em `known` do mesmo Pokémon. O uid decide quando os dois lados têm; sem ele, vale a
/// mesma espécie com o nível mais próximo (e o mesmo shiny como desempate).
fn find_same_pokemon(mon: &PokemonSnapshot, known: &[PokemonSnapshot]) -> Option<usize> {
    if mon.uid.is_some() {
        if let Some(idx) = known.iter().position(|k| k.uid == mon.uid) {
            return Some(idx);
        }
    }
    known
        .iter()
        .enumerate()
        .filter(|(_, k)| {
            (mon.uid.is_none() || k.uid.is_none()) && k.species.eq_ignore_ascii_case(&mon.species)
        })
        .min_by_key(|(_, k)| (k.level.abs_diff(mon.level), k.is_shiny != mon.is_shiny))
        .map(|(idx, _)| idx)
}

/// Completa a leitura nova com o que só outra tela mostra (golpes no HUD, IVs e natureza no PC).
fn keep_known_details(mon: &mut PokemonSnapshot, prev: PokemonSnapshot) {
    mon.uid = mon.uid.take().or(prev.uid);
    mon.iv_pct = mon.iv_pct.or(prev.iv_pct);
    mon.ivs_json = mon.ivs_json.take().or(prev.ivs_json);
    mon.nature = mon.nature.take().or(prev.nature);
    if mon.moves.is_empty() {
        mon.moves = prev.moves;
    }
}

fn with_known_details(
    incoming: &[PokemonSnapshot],
    mut known: Vec<PokemonSnapshot>,
) -> Vec<PokemonSnapshot> {
    let mut out = incoming.to_vec();
    // Quem tem uid escolhe primeiro: o que sobra é candidato para quem não tem.
    let mut order: Vec<usize> = (0..out.len()).collect();
    order.sort_by_key(|&i| out[i].uid.is_none());
    for i in order {
        if let Some(idx) = find_same_pokemon(&out[i], &known) {
            let prev = known.swap_remove(idx);
            keep_known_details(&mut out[i], prev);
        }
    }
    out
}

/// Mescla uma atualização parcial em um `TrainerState` existente preservando campos já lidos.
pub fn merge_trainer_state(
    existing: Option<TrainerState>,
    account_id: Uuid,
    update: &ParsedPokeAfkUpdate,
    now: i64,
) -> Option<TrainerState> {
    if update.trainer_patch.is_none()
        && update.party.is_none()
        && update.pc.is_none()
        && update.current_hunt.is_none()
    {
        return None;
    }

    let mut state = existing.unwrap_or_else(|| TrainerState::empty(account_id, now));
    state.updated_at = now;

    if let Some(patch) = &update.trainer_patch {
        if let Some(ref name) = patch.trainer_name {
            state.trainer_name = Some(name.clone());
        }
        if let Some(level) = patch.trainer_level {
            state.trainer_level = Some(level);
        }
        if let Some(xp) = patch.trainer_xp {
            state.trainer_xp = Some(xp);
        }
        if let Some(vip) = patch.vip_active {
            state.vip_active = vip;
        }
        if let Some(ref badges) = patch.badges {
            state.badges = badges.clone();
        }
    }
    if let Some(party) = &update.party {
        if update.party_complete || party.len() > 1 || state.party.is_empty() {
            let mut known = std::mem::take(&mut state.party);
            known.extend(state.pc.iter().cloned());
            state.party = with_known_details(party, known);
        } else if let Some(active) = party.first() {
            // O HUD mostrou só o Pokémon principal: ele passa a ser o líder, sem apagar o time.
            let mut active = active.clone();
            if let Some(idx) = find_same_pokemon(&active, &state.party) {
                let prev = state.party.remove(idx);
                keep_known_details(&mut active, prev);
            }
            state.party.insert(0, active);
            state.party.truncate(6);
        }
        // Quem está no time saiu da caixa.
        let party_uids: HashSet<&str> = state
            .party
            .iter()
            .filter_map(|m| m.uid.as_deref())
            .collect();
        state
            .pc
            .retain(|m| m.uid.as_deref().is_none_or(|uid| !party_uids.contains(uid)));
    }
    if let Some(pc) = &update.pc {
        if pc.iter().any(|m| m.uid.is_some()) {
            // Leituras antigas, sem uid, não têm como ser reconciliadas (e incluíam membros do
            // time): saem assim que o PC é lido com identificador.
            state.pc.retain(|m| m.uid.is_some());
        }
        let pc_uids: HashSet<&str> = pc.iter().filter_map(|m| m.uid.as_deref()).collect();
        let (moved, party): (Vec<_>, Vec<_>) = std::mem::take(&mut state.party)
            .into_iter()
            .partition(|m| m.uid.as_deref().is_some_and(|uid| pc_uids.contains(uid)));
        state.party = party;

        if update.pc_complete {
            let mut known = std::mem::take(&mut state.pc);
            known.extend(moved);
            state.pc = with_known_details(pc, known);
        } else {
            // Página ou filtro: atualiza os visíveis e preserva os lidos em outras páginas.
            state.pc.extend(moved);
            for incoming in pc {
                let mut incoming = incoming.clone();
                match find_same_pokemon(&incoming, &state.pc) {
                    Some(idx)
                        if incoming.uid.is_some() || state.pc[idx].level == incoming.level =>
                    {
                        let prev = state.pc[idx].clone();
                        keep_known_details(&mut incoming, prev);
                        state.pc[idx] = incoming;
                    }
                    _ => state.pc.push(incoming),
                }
            }
        }
    }
    if let Some(hunt) = &update.current_hunt {
        let started_at = hunt
            .started_at
            .or_else(|| {
                state
                    .current_hunt
                    .as_ref()
                    .filter(|prev| {
                        prev.hunt_name.eq_ignore_ascii_case(&hunt.hunt_name)
                            && now - prev.updated_at <= HUNT_IDLE_GAP_SECS
                    })
                    .and_then(|prev| prev.started_at)
            })
            .or(Some(now));
        let mut merged_hunt = hunt.clone();
        merged_hunt.started_at = started_at;
        merged_hunt.updated_at = now;
        state.current_hunt = Some(merged_hunt);
    }

    Some(state)
}

fn normalize_transport(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "ws" | "websocket" => "ws".to_string(),
        "fetch" | "xhr" | "http" => "fetch".to_string(),
        "dom" => "dom".to_string(),
        other => other.to_string(),
    }
}

/// Decodifica Socket.IO (`42["event", data]` ou `42/nsp,["event", data]`) ou JSON puro.
fn decode_text_payload(raw: &str) -> Option<(Option<String>, Value)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Socket.IO event packet: "42[...]" ou "42/namespace,[...]"
    if let Some(rest) = trimmed.strip_prefix("42") {
        let json_part = if rest.starts_with('[') {
            rest
        } else {
            let idx = rest.find(",[")?;
            &rest[idx + 1..]
        };
        let arr: Vec<Value> = serde_json::from_str(json_part).ok()?;
        let event_name = arr.first().and_then(Value::as_str).map(String::from);
        let data = match arr.len() {
            0 => Value::Null,
            1 => Value::Object(Map::new()),
            2 => arr[1].clone(),
            _ => Value::Array(arr[1..].to_vec()),
        };
        return Some((event_name, data));
    }

    // Ignora frames de controle Engine.IO / Socket.IO ("0{...}", "40", "2", "3")
    if trimmed.starts_with('0') || trimmed == "40" || trimmed == "2" || trimmed == "3" {
        return None;
    }

    let val: Value = serde_json::from_str(trimmed).ok()?;
    Some((None, val))
}

fn infer_event_from_envelope(val: &Value) -> Option<String> {
    let obj = val.as_object()?;
    for key in [
        "t", "event", "type", "action", "cmd", "op", "channel", "name",
    ] {
        if let Some(s) = obj.get(key).and_then(Value::as_str) {
            if !s.trim().is_empty() {
                return Some(s.trim().to_string());
            }
        }
    }
    None
}

fn infer_event_from_url(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let path = parsed.path().trim_matches('/');
    if path.is_empty() {
        None
    } else {
        Some(path.to_string())
    }
}

fn unwrap_data_envelope(val: &Value) -> &Value {
    if let Some(obj) = val.as_object() {
        for key in ["data", "payload", "body", "result"] {
            if let Some(inner) = obj.get(key) {
                if inner.is_object() || inner.is_array() {
                    return inner;
                }
            }
        }
    }
    val
}

fn extract_trainer_patch(root: &Value, inner: &Value) -> Option<TrainerPatch> {
    let mut patch = TrainerPatch::default();

    let me_trainer = inner.get("me").and_then(|m| m.get("trainer"));
    let candidates = [
        (me_trainer, true),
        (inner.get("trainer"), true),
        (inner.get("player"), true),
        (inner.get("profile"), true),
        (inner.get("character"), true),
        (inner.get("user"), true),
        (inner.get("me"), true),
        (Some(inner), false),
        (Some(root), false),
    ];

    for (cand_opt, is_explicit_trainer_obj) in candidates {
        let Some(cand) = cand_opt else {
            continue;
        };
        let Some(obj) = cand.as_object() else {
            continue;
        };
        // Evita confundir um objeto de Pokémon isolado com o perfil do treinador.
        let looks_like_pokemon_only = !is_explicit_trainer_obj
            && (obj.contains_key("species")
                || obj.contains_key("pokemon")
                || obj.contains_key("pokedexId")
                || obj.contains_key("dex"))
            && !obj.contains_key("trainerName")
            && !obj.contains_key("trainerLevel")
            && !obj.contains_key("badges")
            && !obj.contains_key("vip")
            && !obj.contains_key("vipUntil")
            && !obj.contains_key("isVip");
        if looks_like_pokemon_only {
            continue;
        }

        if patch.trainer_name.is_none() {
            let name_keys: &[&str] = if is_explicit_trainer_obj {
                &[
                    "trainerName",
                    "trainer_name",
                    "username",
                    "nick",
                    "nickname",
                    "displayName",
                    "name",
                ]
            } else {
                &[
                    "trainerName",
                    "trainer_name",
                    "username",
                    "nick",
                    "nickname",
                    "displayName",
                ]
            };
            patch.trainer_name = first_string(obj, name_keys);
        }
        if patch.trainer_level.is_none() {
            patch.trainer_level = first_u32(
                obj,
                &["trainerLevel", "trainer_level", "level", "lvl", "lv", "nv"],
            );
        }
        if patch.trainer_xp.is_none() {
            patch.trainer_xp = first_u64(
                obj,
                &[
                    "trainerXp",
                    "trainer_xp",
                    "xp",
                    "exp",
                    "experience",
                    "totalXp",
                ],
            );
        }
        if patch.vip_active.is_none() {
            patch.vip_active = first_bool(
                obj,
                &[
                    "vip",
                    "isVip",
                    "vipActive",
                    "vip_active",
                    "hasVip",
                    "vipHint",
                ],
            )
            .or_else(|| {
                let until = first_u64(obj, &["vipUntil", "vipExpiresAt", "vip_until"])?;
                if until == 0 {
                    Some(false)
                } else {
                    let now_secs = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let until_secs = if until > 10_000_000_000 {
                        until / 1000
                    } else {
                        until
                    };
                    Some(until_secs > now_secs)
                }
            });
        }
        if patch.badges.is_none() {
            if let Some(arr) = obj
                .get("badges")
                .or_else(|| obj.get("insignias"))
                .and_then(Value::as_array)
            {
                let badges: Vec<String> = arr
                    .iter()
                    .filter_map(|item| {
                        item.as_str().map(String::from).or_else(|| {
                            item.as_object()
                                .and_then(|m| first_string(m, &["name", "id", "badge"]))
                        })
                    })
                    .collect();
                patch.badges = Some(badges);
            }
        }
    }

    if patch.is_empty() {
        None
    } else {
        Some(patch)
    }
}

fn extract_pokemon_collection(
    val: &Value,
    keys: &[&str],
    storage: &str,
) -> Option<Vec<PokemonSnapshot>> {
    let obj = val.as_object()?;
    for key in keys {
        if let Some(arr) = obj.get(*key).and_then(Value::as_array) {
            let parsed = parse_pokemon_array(arr, storage);
            if !parsed.is_empty() || arr.is_empty() {
                return Some(parsed);
            }
        }
    }
    // Verifica nested em `me` / `trainer` / `player`
    for parent_key in ["me", "trainer", "player", "profile", "character"] {
        if let Some(parent) = obj.get(parent_key).and_then(Value::as_object) {
            for key in keys {
                if let Some(arr) = parent.get(*key).and_then(Value::as_array) {
                    let parsed = parse_pokemon_array(arr, storage);
                    if !parsed.is_empty() || arr.is_empty() {
                        return Some(parsed);
                    }
                }
            }
        }
    }
    None
}

fn parse_pokemon_array(arr: &[Value], storage: &str) -> Vec<PokemonSnapshot> {
    let mut out = Vec::new();
    for (idx, item) in arr.iter().enumerate() {
        if let Some(mut mon) = parse_single_pokemon(item, storage) {
            if mon.slot.is_none() {
                mon.slot = Some((idx + 1) as u32);
            }
            out.push(mon);
        }
    }
    out
}

fn extract_species_name(obj: &Map<String, Value>) -> Option<String> {
    // O jogo mostra o apelido no lugar da espécie: o número da Pokédex, quando vem, decide.
    if let Some(sp) = first_u32(obj, &["dex"])
        .and_then(|d| u16::try_from(d).ok())
        .and_then(find_species_by_dex)
    {
        return Some(sp.name.clone());
    }
    first_string(
        obj,
        &[
            "species",
            "speciesName",
            "species_name",
            "pokemon",
            "pokemonName",
            "pokeName",
            "name",
        ],
    )
    .or_else(|| {
        first_u32(obj, &["dex", "dexId", "pokedexId", "speciesId"])
            .and_then(|d| u16::try_from(d).ok())
            .filter(|&d| d > 0)
            .map(species_name_for_dex)
    })
}

fn extract_nature_name(obj: &Map<String, Value>) -> Option<String> {
    if let Some(s) = first_string(obj, &["nature", "natureza", "nat"]) {
        return Some(s);
    }
    if let Some(idx) = first_u32(obj, &["nature", "nat"]) {
        if let Some(info) = ALL_NATURES.get(idx as usize) {
            return Some(info.name_en.to_string());
        }
    }
    None
}

fn parse_single_pokemon(val: &Value, storage: &str) -> Option<PokemonSnapshot> {
    let obj = val.as_object()?;
    let species = extract_species_name(obj)?;
    // Exige ao menos nível ou IVs ou natureza ou moves ou uid+dex para não pegar itens aleatórios.
    let level = first_u32(obj, &["level", "lvl", "lv", "nv"]);
    let iv_pct = extract_iv_pct(obj);
    let nature = extract_nature_name(obj);
    let has_moves = obj
        .get("moves")
        .or_else(|| obj.get("mvs"))
        .or_else(|| obj.get("attacks"))
        .is_some();
    if level.is_none() && iv_pct.is_none() && nature.is_none() && !has_moves {
        return None;
    }

    let nickname = first_string(obj, &["nickname", "nick", "apelido"])
        .or_else(|| first_string(obj, &["species"]))
        .filter(|n| !n.eq_ignore_ascii_case(&species));
    let ivs_json = obj
        .get("ivs")
        .filter(|v| v.is_object() || v.is_array())
        .and_then(|v| serde_json::to_string(v).ok());
    let is_shiny = first_bool(obj, &["isShiny", "is_shiny", "shiny", "sh", "s"]).unwrap_or(false);
    let slot = first_u32(obj, &["slot", "index", "position"]);
    let moves = extract_moves(obj);

    Some(PokemonSnapshot {
        uid: first_string(obj, &["uid"]),
        species,
        nickname,
        level: level.unwrap_or(1),
        iv_pct,
        ivs_json,
        nature,
        moves,
        is_shiny,
        slot,
        storage: storage.to_string(),
    })
}

fn extract_iv_pct(obj: &Map<String, Value>) -> Option<f64> {
    if let Some(pct) = first_f64(
        obj,
        &[
            "ivPct",
            "iv_pct",
            "ivPercent",
            "iv_percent",
            "ivTotalPct",
            "iv",
        ],
    ) {
        // Se vier em 0..=186 (soma dos 6 IVs de 0..31), converte para %
        if pct > 100.0 && pct <= 186.0 {
            return Some((pct / 186.0 * 100.0 * 10.0).round() / 10.0);
        }
        if (0.0..=100.0).contains(&pct) {
            return Some((pct * 10.0).round() / 10.0);
        }
    }
    if let Some(ivs_arr) = obj.get("ivs").and_then(Value::as_array) {
        let mut sum = 0.0;
        let mut count = 0usize;
        for v in ivs_arr.iter().take(6) {
            if let Some(n) = value_as_f64(v) {
                sum += n;
                count += 1;
            }
        }
        if count > 0 {
            let max_total = (count as f64) * 31.0;
            return Some(((sum / max_total) * 100.0 * 10.0).round() / 10.0);
        }
    }
    if let Some(ivs_obj) = obj.get("ivs").and_then(Value::as_object) {
        let mut sum = 0.0;
        let mut count = 0usize;
        for key in [
            "hp", "atk", "attack", "def", "defense", "spa", "spAtk", "sp_atk", "spd", "spDef",
            "sp_def", "spe", "speed",
        ] {
            if let Some(n) = ivs_obj.get(key).and_then(value_as_f64) {
                sum += n;
                count += 1;
            }
        }
        if count > 0 {
            let max_total = (count as f64) * 31.0;
            return Some(((sum / max_total) * 100.0 * 10.0).round() / 10.0);
        }
    }
    None
}

fn extract_moves(obj: &Map<String, Value>) -> Vec<PokemonMove> {
    let Some(arr) = obj
        .get("moves")
        .or_else(|| obj.get("attacks"))
        .or_else(|| obj.get("skills"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut moves = Vec::new();
    for item in arr {
        if let Some(name) = item.as_str() {
            if !name.trim().is_empty() {
                moves.push(PokemonMove {
                    name: name.trim().to_string(),
                    move_type: None,
                    power: None,
                    cooldown_secs: None,
                    is_aoe: false,
                });
            }
        } else if let Some(m) = item.as_object() {
            if let Some(name) = first_string(m, &["name", "move", "id"]) {
                moves.push(PokemonMove {
                    name,
                    move_type: first_string(m, &["type", "moveType", "element"]),
                    power: first_u32(m, &["power", "bp", "damage"]),
                    cooldown_secs: first_f64(m, &["cooldown", "cd", "cooldownSecs"]),
                    is_aoe: first_bool(m, &["isAoe", "aoe", "area"]).unwrap_or(false),
                });
            }
        }
    }
    moves
}

fn extract_current_hunt(
    val: &Value,
    event_lower: &str,
    captured_at: i64,
) -> Option<CurrentHuntSnapshot> {
    let obj = val.as_object()?;
    // pokeafk.io nativo: welcome/me -> me.inst.hunt ou entered -> { t: "entered", hunt }
    if let Some(inst_hunt) = obj
        .get("me")
        .and_then(|m| m.get("inst"))
        .and_then(|i| i.get("hunt"))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
    {
        return Some(CurrentHuntSnapshot {
            hunt_name: inst_hunt.trim().to_string(),
            map_name: None,
            xp_per_hour_real: None,
            kills_per_hour: None,
            started_at: None,
            updated_at: captured_at,
        });
    }
    if event_lower == "entered" {
        if let Some(h) = first_string(obj, &["hunt", "huntName", "name"]) {
            return Some(CurrentHuntSnapshot {
                hunt_name: h,
                map_name: None,
                xp_per_hour_real: None,
                kills_per_hour: None,
                started_at: Some(captured_at),
                updated_at: captured_at,
            });
        }
    }

    let hunt_obj = obj
        .get("currentHunt")
        .or_else(|| obj.get("current_hunt"))
        .or_else(|| obj.get("hunt"))
        .or_else(|| obj.get("analyzer"))
        .or_else(|| obj.get("s"))
        .and_then(Value::as_object)
        .or_else(|| {
            if event_lower.contains("hunt")
                || event_lower.contains("analyzer")
                || event_lower.contains("dom_inspect")
                || obj.contains_key("xpPerHour")
                || obj.contains_key("xp_per_hour")
            {
                Some(obj)
            } else {
                None
            }
        })?;

    let hunt_name = first_string(
        hunt_obj,
        &[
            "huntName",
            "hunt_name",
            "where",
            "zone",
            "mapName",
            "map_name",
            "location",
            "area",
            "name",
        ],
    );
    let xp_per_hour_real = first_f64(
        hunt_obj,
        &[
            "xpPerHour",
            "xp_per_hour",
            "xpHour",
            "xp_hour",
            "realXpPerHour",
            "measuredXpPerHour",
            "expPerHour",
        ],
    );
    let kills_per_hour = first_f64(
        hunt_obj,
        &[
            "killsPerHour",
            "kills_per_hour",
            "killsHour",
            "abatesPerHour",
            "kph",
        ],
    );
    if hunt_name.is_none() && xp_per_hour_real.is_none() && kills_per_hour.is_none() {
        return None;
    }

    Some(CurrentHuntSnapshot {
        hunt_name: hunt_name.unwrap_or_else(|| "Hunt ativa".to_string()),
        map_name: first_string(hunt_obj, &["mapName", "map_name", "map", "region"]),
        xp_per_hour_real,
        kills_per_hour,
        started_at: first_i64(hunt_obj, &["startedAt", "started_at"]),
        updated_at: captured_at,
    })
}

fn extract_encounters(val: &Value, event_lower: &str, url_lower: &str) -> Vec<ParsedEncounter> {
    let mut out = Vec::new();
    if let Some(arr) = val.as_array() {
        for item in arr {
            if let Some(enc) = parse_single_encounter(item, event_lower, url_lower) {
                out.push(enc);
            }
        }
        return out;
    }
    let Some(obj) = val.as_object() else {
        return out;
    };
    // Lista aninhada de eventos/encontros
    for key in ["encounters", "captures", "logs", "events"] {
        if let Some(arr) = obj.get(key).and_then(Value::as_array) {
            for item in arr {
                if let Some(enc) = parse_single_encounter(item, event_lower, url_lower) {
                    out.push(enc);
                }
            }
            if !out.is_empty() {
                return out;
            }
        }
    }
    if let Some(enc) = parse_single_encounter(val, event_lower, url_lower) {
        out.push(enc);
    }
    out
}

fn parse_single_encounter(
    val: &Value,
    event_lower: &str,
    url_lower: &str,
) -> Option<ParsedEncounter> {
    let obj = val.as_object()?;
    let target_obj = obj
        .get("pokemon")
        .or_else(|| obj.get("wild"))
        .or_else(|| obj.get("encounter"))
        .or_else(|| obj.get("e"))
        .and_then(Value::as_object)
        .unwrap_or(obj);

    let is_shiny = first_bool(target_obj, &["isShiny", "is_shiny", "shiny", "s"])
        .or_else(|| first_bool(obj, &["isShiny", "is_shiny", "shiny", "s"]))
        .unwrap_or(false)
        || event_lower.contains("shiny");

    let status_hint = first_string(
        obj,
        &["result", "status", "outcome", "kind", "event", "type", "t"],
    )
    .unwrap_or_default()
    .to_ascii_lowercase();
    let caught_bool = first_bool(obj, &["captured", "caught", "success", "ok"]);
    let fled_bool = first_bool(obj, &["fled", "escaped", "ran"]);

    let kind = if event_lower == "ball" || status_hint == "ball" {
        match caught_bool {
            Some(true) => Some(EncounterKind::Capture),
            Some(false) => Some(EncounterKind::Flee),
            None => None,
        }
    } else if is_shiny
        && !event_lower.contains("capture")
        && !event_lower.contains("catch")
        && !event_lower.contains("flee")
        && caught_bool != Some(true)
        && fled_bool != Some(true)
        && !status_hint.contains("captur")
        && !status_hint.contains("caught")
        && !status_hint.contains("flee")
        && !status_hint.contains("fled")
    {
        Some(EncounterKind::Shiny)
    } else if fled_bool == Some(true)
        || event_lower.contains("flee")
        || event_lower.contains("fled")
        || event_lower.contains("escape")
        || status_hint.contains("flee")
        || status_hint.contains("fled")
        || status_hint.contains("escape")
        || status_hint.contains("fug")
    {
        Some(EncounterKind::Flee)
    } else if caught_bool == Some(true)
        || event_lower.contains("capture")
        || event_lower.contains("catch")
        || event_lower.contains("caught")
        || url_lower.contains("/capture")
        || url_lower.contains("/catch")
        || status_hint.contains("captur")
        || status_hint.contains("catch")
        || status_hint.contains("caught")
    {
        Some(EncounterKind::Capture)
    } else if is_shiny {
        Some(EncounterKind::Shiny)
    } else {
        None
    }?;

    // Evita confundir anúncio de Mercado (tem preço) com encontro selvagem.
    if obj.contains_key("price")
        || obj.contains_key("pricePokedollars")
        || obj.contains_key("priceGems")
        || event_lower.contains("market")
        || url_lower.contains("market")
    {
        return None;
    }

    let species = extract_species_name(target_obj)
        .or_else(|| extract_species_name(obj))
        .or_else(|| {
            if is_shiny {
                Some("Pokémon Shiny".to_string())
            } else {
                None
            }
        })?;

    let level = first_u32(target_obj, &["level", "lvl", "lv", "nv"])
        .or_else(|| first_u32(obj, &["level", "lvl", "lv", "nv"]));
    let iv_pct = extract_iv_pct(target_obj).or_else(|| extract_iv_pct(obj));
    let nature = extract_nature_name(target_obj).or_else(|| extract_nature_name(obj));
    let ball = first_string(obj, &["ball", "pokeball", "ballType", "ball_name"]);
    let location = first_string(obj, &["location", "map", "zone", "hunt", "area"]);

    let sanitized_meta = serde_json::to_string(&sanitize_json_value(val)).ok();
    Some(ParsedEncounter {
        kind,
        species,
        level,
        iv_pct,
        nature,
        ball,
        location,
        is_shiny,
        raw_meta_json: sanitized_meta,
    })
}

fn extract_market_listings(val: &Value, event_lower: &str, url_lower: &str) -> Vec<MarketListing> {
    let is_market_context = event_lower.contains("market")
        || event_lower.contains("auction")
        || event_lower.contains("listing")
        || event_lower.contains("offer")
        || url_lower.contains("market")
        || url_lower.contains("auction")
        || url_lower.contains("listing");

    let mut out = Vec::new();
    if let Some(arr) = val.as_array() {
        for item in arr {
            if let Some(listing) = parse_market_listing(item, is_market_context) {
                out.push(listing);
            }
        }
        return out;
    }

    let Some(obj) = val.as_object() else {
        return out;
    };

    for key in [
        "list", "listings", "market", "auctions", "offers", "items", "results",
    ] {
        if let Some(arr) = obj.get(key).and_then(Value::as_array) {
            for item in arr {
                if let Some(listing) = parse_market_listing(item, true) {
                    out.push(listing);
                }
            }
            if !out.is_empty() {
                return out;
            }
        }
    }

    if is_market_context {
        if let Some(listing) = parse_market_listing(val, true) {
            out.push(listing);
        }
    }

    out
}

fn parse_market_listing(val: &Value, is_market_context: bool) -> Option<MarketListing> {
    let obj = val.as_object()?;
    let poke_obj = obj
        .get("mon")
        .or_else(|| obj.get("pokemon"))
        .or_else(|| obj.get("poke"))
        .and_then(Value::as_object)
        .unwrap_or(obj);

    let currency = first_string(obj, &["currency", "coinType", "priceType"])
        .unwrap_or_default()
        .to_ascii_lowercase();

    let mut price_pokedollars = first_u64(
        obj,
        &[
            "pricePokedollars",
            "price_pokedollars",
            "pokedollars",
            "money",
            "coins",
            "gold",
        ],
    )
    .filter(|&v| v > 0);
    let mut price_gems = first_u64(
        obj,
        &[
            "priceGems",
            "price_gems",
            "gems",
            "gemPrice",
            "gem_price",
            "diamonds",
        ],
    )
    .filter(|&v| v > 0);

    if let Some(generic_price) =
        first_u64(obj, &["price", "cost", "value", "amount"]).filter(|&v| v > 0)
    {
        if currency.contains("gem") || currency.contains("diam") {
            if price_gems.is_none() {
                price_gems = Some(generic_price);
            }
        } else if price_pokedollars.is_none() {
            price_pokedollars = Some(generic_price);
        }
    }

    if price_pokedollars.is_none() && price_gems.is_none() {
        return None;
    }
    if !is_market_context
        && !obj.contains_key("seller")
        && !obj.contains_key("pokemon")
        && !obj.contains_key("mon")
    {
        return None;
    }

    let species = extract_species_name(poke_obj).or_else(|| extract_species_name(obj))?;

    let level = first_u32(poke_obj, &["level", "lvl", "lv", "nv"])
        .or_else(|| first_u32(obj, &["level", "lvl", "lv", "nv"]));
    let iv_pct = extract_iv_pct(poke_obj).or_else(|| extract_iv_pct(obj));
    let is_shiny = first_bool(poke_obj, &["isShiny", "is_shiny", "shiny", "sh", "s"])
        .or_else(|| first_bool(obj, &["isShiny", "is_shiny", "shiny", "sh", "s"]))
        .unwrap_or(false);
    let seller = first_string(obj, &["seller", "sellerName", "seller_name", "owner"]);
    let listing_id = first_string(obj, &["id", "_id", "listingId", "listing_id"])
        .or_else(|| first_u64(obj, &["id", "listingId"]).map(|v| v.to_string()));

    Some(MarketListing {
        species,
        level,
        iv_pct,
        is_shiny,
        price_pokedollars,
        price_gems,
        seller,
        listing_id,
    })
}

fn first_string(obj: &Map<String, Value>, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(s) = obj.get(*key).and_then(Value::as_str) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn first_u32(obj: &Map<String, Value>, keys: &[&str]) -> Option<u32> {
    for key in keys {
        if let Some(v) = obj.get(*key) {
            if let Some(n) = v.as_u64().and_then(|x| u32::try_from(x).ok()) {
                return Some(n);
            }
            if let Some(s) = v.as_str().and_then(|x| x.trim().parse::<u32>().ok()) {
                return Some(s);
            }
        }
    }
    None
}

fn first_u64(obj: &Map<String, Value>, keys: &[&str]) -> Option<u64> {
    for key in keys {
        if let Some(v) = obj.get(*key) {
            if let Some(n) = v.as_u64() {
                return Some(n);
            }
            if let Some(f) = v.as_f64().filter(|x| x.is_finite() && *x >= 0.0) {
                return Some(f.round() as u64);
            }
            if let Some(s) = v.as_str().and_then(|x| x.trim().parse::<u64>().ok()) {
                return Some(s);
            }
        }
    }
    None
}

fn first_i64(obj: &Map<String, Value>, keys: &[&str]) -> Option<i64> {
    for key in keys {
        if let Some(v) = obj.get(*key) {
            if let Some(n) = v.as_i64() {
                return Some(n);
            }
        }
    }
    None
}

fn first_f64(obj: &Map<String, Value>, keys: &[&str]) -> Option<f64> {
    for key in keys {
        if let Some(v) = obj.get(*key).and_then(value_as_f64) {
            return Some(v);
        }
    }
    None
}

fn value_as_f64(v: &Value) -> Option<f64> {
    if let Some(n) = v.as_f64().filter(|x| x.is_finite()) {
        return Some(n);
    }
    v.as_str()
        .and_then(|s| s.trim().replace(',', ".").parse::<f64>().ok())
        .filter(|x| x.is_finite())
}

fn first_bool(obj: &Map<String, Value>, keys: &[&str]) -> Option<bool> {
    for key in keys {
        if let Some(v) = obj.get(*key) {
            if let Some(b) = v.as_bool() {
                return Some(b);
            }
            if let Some(n) = v.as_i64() {
                return Some(n != 0);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_socketio_frames_and_ignores_control_packets() {
        // Ping/pong e handshake Engine.IO são ignorados
        assert!(parse_incoming_payload(r#"{"transport":"ws","payload":"2"}"#).is_none());
        assert!(parse_incoming_payload(r#"{"transport":"ws","payload":"3"}"#).is_none());
        assert!(parse_incoming_payload(r#"{"transport":"ws","payload":"40"}"#).is_none());

        // Frame Socket.IO 42["trainer_sync", {...}] com trainer, party, pc e currentHunt
        let frame = r#"42["trainer_sync",{"trainer":{"name":"Red","level":120,"xp":9876543,"vip":true,"badges":["Boulder","Cascade"]},"party":[{"species":"Blastoise","level":133,"iv":88.5,"nature":"Modest","isShiny":false,"moves":[{"name":"Surf","type":"water","power":95,"cooldown":1.8,"isAoe":true}]}],"pc":[{"species":"Gengar","level":105,"iv":92.0,"isShiny":true}],"currentHunt":{"huntName":"Magcargo","mapName":"Mt. Ember","xpPerHour":1250000,"killsPerHour":1385}}]"#;
        let raw = json!({
            "transport": "ws",
            "payload": frame,
            "capturedAt": 1_700_000_500i64
        })
        .to_string();

        let parsed = parse_incoming_payload(&raw).expect("deveria decodificar frame 42");
        assert_eq!(parsed.transport, "ws");
        assert_eq!(parsed.event_name, "trainer_sync");
        assert!(parsed.has_domain_data());

        let trainer = parsed.trainer_patch.expect("trainer_patch");
        assert_eq!(trainer.trainer_name.as_deref(), Some("Red"));
        assert_eq!(trainer.trainer_level, Some(120));
        assert_eq!(trainer.trainer_xp, Some(9_876_543));
        assert_eq!(trainer.vip_active, Some(true));
        assert_eq!(
            trainer.badges,
            Some(vec!["Boulder".to_string(), "Cascade".to_string()])
        );

        let party = parsed.party.expect("party");
        assert_eq!(party.len(), 1);
        assert_eq!(party[0].species, "Blastoise");
        assert_eq!(party[0].level, 133);
        assert_eq!(party[0].storage, "party");
        assert_eq!(party[0].moves.len(), 1);
        assert!(party[0].moves[0].is_aoe);

        let pc = parsed.pc.expect("pc");
        assert_eq!(pc.len(), 1);
        assert_eq!(pc[0].species, "Gengar");
        assert!(pc[0].is_shiny);
        assert_eq!(pc[0].storage, "pc");

        let hunt = parsed.current_hunt.expect("current_hunt");
        assert_eq!(hunt.hunt_name, "Magcargo");
        assert_eq!(hunt.xp_per_hour_real, Some(1_250_000.0));
        assert_eq!(hunt.kills_per_hour, Some(1385.0));

        // Frame Socket.IO com namespace: 42/game,[...]
        let nsp_raw = json!({
            "transport": "ws",
            "payload": r#"42/game,["shiny_spawn",{"species":"Rayquaza","level":150,"isShiny":true}]"#,
            "capturedAt": 1_700_000_600i64
        })
        .to_string();
        let nsp_parsed = parse_incoming_payload(&nsp_raw).expect("namespace frame");
        assert_eq!(nsp_parsed.event_name, "shiny_spawn");
        assert_eq!(nsp_parsed.encounters.len(), 1);
        assert_eq!(nsp_parsed.encounters[0].kind, EncounterKind::Shiny);
        assert!(nsp_parsed.encounters[0].is_shiny);
    }

    #[test]
    fn parses_capture_flee_and_market_listings_from_fetch_and_ws() {
        // Captura
        let cap_raw = json!({
            "transport": "fetch",
            "url": "https://pokeafk.io/api/capture",
            "payload": {
                "captured": true,
                "pokemon": { "species": "Dragonite", "level": 90, "iv": 91.2, "nature": "Adamant" },
                "ball": "Ultra Ball",
                "location": "Cerulean Cave"
            },
            "capturedAt": 100
        })
        .to_string();
        let cap = parse_incoming_payload(&cap_raw).unwrap();
        assert_eq!(cap.encounters.len(), 1);
        assert_eq!(cap.encounters[0].kind, EncounterKind::Capture);
        assert_eq!(cap.encounters[0].species, "Dragonite");
        assert_eq!(cap.encounters[0].ball.as_deref(), Some("Ultra Ball"));

        // Fuga
        let flee_raw = json!({
            "transport": "ws",
            "event": "wild_flee",
            "payload": {
                "fled": true,
                "species": "Abra",
                "level": 18
            },
            "capturedAt": 101
        })
        .to_string();
        let flee = parse_incoming_payload(&flee_raw).unwrap();
        assert_eq!(flee.encounters.len(), 1);
        assert_eq!(flee.encounters[0].kind, EncounterKind::Flee);
        assert_eq!(flee.encounters[0].species, "Abra");

        // Mercado (₽ e gemas) não deve ser classificado como encontro selvagem
        let market_raw = json!({
            "transport": "fetch",
            "url": "https://pokeafk.io/api/market/listings",
            "payload": {
                "listings": [
                    {
                        "id": "m1",
                        "pokemon": { "species": "Charizard", "level": 140, "iv": 89.0, "isShiny": true },
                        "pricePokedollars": 850000,
                        "seller": "Blue"
                    },
                    {
                        "id": "m2",
                        "species": "Mewtwo",
                        "level": 150,
                        "price": 400,
                        "currency": "gems",
                        "seller": "Lance"
                    }
                ]
            },
            "capturedAt": 102
        })
        .to_string();
        let market = parse_incoming_payload(&market_raw).unwrap();
        assert!(market.encounters.is_empty());
        assert_eq!(market.market_listings.len(), 2);
        assert_eq!(market.market_listings[0].species, "Charizard");
        assert_eq!(market.market_listings[0].price_pokedollars, Some(850_000));
        assert!(market.market_listings[0].is_shiny);
        assert_eq!(market.market_listings[1].species, "Mewtwo");
        assert_eq!(market.market_listings[1].price_gems, Some(400));
    }

    #[test]
    fn recursively_sanitizes_tokens_passwords_emails_jwt_cookies_and_auth() {
        let input = json!({
            "accessToken": "secret_tok_123",
            "password": "my-password",
            "userEmail": "player@example.com",
            "jwt": "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTYifQ.signaturepart",
            "cookie": "sid=abc123",
            "authorization": "Bearer supersecrettokenvalue",
            "nested": {
                "publicSpecies": "Pikachu",
                "authHeader": "xyz",
                "payloadSample": "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTYifQ.signaturepart",
                "headerSample": "Bearer anothersecrettoken12345",
                "contactField": "trainer@pokeafk.io",
                "note": "Contato do jogador trainer@pokeafk.io verificado"
            }
        });

        let sanitized = sanitize_json_value(&input);
        assert_eq!(sanitized["accessToken"], "[REDIGIDO]");
        assert_eq!(sanitized["password"], "[REDIGIDO]");
        assert_eq!(sanitized["userEmail"], "[REDIGIDO]");
        assert_eq!(sanitized["jwt"], "[REDIGIDO]");
        assert_eq!(sanitized["cookie"], "[REDIGIDO]");
        assert_eq!(sanitized["authorization"], "[REDIGIDO]");
        assert_eq!(sanitized["nested"]["publicSpecies"], "Pikachu");
        assert_eq!(sanitized["nested"]["authHeader"], "[REDIGIDO]");
        assert_eq!(sanitized["nested"]["payloadSample"], "[REDIGIDO:jwt]");
        assert_eq!(sanitized["nested"]["headerSample"], "[REDIGIDO:bearer]");
        assert_eq!(sanitized["nested"]["contactField"], "[REDIGIDO:email]");
        assert!(!sanitized["nested"]["note"]
            .as_str()
            .unwrap()
            .contains("trainer@pokeafk.io"));
    }

    #[test]
    fn parses_real_pokeafk_welcome_market_ball_and_hunt_frames() {
        let future_vip_ms: u64 = 4_102_444_800_000; // ano 2100
        let welcome_raw = json!({
            "transport": "ws",
            "event": "welcome",
            "payload": {
                "t": "welcome",
                "you": 42,
                "me": {
                    "name": "gonez",
                    "trainer": { "lv": 159, "xp": 6_200_000 },
                    "vipUntil": future_vip_ms,
                    "badges": ["boulder", "cascade", "thunder"],
                    "party": [
                        { "uid": "u1", "dex": 65, "lv": 149, "ivs": [31, 10, 20, 31, 25, 31], "nature": "Modest", "shiny": false },
                        { "uid": "u2", "dex": 105, "lv": 120, "ivs": [25, 31, 22, 12, 18, 24], "nature": 3, "shiny": false },
                        { "uid": "u3", "dex": 131, "lv": 115, "ivs": [30, 20, 28, 30, 29, 21], "nature": "Calm", "shiny": false },
                        { "uid": "u4", "dex": 138, "lv": 90, "ivs": [20, 15, 25, 28, 22, 19], "nature": "Timid", "shiny": true }
                    ],
                    "box": [
                        { "uid": "b1", "dex": 445, "lv": 100, "ivs": [31, 31, 31, 20, 25, 31], "nature": "Jolly", "shiny": false }
                    ],
                    "inst": { "hunt": "Cerulean Cave", "copy": 1 }
                }
            },
            "capturedAt": 200
        })
        .to_string();

        let parsed = parse_incoming_payload(&welcome_raw).expect("welcome deve ser parseado");
        assert_eq!(parsed.event_name, "welcome");
        let patch = parsed.trainer_patch.as_ref().expect("trainer patch");
        assert_eq!(patch.trainer_name.as_deref(), Some("gonez"));
        assert_eq!(patch.trainer_level, Some(159));
        assert_eq!(patch.trainer_xp, Some(6_200_000));
        assert_eq!(patch.vip_active, Some(true));
        assert_eq!(patch.badges.as_ref().map(Vec::len), Some(3));

        let party = parsed.party.as_ref().expect("party");
        assert_eq!(party.len(), 4);
        assert_eq!(party[0].species, "Alakazam");
        assert_eq!(party[0].level, 149);
        assert_eq!(party[0].nature.as_deref(), Some("Modest"));
        assert!((party[0].iv_pct.unwrap() - 79.6).abs() < 0.2);
        assert_eq!(party[1].species, "Marowak");
        assert_eq!(party[1].nature.as_deref(), Some("Adamant"));
        assert_eq!(party[2].species, "Lapras");
        assert_eq!(party[3].species, "Omanyte");
        assert!(party[3].is_shiny);

        let pc = parsed.pc.as_ref().expect("box");
        assert_eq!(pc.len(), 1);
        assert_eq!(pc[0].species, "Garchomp");
        assert_eq!(pc[0].storage, "pc");

        let hunt = parsed.current_hunt.as_ref().expect("inst hunt");
        assert_eq!(hunt.hunt_name, "Cerulean Cave");

        // marketMons com b.list + mon + price + gems
        let market_raw = json!({
            "transport": "ws",
            "event": "marketMons",
            "payload": {
                "t": "marketMons",
                "list": [
                    {
                        "id": "mk-77",
                        "seller": "Red",
                        "price": 1_200_000,
                        "gems": 50,
                        "mon": { "dex": 94, "lv": 130, "ivs": [31, 31, 31, 31, 31, 31], "shiny": true }
                    }
                ]
            },
            "capturedAt": 201
        })
        .to_string();
        let market = parse_incoming_payload(&market_raw).expect("marketMons");
        assert_eq!(market.market_listings.len(), 1);
        assert_eq!(market.market_listings[0].species, "Gengar");
        assert_eq!(market.market_listings[0].level, Some(130));
        assert_eq!(market.market_listings[0].iv_pct, Some(100.0));
        assert!(market.market_listings[0].is_shiny);
        assert_eq!(market.market_listings[0].price_pokedollars, Some(1_200_000));
        assert_eq!(market.market_listings[0].price_gems, Some(50));

        // ball capture enriquecido com wild
        let ball_raw = json!({
            "transport": "ws",
            "event": "ball",
            "payload": {
                "t": "ball",
                "from": 42,
                "to": 999,
                "ok": true,
                "ball": "ultra-ball",
                "wild": { "dex": 129, "lv": 45, "s": true }
            },
            "capturedAt": 202
        })
        .to_string();
        let ball = parse_incoming_payload(&ball_raw).expect("ball");
        assert_eq!(ball.encounters.len(), 1);
        assert_eq!(ball.encounters[0].kind, EncounterKind::Capture);
        assert_eq!(ball.encounters[0].species, "Magikarp");
        assert_eq!(ball.encounters[0].level, Some(45));
        assert!(ball.encounters[0].is_shiny);
        assert_eq!(ball.encounters[0].ball.as_deref(), Some("ultra-ball"));
    }

    #[test]
    fn parses_dom_bag_currencies_and_merges_items_across_tabs() {
        let acc = Uuid::new_v4();

        // 1. Leitura DOM com moedas + aba de Pokébolas
        let dom_balls = json!({
            "transport": "dom",
            "event": "dom_inspect",
            "payload": {
                "trainerName": "Ash",
                "trainerLevel": 159,
                "bag": {
                    "moneyPokedollars": 208_115_224u64,
                    "gems": 21u64,
                    "diamonds": 4u64,
                    "items": [
                        { "itemId": "ultra-ball", "name": "Ultra Ball", "quantity": 1075 },
                        { "itemId": "afk-ball", "name": "AFK Ball", "quantity": 45 }
                    ]
                }
            },
            "capturedAt": 1000
        })
        .to_string();

        let parsed1 = parse_incoming_payload(&dom_balls).expect("dom bag parse");
        assert!(parsed1.has_domain_data());
        let patch1 = parsed1.bag_patch.expect("bag_patch 1");
        assert_eq!(patch1.money_pokedollars, Some(208_115_224));
        assert_eq!(patch1.gems, Some(21));
        assert_eq!(patch1.diamonds, Some(4));
        assert_eq!(patch1.items.len(), 2);
        assert_eq!(patch1.items[0].category, "pokeballs");
        assert_eq!(patch1.items[0].quantity, 1075);

        let state1 = merge_bag_state(None, acc, &patch1, 1000);
        assert_eq!(state1.items.len(), 2);

        // 2. Usuário muda para aba de Cura na Bolsa (Pokébolas não estão mais visíveis no DOM)
        let dom_heal = json!({
            "transport": "dom",
            "event": "dom_inspect",
            "payload": {
                "bag": {
                    "moneyPokedollars": 208_200_000u64,
                    "items": [
                        { "itemId": "hyper-potion", "name": "Hiperpoção", "quantity": 320 },
                        { "itemId": "revive", "name": "Reviver", "quantity": 18 },
                        { "itemId": "oran-berry", "name": "Oran Berry", "quantity": 55 }
                    ]
                }
            },
            "capturedAt": 1020
        })
        .to_string();
        let parsed2 = parse_incoming_payload(&dom_heal).expect("dom heal parse");
        let patch2 = parsed2.bag_patch.expect("bag_patch 2");
        let state2 = merge_bag_state(Some(state1), acc, &patch2, 1020);

        // Preserva Pokébolas anteriores + adiciona cura e frutas + atualiza ₽ mantendo gems/diamonds
        assert_eq!(state2.money_pokedollars, Some(208_200_000));
        assert_eq!(state2.gems, Some(21));
        assert_eq!(state2.diamonds, Some(4));
        assert_eq!(state2.items.len(), 5);
        assert_eq!(
            state2
                .items
                .iter()
                .find(|i| i.item_id == "ultra-ball")
                .map(|i| i.quantity),
            Some(1075)
        );
        assert_eq!(
            state2
                .items
                .iter()
                .find(|i| i.item_id == "hyper-potion")
                .map(|i| (i.category.as_str(), i.quantity)),
            Some(("healing", 320))
        );
        assert_eq!(
            state2
                .items
                .iter()
                .find(|i| i.item_id == "oran-berry")
                .map(|i| (i.category.as_str(), i.quantity)),
            Some(("berries", 55))
        );
    }

    fn dom_update(payload: Value) -> ParsedPokeAfkUpdate {
        let raw = json!({
            "transport": "dom", "url": "https://pokeafk.io/", "event": "dom_inspect",
            "payload": payload.to_string(), "capturedAt": 1
        });
        parse_incoming_payload(&raw.to_string()).expect("payload do DOM")
    }

    fn merge(state: Option<TrainerState>, payload: Value, now: i64) -> TrainerState {
        merge_trainer_state(state, Uuid::nil(), &dom_update(payload), now).expect("estado")
    }

    fn names(mons: &[PokemonSnapshot]) -> Vec<&str> {
        mons.iter().map(|m| m.species.as_str()).collect()
    }

    #[test]
    fn sprite_dex_decides_species_and_keeps_nickname() {
        let state = merge(
            None,
            json!({"partyComplete": true, "party": [
                {"species": "TANQUE", "dex": 9, "level": 133},
                {"species": "NIDORAN", "dex": 32, "level": 5},
                {"species": "GENGAR", "dex": 94, "level": 90}
            ]}),
            1,
        );
        assert_eq!(names(&state.party), ["Blastoise", "Nidoran♂", "Gengar"]);
        assert_eq!(state.party[0].nickname.as_deref(), Some("TANQUE"));
        assert_eq!(state.party[2].nickname, None);
    }

    #[test]
    fn hud_party_keeps_details_read_on_other_screens() {
        // PC aberto: IVs, natureza e uid de todos. Duas Magikarp iguais na espécie.
        let state = merge(
            None,
            json!({"partyComplete": true, "party": [
                {"uid": "a", "species": "BLASTOISE", "level": 133, "ivPct": 80.0, "nature": "Modest",
                 "moves": [{"name": "SURF"}]},
                {"uid": "b", "species": "MAGIKARP", "level": 5, "ivPct": 10.0},
                {"uid": "c", "species": "MAGIKARP", "level": 50, "ivPct": 90.0}
            ]}),
            1,
        );
        // No HUD o líder (agora a Magikarp Nv. 50) vem sem uid; os demais, com uid.
        let state = merge(
            Some(state),
            json!({"partyComplete": true, "party": [
                {"species": "MAGIKARP", "level": 50, "moves": [{"name": "FLAIL"}]},
                {"uid": "a", "species": "BLASTOISE", "level": 134},
                {"uid": "b", "species": "MAGIKARP", "level": 5}
            ]}),
            2,
        );
        let uids: Vec<_> = state.party.iter().map(|m| m.uid.as_deref()).collect();
        assert_eq!(uids, [Some("c"), Some("a"), Some("b")]);
        assert_eq!(state.party[0].iv_pct, Some(90.0));
        assert_eq!(state.party[0].moves[0].name, "FLAIL");
        assert_eq!(state.party[1].level, 134);
        assert_eq!(state.party[1].nature.as_deref(), Some("Modest"));
        assert_eq!(state.party[1].moves[0].name, "SURF");
        assert_eq!(state.party[2].level, 5);
    }

    #[test]
    fn active_pokemon_alone_becomes_leader_without_dropping_the_team() {
        let state = merge(
            None,
            json!({"partyComplete": true, "party": [
                {"species": "BLASTOISE", "level": 133}, {"species": "GENGAR", "level": 90}
            ]}),
            1,
        );
        let state = merge(
            Some(state),
            json!({"party": [{"species": "GENGAR", "level": 90}]}),
            2,
        );
        assert_eq!(names(&state.party), ["GENGAR", "BLASTOISE"]);
    }

    #[test]
    fn pc_reading_reconciles_by_uid() {
        let mut state = TrainerState::empty(Uuid::nil(), 0);
        // Resíduo de versões antigas: sem uid.
        state.pc = merge(
            None,
            json!({"pc": [{"species": "PIDGEOT", "level": 40}]}),
            1,
        )
        .pc;

        for level in 50..60 {
            state = merge(
                Some(state),
                json!({"pcComplete": false, "pc": [{"uid": "p", "species": "PIDGEOT", "level": level}]}),
                level,
            );
        }
        assert_eq!(state.pc.len(), 1);
        assert_eq!(state.pc[0].level, 59);

        // Outra página soma; levar para o time tira da caixa; caixa completa remove vendidos.
        state = merge(
            Some(state),
            json!({"pcComplete": false, "pc": [{"uid": "z", "species": "ZUBAT", "level": 3}]}),
            70,
        );
        assert_eq!(state.pc.len(), 2);
        state = merge(
            Some(state),
            json!({"partyComplete": true, "party": [{"uid": "p", "species": "PIDGEOT", "level": 59}]}),
            71,
        );
        assert_eq!(names(&state.pc), ["ZUBAT"]);
        state = merge(Some(state), json!({"pcComplete": true, "pc": []}), 72);
        assert!(state.pc.is_empty());
        assert_eq!(state.party.len(), 1);
    }

    #[test]
    fn hunt_start_is_not_reused_after_a_long_gap() {
        let hunt =
            json!({"currentHunt": {"huntName": "Magcargo · Burned Tower", "xpPerHour": 1e6}});
        let started = |s: &TrainerState| s.current_hunt.as_ref().unwrap().started_at;
        let state = merge(None, hunt.clone(), 1_000);
        let state = merge(Some(state), hunt.clone(), 1_300);
        assert_eq!(started(&state), Some(1_000));
        let state = merge(Some(state), hunt, 1_300 + 36_000);
        assert_eq!(started(&state), Some(37_300));
    }

    #[test]
    fn vip_can_be_turned_off() {
        let state = merge(None, json!({"trainerLevel": 9, "vip": true}), 1);
        assert!(state.vip_active);
        assert!(!merge(Some(state), json!({"trainerLevel": 9, "vip": false}), 2).vip_active);
    }
}
