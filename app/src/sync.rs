//! Motor de sincronização de controles (`⇆ Sincronizar`) para a Grade 2×2.
//!
//! Mantém o estado de Líder/Seguidoras dentro do mesmo grupo de jogo, aplica a trava de
//! segurança pura em Rust (e replicada em JS na origem e no destino), normaliza coordenadas
//! proporcionais em `[0.0, 1.0]` e gera os scripts da ponte WebKit (`idleHubSync`).

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Nome do `WKScriptMessageHandler` registrado no `WKUserContentController` de cada `WKWebView`
/// de jogo (`window.webkit.messageHandlers.idleHubSync.postMessage(...)`).
pub const SYNC_MESSAGE_HANDLER_NAME: &str = "idleHubSync";

/// Palavras sensíveis bloqueadas por padrão para evitar compras, vendas, trocas, envios ou
/// exclusões acidentais durante a sincronização de controles.
pub const DEFAULT_SAFETY_BLOCKED_TERMS: &[&str] = &[
    "comprar",
    "vender",
    "anunciar",
    "anuncio",
    "trocar",
    "enviar",
    "pagar",
    "confirmar",
    "buy",
    "sell",
    "trade",
    "send",
    "pay",
    "confirm",
    "market",
    "checkout",
    "delete",
    "excluir",
    "apagar",
    "remover",
    "depositar",
    "sacar",
    "transferir",
];

/// Limite máximo absoluto para deltas de rolagem recebidos do JS.
const MAX_WHEEL_DELTA: f64 = 4000.0;

pub fn default_safety_blocked_terms() -> Vec<String> {
    DEFAULT_SAFETY_BLOCKED_TERMS
        .iter()
        .map(|term| (*term).to_string())
        .collect()
}

/// Papel de uma conta na sincronização de controles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncRole {
    Off,
    Leader,
    Follower,
}

impl SyncRole {
    pub const fn as_js_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Leader => "leader",
            Self::Follower => "follower",
        }
    }
}

/// Evento normalizado elegível para replicação proporcional do Líder para as Seguidoras.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SyncEvent {
    PrimaryClick {
        nx: f64,
        ny: f64,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        ctrl: bool,
    },
    Wheel {
        nx: f64,
        ny: f64,
        delta_x: f64,
        delta_y: f64,
        #[serde(default)]
        delta_mode: u32,
    },
    ShortcutKey {
        key: String,
        code: String,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        ctrl: bool,
    },
}

/// Mensagem JSON enviada pela ponte `SYNC_BRIDGE_JS` via `idleHubSync`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SyncBridgeMessage {
    PrimaryClick {
        nx: f64,
        ny: f64,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        ctrl: bool,
    },
    Wheel {
        nx: f64,
        ny: f64,
        delta_x: f64,
        delta_y: f64,
        #[serde(default)]
        delta_mode: u32,
    },
    ShortcutKey {
        key: String,
        code: String,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        ctrl: bool,
    },
    Blocked {
        #[serde(default)]
        reason: String,
    },
}

impl SyncBridgeMessage {
    pub fn into_sync_event(self) -> Option<SyncEvent> {
        match self {
            Self::PrimaryClick {
                nx,
                ny,
                shift,
                alt,
                ctrl,
            } => Some(SyncEvent::PrimaryClick {
                nx,
                ny,
                shift,
                alt,
                ctrl,
            }),
            Self::Wheel {
                nx,
                ny,
                delta_x,
                delta_y,
                delta_mode,
            } => Some(SyncEvent::Wheel {
                nx,
                ny,
                delta_x,
                delta_y,
                delta_mode,
            }),
            Self::ShortcutKey {
                key,
                code,
                shift,
                alt,
                ctrl,
            } => Some(SyncEvent::ShortcutKey {
                key,
                code,
                shift,
                alt,
                ctrl,
            }),
            Self::Blocked { .. } => None,
        }
    }
}

pub fn parse_bridge_message(raw_json: &str) -> Result<SyncBridgeMessage, String> {
    serde_json::from_str::<SyncBridgeMessage>(raw_json)
        .map_err(|err| format!("payload idleHubSync inválido: {err}"))
}

/// Resultado de reconciliar a lista de seguidoras com as contas ativas na grade do grupo.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RefreshSyncOutcome {
    pub still_active: bool,
    pub removed_account_ids: Vec<Uuid>,
    pub added_follower_ids: Vec<Uuid>,
}

/// Máquina de estados pura da sincronização de controles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputSyncState {
    pub leader_account_id: Option<Uuid>,
    pub group_id: Option<Uuid>,
    pub follower_ids: Vec<Uuid>,
    pub safety_blocked_terms: Vec<String>,
    pub synced_events_count: u64,
    pub blocked_events_count: u64,
    pub last_deactivation_reason: Option<String>,
    pub last_blocked_reason: Option<String>,
}

impl Default for InputSyncState {
    fn default() -> Self {
        Self::new()
    }
}

impl InputSyncState {
    pub fn new() -> Self {
        Self {
            leader_account_id: None,
            group_id: None,
            follower_ids: Vec::new(),
            safety_blocked_terms: default_safety_blocked_terms(),
            synced_events_count: 0,
            blocked_events_count: 0,
            last_deactivation_reason: None,
            last_blocked_reason: None,
        }
    }

    pub fn is_active(&self) -> bool {
        self.leader_account_id.is_some() && self.group_id.is_some() && !self.follower_ids.is_empty()
    }

    pub fn role_for(&self, account_id: Uuid) -> SyncRole {
        if !self.is_active() {
            return SyncRole::Off;
        }
        if self.leader_account_id == Some(account_id) {
            SyncRole::Leader
        } else if self.follower_ids.contains(&account_id) {
            SyncRole::Follower
        } else {
            SyncRole::Off
        }
    }

    /// Ativa a sincronização com `leader_id` no `group_id` informado.
    /// Remove duplicatas e o próprio líder da lista de seguidores; exige ao menos 1 seguidora.
    pub fn activate(
        &mut self,
        leader_id: Uuid,
        group_id: Uuid,
        followers: Vec<Uuid>,
    ) -> Result<(), String> {
        let mut seen = HashSet::new();
        let mut clean_followers = Vec::new();
        for id in followers {
            if id != leader_id && seen.insert(id) {
                clean_followers.push(id);
            }
        }
        if clean_followers.is_empty() {
            return Err(
                "Para sincronizar controles, abra ao menos 2 contas do mesmo grupo na grade 2×2."
                    .to_string(),
            );
        }
        self.leader_account_id = Some(leader_id);
        self.group_id = Some(group_id);
        self.follower_ids = clean_followers;
        self.last_deactivation_reason = None;
        Ok(())
    }

    /// Desativa a sincronização e retorna todos os `account_id`s que estavam participando
    /// (líder + seguidoras) para reset imediato de `window.__idleHubSyncRole = 'off'`.
    pub fn deactivate(&mut self, reason: impl Into<String>) -> Vec<Uuid> {
        let mut affected = Vec::new();
        if let Some(leader) = self.leader_account_id.take() {
            affected.push(leader);
        }
        affected.append(&mut self.follower_ids);
        self.group_id = None;
        self.last_deactivation_reason = Some(reason.into());
        affected
    }

    /// Atualiza as seguidoras de acordo com as contas elegíveis do mesmo grupo visíveis na grade.
    /// Desativa automaticamente se o líder sair da grade ou se não restarem seguidoras.
    pub fn refresh_followers(
        &mut self,
        active_group_grid_account_ids: &[Uuid],
    ) -> RefreshSyncOutcome {
        if !self.is_active() {
            return RefreshSyncOutcome::default();
        }
        let Some(leader_id) = self.leader_account_id else {
            return RefreshSyncOutcome::default();
        };

        if !active_group_grid_account_ids.contains(&leader_id) {
            let removed = self.deactivate("Conta líder saiu da grade ativa.");
            return RefreshSyncOutcome {
                still_active: false,
                removed_account_ids: removed,
                added_follower_ids: Vec::new(),
            };
        }

        let mut seen = HashSet::new();
        let mut next_followers = Vec::new();
        for &id in active_group_grid_account_ids {
            if id != leader_id && seen.insert(id) {
                next_followers.push(id);
            }
        }

        if next_followers.is_empty() {
            let removed = self.deactivate("Nenhuma conta seguidora restante na grade.");
            return RefreshSyncOutcome {
                still_active: false,
                removed_account_ids: removed,
                added_follower_ids: Vec::new(),
            };
        }

        let prev_set: HashSet<Uuid> = self.follower_ids.iter().copied().collect();
        let next_set: HashSet<Uuid> = next_followers.iter().copied().collect();

        let removed_account_ids = self
            .follower_ids
            .iter()
            .copied()
            .filter(|id| !next_set.contains(id))
            .collect();
        let added_follower_ids = next_followers
            .iter()
            .copied()
            .filter(|id| !prev_set.contains(id))
            .collect();

        self.follower_ids = next_followers;
        RefreshSyncOutcome {
            still_active: true,
            removed_account_ids,
            added_follower_ids,
        }
    }

    pub fn record_synced_event(&mut self) {
        self.synced_events_count = self.synced_events_count.saturating_add(1);
    }

    pub fn record_blocked_event(&mut self, reason: impl Into<String>) {
        self.blocked_events_count = self.blocked_events_count.saturating_add(1);
        let reason_str = reason.into();
        if !reason_str.trim().is_empty() {
            self.last_blocked_reason = Some(reason_str);
        }
    }
}

/// Remove acentos comuns e converte para minúsculas para comparação robusta da trava de segurança.
fn fold_diacritic(ch: char) -> char {
    match ch {
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' | 'Á' | 'À' | 'Â' | 'Ã' | 'Ä' | 'Å' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'u',
        'ç' | 'Ç' => 'c',
        'ñ' | 'Ñ' => 'n',
        'ý' | 'ÿ' | 'Ý' => 'y',
        other => other,
    }
}

/// Extrai tokens normalizados (minúsculos, sem acentos), separando pontuação e limites camelCase.
fn extract_normalized_tokens(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut prev_was_lower = false;

    for raw_ch in text.chars() {
        let is_upper = raw_ch.is_uppercase();
        let folded = fold_diacritic(raw_ch);
        if folded.is_alphanumeric() {
            if is_upper && prev_was_lower && !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            for lower in folded.to_lowercase() {
                current.push(lower);
            }
            prev_was_lower = raw_ch.is_lowercase();
        } else {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            prev_was_lower = false;
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

/// Verifica se o texto (rótulo de botão, `aria-label`, `title`, etc.) contém um termo sensível.
///
/// A comparação é insensível a maiúsculas/minúsculas e acentos, respeitando fronteiras de palavra
/// (incluindo camelCase e hífens/sublinhados) para evitar falsos positivos como `"display"` ou `"play"`.
pub fn is_sensitive_action_text(text: &str, blocked_terms: &[String]) -> bool {
    let tokens = extract_normalized_tokens(text);
    if tokens.is_empty() {
        return false;
    }
    let joined = tokens.join(" ");

    for term in blocked_terms {
        let term_tokens = extract_normalized_tokens(term);
        if term_tokens.is_empty() {
            continue;
        }
        if term_tokens.len() == 1 {
            let needle = &term_tokens[0];
            let matched = tokens.iter().any(|tok| {
                tok == needle || (needle.len() >= 4 && tok.starts_with(needle.as_str()))
            });
            if matched {
                return true;
            }
        } else {
            let phrase = term_tokens.join(" ");
            if joined == phrase
                || joined.starts_with(&format!("{phrase} "))
                || joined.ends_with(&format!(" {phrase}"))
                || joined.contains(&format!(" {phrase} "))
            {
                return true;
            }
        }
    }
    false
}

/// Retorna `true` se o elemento DOM é editável (campo de texto, seleção, contentEditable ou role
/// de entrada) e portanto nunca deve receber ou emitir eventos sincronizados.
pub fn is_editable_tag(tag_name: &str, is_content_editable: bool, role: Option<&str>) -> bool {
    if is_content_editable {
        return true;
    }
    let upper = tag_name.trim().to_ascii_uppercase();
    if matches!(upper.as_str(), "INPUT" | "TEXTAREA" | "SELECT" | "OPTION") {
        return true;
    }
    if let Some(role) = role {
        let lower_role = role.trim().to_ascii_lowercase();
        if matches!(
            lower_role.as_str(),
            "textbox" | "searchbox" | "combobox" | "spinbutton" | "listbox"
        ) {
            return true;
        }
    }
    false
}

/// Retorna `true` para teclas puramente modificadoras ou inválidas que não devem ser replicadas.
pub fn is_ignored_shortcut_key(key: &str, code: &str) -> bool {
    let k = key.trim();
    let c = code.trim();
    if (k.is_empty() && key != " ") || k.len() > 32 || c.len() > 32 {
        return true;
    }
    if key.chars().any(|ch| ch.is_control()) || code.chars().any(|ch| ch.is_control()) {
        return true;
    }
    matches!(
        k,
        "Shift"
            | "Control"
            | "Alt"
            | "Meta"
            | "CapsLock"
            | "NumLock"
            | "ScrollLock"
            | "OS"
            | "Dead"
            | "Process"
            | "Unidentified"
    )
}

/// Valida e normaliza um `SyncEvent`, garantindo coordenadas em `[0.0, 1.0]` e valores finitos.
pub fn validate_and_normalize_event(event: SyncEvent) -> Option<SyncEvent> {
    match event {
        SyncEvent::PrimaryClick {
            nx,
            ny,
            shift,
            alt,
            ctrl,
        } => {
            if !nx.is_finite() || !ny.is_finite() {
                return None;
            }
            Some(SyncEvent::PrimaryClick {
                nx: nx.clamp(0.0, 1.0),
                ny: ny.clamp(0.0, 1.0),
                shift,
                alt,
                ctrl,
            })
        }
        SyncEvent::Wheel {
            nx,
            ny,
            delta_x,
            delta_y,
            delta_mode,
        } => {
            if !nx.is_finite()
                || !ny.is_finite()
                || !delta_x.is_finite()
                || !delta_y.is_finite()
                || (delta_x == 0.0 && delta_y == 0.0)
            {
                return None;
            }
            Some(SyncEvent::Wheel {
                nx: nx.clamp(0.0, 1.0),
                ny: ny.clamp(0.0, 1.0),
                delta_x: delta_x.clamp(-MAX_WHEEL_DELTA, MAX_WHEEL_DELTA),
                delta_y: delta_y.clamp(-MAX_WHEEL_DELTA, MAX_WHEEL_DELTA),
                delta_mode: delta_mode.min(2),
            })
        }
        SyncEvent::ShortcutKey {
            key,
            code,
            shift,
            alt,
            ctrl,
        } => {
            if is_ignored_shortcut_key(&key, &code) {
                return None;
            }
            Some(SyncEvent::ShortcutKey {
                key,
                code,
                shift,
                alt,
                ctrl,
            })
        }
    }
}

/// `WKUserScript` leve injetado em `AtDocumentStart` (`forMainFrameOnly = true`) em todas as
/// `WKWebView`s de jogo. Fica completamente inativo enquanto `window.__idleHubSyncRole !== 'leader'`.
pub const SYNC_BRIDGE_JS: &str = r#"(function() {
  if (window.__idleHubSyncInstalled) { return; }
  window.__idleHubSyncInstalled = true;
  window.__idleHubSyncRole = window.__idleHubSyncRole || 'off';
  window.__idleHubSyncBlockedTerms = window.__idleHubSyncBlockedTerms || [];
  window.__idleHubReplaying = false;

  function normalizeText(str) {
    if (!str) { return ''; }
    try {
      return String(str)
        .normalize('NFD')
        .replace(/[\u0300-\u036f]/g, '');
    } catch (_) {
      return String(str);
    }
  }

  function extractTokens(str) {
    var norm = normalizeText(str);
    if (!norm) { return []; }
    var splitCamel = norm.replace(/([a-z0-9])([A-Z])/g, '$1 $2').toLowerCase();
    return splitCamel.split(/[^a-z0-9]+/).filter(Boolean);
  }

  function matchSensitiveTerm(text, terms) {
    if (!text || !Array.isArray(terms) || terms.length === 0) { return null; }
    var tokens = extractTokens(text);
    if (tokens.length === 0) { return null; }
    var joined = tokens.join(' ');
    for (var i = 0; i < terms.length; i++) {
      var rawTerm = terms[i];
      var tTokens = extractTokens(rawTerm);
      if (tTokens.length === 0) { continue; }
      if (tTokens.length === 1) {
        var needle = tTokens[0];
        for (var j = 0; j < tokens.length; j++) {
          var tok = tokens[j];
          if (tok === needle || (needle.length >= 4 && tok.indexOf(needle) === 0)) {
            return rawTerm;
          }
        }
      } else {
        var phrase = tTokens.join(' ');
        if (
          joined === phrase ||
          joined.indexOf(phrase + ' ') === 0 ||
          joined.lastIndexOf(' ' + phrase) === joined.length - phrase.length - 1 ||
          joined.indexOf(' ' + phrase + ' ') !== -1
        ) {
          return rawTerm;
        }
      }
    }
    return null;
  }

  function isEditableElement(el) {
    if (!el || el.nodeType !== 1) { return false; }
    if (el.isContentEditable) { return true; }
    var tag = (el.tagName || '').toUpperCase();
    if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || tag === 'OPTION') {
      if (tag === 'INPUT') {
        var t = (el.getAttribute('type') || 'text').toLowerCase();
        if (t === 'button' || t === 'submit' || t === 'reset') {
          return false;
        }
      }
      return true;
    }
    var role = (el.getAttribute('role') || '').trim().toLowerCase();
    if (
      role === 'textbox' ||
      role === 'searchbox' ||
      role === 'combobox' ||
      role === 'spinbutton' ||
      role === 'listbox'
    ) {
      return true;
    }
    return false;
  }

  function isChatContainer(el) {
    var cur = el;
    var depth = 0;
    while (cur && cur.nodeType === 1 && depth < 6) {
      var meta = [
        cur.id || '',
        typeof cur.className === 'string' ? cur.className : '',
        cur.getAttribute('data-testid') || '',
        cur.getAttribute('aria-label') || ''
      ].join(' ');
      var tokens = extractTokens(meta);
      for (var i = 0; i < tokens.length; i++) {
        if (tokens[i] === 'chat' || tokens[i] === 'chatbox' || tokens[i] === 'chatinput') {
          return true;
        }
      }
      cur = cur.parentElement;
      depth++;
    }
    return false;
  }

  function isEditableOrChat(el) {
    if (!el || el.nodeType !== 1) { return false; }
    if (isEditableElement(el)) { return true; }
    var cur = el.parentElement;
    var depth = 0;
    while (cur && cur.nodeType === 1 && depth < 4) {
      if (cur.isContentEditable) { return true; }
      cur = cur.parentElement;
      depth++;
    }
    return isChatContainer(el);
  }

  function inspectSensitiveElement(el, terms) {
    if (!el || el.nodeType !== 1) { return null; }
    var interactive = el.closest
      ? (el.closest('button, a, [role="button"], [type="submit"], input[type="button"], input[type="submit"]') || el)
      : el;
    var candidates = [
      interactive.getAttribute ? interactive.getAttribute('aria-label') : '',
      interactive.getAttribute ? interactive.getAttribute('title') : '',
      interactive.getAttribute ? interactive.getAttribute('data-action') : '',
      interactive.getAttribute ? interactive.getAttribute('name') : '',
      typeof interactive.value === 'string' ? interactive.value : '',
      interactive.innerText || interactive.textContent || ''
    ];
    for (var i = 0; i < candidates.length; i++) {
      var text = candidates[i];
      if (text && text.length <= 240) {
        var matched = matchSensitiveTerm(text, terms);
        if (matched) { return matched; }
      }
    }
    return null;
  }

  function postToHub(payload) {
    try {
      var handlers = window.webkit && window.webkit.messageHandlers;
      if (handlers && handlers.idleHubSync) {
        handlers.idleHubSync.postMessage(JSON.stringify(payload));
      }
    } catch (_) {}
  }

  window.__idleHubSyncHelpers = {
    extractTokens: extractTokens,
    matchSensitiveTerm: matchSensitiveTerm,
    isEditableElement: isEditableElement,
    isEditableOrChat: isEditableOrChat,
    inspectSensitiveElement: inspectSensitiveElement,
    postToHub: postToHub
  };

  window.addEventListener('click', function(e) {
    if (window.__idleHubSyncRole !== 'leader' || window.__idleHubReplaying || !e.isTrusted) {
      return;
    }
    if (e.button !== 0 || e.metaKey) {
      return;
    }
    var target = e.target && e.target.nodeType === 1 ? e.target : null;
    if (target) {
      var matched = inspectSensitiveElement(target, window.__idleHubSyncBlockedTerms);
      if (matched) {
        postToHub({ type: 'blocked', reason: 'Ação sensível bloqueada: "' + matched + '"' });
        return;
      }
      if (isEditableOrChat(target)) {
        postToHub({ type: 'blocked', reason: 'Clique em campo editável ou chat bloqueado' });
        return;
      }
    }
    var w = window.innerWidth || 1;
    var h = window.innerHeight || 1;
    var nx = Math.max(0, Math.min(1, e.clientX / w));
    var ny = Math.max(0, Math.min(1, e.clientY / h));
    postToHub({
      type: 'primary_click',
      nx: nx,
      ny: ny,
      shift: !!e.shiftKey,
      alt: !!e.altKey,
      ctrl: !!e.ctrlKey
    });
  }, true);

  window.addEventListener('wheel', function(e) {
    if (window.__idleHubSyncRole !== 'leader' || window.__idleHubReplaying || !e.isTrusted) {
      return;
    }
    if (e.deltaX === 0 && e.deltaY === 0) {
      return;
    }
    var w = window.innerWidth || 1;
    var h = window.innerHeight || 1;
    var nx = Math.max(0, Math.min(1, e.clientX / w));
    var ny = Math.max(0, Math.min(1, e.clientY / h));
    postToHub({
      type: 'wheel',
      nx: nx,
      ny: ny,
      delta_x: e.deltaX,
      delta_y: e.deltaY,
      delta_mode: e.deltaMode || 0
    });
  }, { capture: true, passive: true });

  var IGNORED_KEYS = {
    Shift: 1, Control: 1, Alt: 1, Meta: 1,
    CapsLock: 1, NumLock: 1, ScrollLock: 1,
    OS: 1, Dead: 1, Process: 1, Unidentified: 1
  };

  window.addEventListener('keydown', function(e) {
    if (window.__idleHubSyncRole !== 'leader' || window.__idleHubReplaying || !e.isTrusted) {
      return;
    }
    if (e.metaKey || !e.key || IGNORED_KEYS[e.key]) {
      return;
    }
    var activeEl = document.activeElement;
    var targetEl = e.target && e.target.nodeType === 1 ? e.target : null;
    if (isEditableOrChat(activeEl) || isEditableOrChat(targetEl)) {
      postToHub({ type: 'blocked', reason: 'Atalho de teclado bloqueado em campo editável ou chat' });
      return;
    }
    postToHub({
      type: 'shortcut_key',
      key: String(e.key),
      code: String(e.code || ''),
      shift: !!e.shiftKey,
      alt: !!e.altKey,
      ctrl: !!e.ctrlKey
    });
  }, true);
})();"#;

/// Gera script para atualizar dinamicamente o papel (`off`, `leader`, `follower`) e a lista de
/// palavras bloqueadas sem recarregar a página.
pub fn build_set_role_js(role: SyncRole, blocked_terms: &[String]) -> String {
    let role_json = serde_json::to_string(role.as_js_str()).unwrap_or_else(|_| "\"off\"".into());
    let terms_json = serde_json::to_string(blocked_terms).unwrap_or_else(|_| "[]".into());
    format!(
        "(function(){{window.__idleHubSyncRole={role_json};window.__idleHubSyncBlockedTerms={terms_json};}})();"
    )
}

/// Gera script de replay proporcional para uma `WKWebView` seguidora.
/// Revalida a trava de segurança e o bloqueio de campos editáveis/chat no DOM de destino
/// antes de disparar qualquer evento sintético, mantendo `window.__idleHubReplaying = true`.
pub fn build_replay_event_js(event: &SyncEvent, blocked_terms: &[String]) -> String {
    let event_json = serde_json::to_string(event).unwrap_or_else(|_| "null".into());
    let terms_json = serde_json::to_string(blocked_terms).unwrap_or_else(|_| "[]".into());
    format!(
        r#"(function(ev, terms) {{
  if (!ev) {{ return; }}
  var helpers = window.__idleHubSyncHelpers;
  if (!helpers) {{ return; }}
  window.__idleHubReplaying = true;
  try {{
    if (ev.type === 'primary_click') {{
      var x = Math.round(ev.nx * (window.innerWidth || 1));
      var y = Math.round(ev.ny * (window.innerHeight || 1));
      var target = document.elementFromPoint(x, y);
      if (!target) {{ return; }}
      var matched = helpers.inspectSensitiveElement(target, terms);
      if (matched) {{
        helpers.postToHub({{ type: 'blocked', reason: 'Ação sensível bloqueada na seguidora: "' + matched + '"' }});
        return;
      }}
      if (helpers.isEditableOrChat(target)) {{
        helpers.postToHub({{ type: 'blocked', reason: 'Clique bloqueado em campo editável/chat na seguidora' }});
        return;
      }}
      var common = {{
        bubbles: true,
        cancelable: true,
        composed: true,
        view: window,
        clientX: x,
        clientY: y,
        button: 0,
        shiftKey: !!ev.shift,
        altKey: !!ev.alt,
        ctrlKey: !!ev.ctrl
      }};
      if (typeof PointerEvent === 'function') {{
        target.dispatchEvent(new PointerEvent('pointerdown', Object.assign({{ buttons: 1, pointerId: 1, pointerType: 'mouse', isPrimary: true }}, common)));
      }}
      target.dispatchEvent(new MouseEvent('mousedown', Object.assign({{ buttons: 1 }}, common)));
      if (typeof PointerEvent === 'function') {{
        target.dispatchEvent(new PointerEvent('pointerup', Object.assign({{ buttons: 0, pointerId: 1, pointerType: 'mouse', isPrimary: true }}, common)));
      }}
      target.dispatchEvent(new MouseEvent('mouseup', Object.assign({{ buttons: 0 }}, common)));
      target.dispatchEvent(new MouseEvent('click', Object.assign({{ buttons: 0 }}, common)));
    }} else if (ev.type === 'wheel') {{
      var wx = Math.round(ev.nx * (window.innerWidth || 1));
      var wy = Math.round(ev.ny * (window.innerHeight || 1));
      var wTarget = document.elementFromPoint(wx, wy) || document.scrollingElement || document.body;
      if (!wTarget) {{ return; }}
      wTarget.dispatchEvent(new WheelEvent('wheel', {{
        bubbles: true,
        cancelable: true,
        composed: true,
        view: window,
        clientX: wx,
        clientY: wy,
        deltaX: ev.delta_x,
        deltaY: ev.delta_y,
        deltaMode: ev.delta_mode || 0
      }}));
    }} else if (ev.type === 'shortcut_key') {{
      var active = document.activeElement;
      if (helpers.isEditableOrChat(active)) {{
        helpers.postToHub({{ type: 'blocked', reason: 'Atalho bloqueado em campo editável/chat na seguidora' }});
        return;
      }}
      var kTarget = (active && active !== document.body) ? active : (document.body || document.documentElement || window);
      var kInit = {{
        key: ev.key,
        code: ev.code,
        shiftKey: !!ev.shift,
        altKey: !!ev.alt,
        ctrlKey: !!ev.ctrl,
        bubbles: true,
        cancelable: true,
        composed: true
      }};
      kTarget.dispatchEvent(new KeyboardEvent('keydown', kInit));
      kTarget.dispatchEvent(new KeyboardEvent('keyup', kInit));
    }}
  }} finally {{
    window.__idleHubReplaying = false;
  }}
}})({event_json}, {terms_json});"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_machine_activates_refreshes_and_auto_disables() {
        let mut state = InputSyncState::new();
        let g1 = Uuid::new_v4();
        let a1 = Uuid::new_v4();
        let a2 = Uuid::new_v4();
        let a3 = Uuid::new_v4();

        assert!(!state.is_active());
        assert_eq!(state.role_for(a1), SyncRole::Off);

        // Exige ao menos 1 seguidora diferente do líder.
        assert!(state.activate(a1, g1, vec![a1]).is_err());
        assert!(!state.is_active());

        // Ativação com 2 seguidoras.
        state.activate(a1, g1, vec![a1, a2, a3, a2]).unwrap();
        assert!(state.is_active());
        assert_eq!(state.role_for(a1), SyncRole::Leader);
        assert_eq!(state.role_for(a2), SyncRole::Follower);
        assert_eq!(state.role_for(a3), SyncRole::Follower);
        assert_eq!(state.follower_ids, vec![a2, a3]);

        // Remover 1 seguidora mantém sincronização ativa com a restante.
        let outcome = state.refresh_followers(&[a1, a3]);
        assert!(outcome.still_active);
        assert_eq!(outcome.removed_account_ids, vec![a2]);
        assert_eq!(state.role_for(a2), SyncRole::Off);
        assert_eq!(state.role_for(a3), SyncRole::Follower);

        // Remover a última seguidora desativa automaticamente.
        let outcome = state.refresh_followers(&[a1]);
        assert!(!outcome.still_active);
        assert!(!state.is_active());
        assert!(outcome.removed_account_ids.contains(&a1));
        assert!(outcome.removed_account_ids.contains(&a3));

        // Reativa e testa saída do líder -> desativa automaticamente.
        state.activate(a1, g1, vec![a2, a3]).unwrap();
        state.record_blocked_event("Ação sensível: comprar");
        assert_eq!(state.blocked_events_count, 1);
        assert_eq!(
            state.last_blocked_reason.as_deref(),
            Some("Ação sensível: comprar")
        );
        let outcome = state.refresh_followers(&[a2, a3]);
        assert!(!outcome.still_active);
        assert!(!state.is_active());
        assert_eq!(state.role_for(a1), SyncRole::Off);

        // Desativação explícita retorna todos os afetados
        state.activate(a1, g1, vec![a2, a3]).unwrap();
        let affected = state.deactivate("usuário desligou");
        assert!(!state.is_active());
        assert_eq!(affected, vec![a1, a2, a3]);
        assert_eq!(
            state.last_deactivation_reason.as_deref(),
            Some("usuário desligou")
        );
    }

    #[test]
    fn safety_filter_blocks_sensitive_terms_and_avoids_false_positives() {
        let terms = default_safety_blocked_terms();

        // Bloqueios esperados (PT-BR, EN, maiúsculas, acentos, camelCase, hífens)
        assert!(is_sensitive_action_text("Comprar agora", &terms));
        assert!(is_sensitive_action_text("VENDER ITEM", &terms));
        assert!(is_sensitive_action_text("Anunciar no Mercado", &terms));
        assert!(is_sensitive_action_text("Anúncio rápido", &terms));
        assert!(is_sensitive_action_text("Confirmar troca", &terms));
        assert!(is_sensitive_action_text("Enviar presente", &terms));
        assert!(is_sensitive_action_text("Transferir ₽ 5.000", &terms));
        assert!(is_sensitive_action_text("btn-checkout-primary", &terms));
        assert!(is_sensitive_action_text("buyItem", &terms));
        assert!(is_sensitive_action_text("Pay $5", &terms));
        assert!(is_sensitive_action_text("Excluir personagem", &terms));
        assert!(is_sensitive_action_text("Market Listing", &terms));
        assert!(is_sensitive_action_text("Sacar tudo", &terms));

        // Falsos positivos evitados
        assert!(!is_sensitive_action_text("Display settings", &terms));
        assert!(!is_sensitive_action_text("Play game", &terms));
        assert!(!is_sensitive_action_text("Atacar", &terms));
        assert!(!is_sensitive_action_text("Caçar Pokémon", &terms));
        assert!(!is_sensitive_action_text("Avançar rota", &terms));
        assert!(!is_sensitive_action_text("", &terms));
    }

    #[test]
    fn editable_tag_and_event_validation_rules() {
        assert!(is_editable_tag("input", false, None));
        assert!(is_editable_tag("TEXTAREA", false, None));
        assert!(is_editable_tag("select", false, None));
        assert!(is_editable_tag("div", true, None));
        assert!(is_editable_tag("div", false, Some("textbox")));
        assert!(!is_editable_tag("button", false, Some("button")));
        assert!(!is_editable_tag("canvas", false, None));

        // Coordenadas normalizadas e clamping
        let click = validate_and_normalize_event(SyncEvent::PrimaryClick {
            nx: 1.5,
            ny: -0.2,
            shift: false,
            alt: false,
            ctrl: false,
        })
        .unwrap();
        assert_eq!(
            click,
            SyncEvent::PrimaryClick {
                nx: 1.0,
                ny: 0.0,
                shift: false,
                alt: false,
                ctrl: false,
            }
        );
        assert!(validate_and_normalize_event(SyncEvent::PrimaryClick {
            nx: f64::NAN,
            ny: 0.5,
            shift: false,
            alt: false,
            ctrl: false,
        })
        .is_none());

        // Wheel delta zero é rejeitado e deltas extremos são limitados
        assert!(validate_and_normalize_event(SyncEvent::Wheel {
            nx: 0.5,
            ny: 0.5,
            delta_x: 0.0,
            delta_y: 0.0,
            delta_mode: 0,
        })
        .is_none());
        let wheel = validate_and_normalize_event(SyncEvent::Wheel {
            nx: 2.0,
            ny: -1.0,
            delta_x: 99_999.0,
            delta_y: -99_999.0,
            delta_mode: 9,
        })
        .unwrap();
        assert_eq!(
            wheel,
            SyncEvent::Wheel {
                nx: 1.0,
                ny: 0.0,
                delta_x: MAX_WHEEL_DELTA,
                delta_y: -MAX_WHEEL_DELTA,
                delta_mode: 2,
            }
        );

        // Teclas modificadoras puras são rejeitadas
        assert!(validate_and_normalize_event(SyncEvent::ShortcutKey {
            key: "Shift".into(),
            code: "ShiftLeft".into(),
            shift: true,
            alt: false,
            ctrl: false,
        })
        .is_none());

        assert!(validate_and_normalize_event(SyncEvent::ShortcutKey {
            key: " ".into(),
            code: "Space".into(),
            shift: false,
            alt: false,
            ctrl: false,
        })
        .is_some());
    }

    #[test]
    fn js_generators_escape_and_include_safety_recheck() {
        let terms = default_safety_blocked_terms();
        let role_js = build_set_role_js(SyncRole::Leader, &terms);
        assert!(role_js.contains("__idleHubSyncRole=\"leader\""));
        assert!(role_js.contains("\"comprar\""));

        let replay_js = build_replay_event_js(
            &SyncEvent::PrimaryClick {
                nx: 0.42,
                ny: 0.73,
                shift: false,
                alt: false,
                ctrl: false,
            },
            &terms,
        );
        assert!(replay_js.contains("__idleHubReplaying = true"));
        assert!(replay_js.contains("inspectSensitiveElement"));
        assert!(replay_js.contains("elementFromPoint"));
    }
}
