(function () {
  "use strict";

  var UI_HANDLER = "idleHubPokeAfkUi";
  var TAB_ORDER = ["hunts", "calculator", "farm_xp", "radar", "bag", "lives", "history", "guide", "diagnostic"];
  var activeTab = "hunts";
  try {
    var savedTab = window.localStorage && window.localStorage.getItem("pokeafk_active_tab");
    if (savedTab && TAB_ORDER.indexOf(savedTab) !== -1) {
      activeTab = savedTab;
    }
  } catch (_e) {}
  var registeredTabs = {};
  var state = {
    dock_mode: "main",
    diagnostic_enabled: false,
    engine_status: {
      status: "ok",
      label: "Motor: inicializando…",
      detail: "Carregando calibração local do motor de cálculo pokeAFK."
    },
    accounts: [],
    trainer_states: [],
    bag_states: [],
    radar_rules: [],
    radar_hits: [],
    encounters: [],
    encounter_summary: { total: 0, captures: 0, flees: 0, shinies: 0 },
    xp_snapshots: [],
    diagnostic_samples: [],
    farm_sessions: [],
    measured_hunts: {},
    live_hunts: [],
    catalog_meta: null
  };
  var actionListeners = {};

  function sendAction(action, payload) {
    try {
      var handlers = window.webkit && window.webkit.messageHandlers;
      if (handlers && handlers[UI_HANDLER]) {
        handlers[UI_HANDLER].postMessage(
          JSON.stringify({ action: action, payload: payload || {} })
        );
      }
    } catch (err) {
      console.error("[pokeAFK UI] falha ao enviar ação:", err);
    }
  }

  function escapeHtml(raw) {
    if (raw === null || raw === undefined) return "";
    return String(raw)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#39;");
  }

  function formatNumber(n) {
    if (n === null || n === undefined || isNaN(Number(n))) return "—";
    try {
      return Number(n).toLocaleString("pt-BR");
    } catch (_e) {
      return String(n);
    }
  }

  function formatDateTime(unixSec) {
    if (!unixSec) return "—";
    var d = new Date(Number(unixSec) * 1000);
    return d.toLocaleString("pt-BR", {
      day: "2-digit",
      month: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit"
    });
  }

  function accountName(accountId) {
    for (var i = 0; i < state.accounts.length; i++) {
      if (state.accounts[i].id === accountId) {
        return state.accounts[i].account_name;
      }
    }
    return accountId ? String(accountId).slice(0, 8) : "Conta";
  }

  function ruleName(ruleId) {
    for (var i = 0; i < state.radar_rules.length; i++) {
      if (state.radar_rules[i].id === ruleId) {
        return state.radar_rules[i].name;
      }
    }
    return "Regra";
  }

  // ---- GBA Pixel Art Sprites (PokeAPI/sprites via jsDelivr: Gen 3 Emerald #1–386, Gen 4 Platinum #387–493) ----

  var speciesDexMap = null;
  var speciesDexSourceLen = 0;

  function normSpeciesKey(raw) {
    return String(raw || "")
      .toLowerCase()
      .replace(/^shiny\s+/i, "")
      .replace(/['’.\-\s_]/g, "");
  }

  function ensureSpeciesDexMap() {
    var list = (state && state.catalog_meta && state.catalog_meta.species) || [];
    if (speciesDexMap && speciesDexSourceLen === list.length) {
      return speciesDexMap;
    }
    speciesDexMap = {};
    speciesDexSourceLen = list.length;
    for (var i = 0; i < list.length; i++) {
      var sp = list[i];
      if (!sp || !sp.dex_id || !sp.name) continue;
      speciesDexMap[normSpeciesKey(sp.name)] = sp.dex_id;
    }
    return speciesDexMap;
  }

  function resolveDexId(nameOrHunt, explicitDex) {
    if (explicitDex && Number(explicitDex) > 0) return Number(explicitDex);
    if (!nameOrHunt) return null;
    var map = ensureSpeciesDexMap();
    var raw = String(nameOrHunt).trim();
    var direct = map[normSpeciesKey(raw)];
    if (direct) return direct;
    // Extrai nome da espécie de nomes de caçada ("Minun · Rota 110", "Magcargo - Burned Tower", "Blissey (Victory Road)")
    var head = raw.split(/\s*(?:·|—|–|\(|\/|\|| - )\s*/)[0] || raw;
    head = head.replace(/\s+nv\.?\s*\d+.*$/i, "").trim();
    var fromHead = map[normSpeciesKey(head)];
    if (fromHead) return fromHead;
    // Tenta primeira palavra (ex.: "Tyranitar Nv. 248")
    var firstWord = head.split(/\s+/)[0] || "";
    return map[normSpeciesKey(firstWord)] || null;
  }

  function pokemonSpriteUrl(dexId, isShiny) {
    var id = Number(dexId);
    if (!id || id <= 0) return "";
    var shinySeg = isShiny ? "shiny/" : "";
    var base = "https://cdn.jsdelivr.net/gh/PokeAPI/sprites@master/sprites/pokemon/";
    if (id <= 386) {
      return base + "versions/generation-iii/emerald/" + shinySeg + id + ".png";
    }
    return base + "versions/generation-iv/platinum/" + shinySeg + id + ".png";
  }

  function pokemonSpriteHtml(nameOrHunt, opts) {
    var o = opts || {};
    var dex = resolveDexId(nameOrHunt, o.dexId);
    if (!dex) return "";
    var size = o.size || 28;
    var isShiny = Boolean(o.isShiny);
    var url = pokemonSpriteUrl(dex, isShiny);
    var fallback =
      "https://cdn.jsdelivr.net/gh/PokeAPI/sprites@master/sprites/pokemon/" +
      (isShiny ? "shiny/" : "") +
      dex +
      ".png";
    var img =
      '<img class="poke-sprite poke-sprite-' +
      size +
      '" src="' +
      escapeHtml(url) +
      '" alt="" width="' +
      size +
      '" height="' +
      size +
      '" loading="lazy" decoding="async" onerror="if(!this.dataset.fb){this.dataset.fb=\'1\';this.src=\'' +
      escapeHtml(fallback) +
      '\';}else{this.style.display=\'none\';}" />';
    if (o.framed) {
      return '<span class="poke-sprite-frame">' + img + "</span>";
    }
    return img;
  }

  function showToast(message, tone, actionLabel, onAction) {
    var container = document.getElementById("toast-container");
    if (!container) return;
    var el = document.createElement("div");
    el.className = "toast toast-" + (tone || "info");
    var span = document.createElement("span");
    span.textContent = message;
    el.appendChild(span);
    if (actionLabel && typeof onAction === "function") {
      var btn = document.createElement("button");
      btn.className = "btn btn-secondary btn-sm";
      btn.type = "button";
      btn.textContent = actionLabel;
      btn.addEventListener("click", function () {
        onAction();
      });
      el.appendChild(btn);
    }
    container.appendChild(el);
    setTimeout(function () {
      if (el.parentNode) el.parentNode.removeChild(el);
    }, 5200);
  }

  function setTheme(theme) {
    if (!theme) return;
    document.documentElement.setAttribute("data-theme", theme.dark ? "dark" : "light");
    document.documentElement.setAttribute(
      "data-contrast",
      theme.highContrast ? "high" : "normal"
    );
    if (theme.designTheme) {
      document.documentElement.setAttribute("data-design", String(theme.designTheme));
    }
  }

  function setDockMode(mode) {
    state.dock_mode = mode === "panel" ? "panel" : "main";
    var lbl = document.getElementById("btn-toggle-dock-label");
    if (lbl) {
      lbl.textContent = state.dock_mode === "panel" ? "Tela cheia" : "Painel lateral";
      return;
    }
    var btn = document.getElementById("btn-toggle-dock");
    if (btn) {
      btn.textContent = state.dock_mode === "panel" ? "Tela cheia" : "Painel lateral";
    }
  }

  function setEngineStatus(info) {
    if (!info) return;
    state.engine_status = info;
    var pill = document.getElementById("engine-status-pill");
    var text = document.getElementById("engine-status-text");
    if (!pill || !text) return;
    text.textContent = info.label || "Motor";
    pill.title = info.detail || info.label || "";
    pill.className = "pill " + (
      info.status === "ok"
        ? "pill-success"
        : info.status === "degraded" || info.status === "offline_fallback"
        ? "pill-warning"
        : info.status === "error"
        ? "pill-danger"
        : "pill-neutral"
    );
  }

  function switchTab(tabId) {
    if (TAB_ORDER.indexOf(tabId) === -1) return;
    activeTab = tabId;
    try {
      if (window.localStorage) window.localStorage.setItem("pokeafk_active_tab", tabId);
    } catch (_e) {}
    var btns = document.querySelectorAll(".tab-btn");
    for (var i = 0; i < btns.length; i++) {
      var isTarget = btns[i].getAttribute("data-tab") === tabId;
      btns[i].classList.toggle("is-active", isTarget);
      btns[i].setAttribute("aria-selected", isTarget ? "true" : "false");
      btns[i].setAttribute("tabindex", isTarget ? "0" : "-1");
    }
    var panels = document.querySelectorAll(".tab-panel");
    for (var j = 0; j < panels.length; j++) {
      var isPanel = panels[j].getAttribute("data-tab-panel") === tabId;
      panels[j].classList.toggle("is-active", isPanel);
    }
    renderActiveTab();
  }

  function armConfirmClick(btn, onConfirm) {
    if (!btn) return;
    if (btn.dataset.armed === "1") {
      btn.dataset.armed = "";
      if (btn._armTimer) {
        clearTimeout(btn._armTimer);
        btn._armTimer = null;
      }
      if (btn.dataset.origLabel) btn.textContent = btn.dataset.origLabel;
      onConfirm();
      return;
    }
    btn.dataset.origLabel = btn.textContent;
    btn.dataset.armed = "1";
    btn.textContent = "Confirmar?";
    btn._armTimer = setTimeout(function () {
      btn.dataset.armed = "";
      if (btn.dataset.origLabel) btn.textContent = btn.dataset.origLabel;
      btn._armTimer = null;
    }, 3500);
  }

  function renderHeader() {
    var count = state.accounts.length;
    var activeCount = state.accounts.filter(function (a) {
      return a.is_active;
    }).length;
    var pillText = document.getElementById("monitor-pill-text");
    if (pillText) {
      var plural = count === 1 ? "conta" : "contas";
      pillText.textContent =
        "Monitorando " + activeCount + "/" + count + " " + plural + " pokeafk.io";
    }
    setDockMode(state.dock_mode);
    setEngineStatus(state.engine_status);

    var radarBadge = document.getElementById("tab-badge-radar");
    if (radarBadge) {
      radarBadge.textContent = String(state.radar_hits.length);
      radarBadge.classList.toggle("is-hidden", state.radar_hits.length === 0);
    }
    var diagBadge = document.getElementById("tab-badge-diag");
    if (diagBadge) {
      diagBadge.classList.toggle("is-hidden", !state.diagnostic_enabled);
    }
  }

  // ---- Phase 4 host placeholders (replaced automatically via registerTab) ----

  function renderPhase4Host(tabId, title, subtitle, features) {
    var container = document.getElementById("tab-" + tabId);
    if (!container) return;
    if (typeof registeredTabs[tabId] === "function") {
      registeredTabs[tabId](container, state, window.pokeAfkHub);
      return;
    }
    var totalMons = 0;
    var activeHunts = 0;
    for (var i = 0; i < state.trainer_states.length; i++) {
      var t = state.trainer_states[i];
      totalMons += (t.party ? t.party.length : 0) + (t.pc ? t.pc.length : 0);
      if (t.current_hunt) activeHunts += 1;
    }
    var itemsHtml = features
      .map(function (f) {
        return "<li>" + escapeHtml(f) + "</li>";
      })
      .join("");
    container.innerHTML =
      '<div class="card">' +
      '<div class="card-header"><div><h2>' +
      escapeHtml(title) +
      '</h2><p class="card-subtitle">' +
      escapeHtml(subtitle) +
      '</p></div><span class="badge badge-neutral">Carregando</span></div>' +
      '<ul style="margin:6px 0 12px 18px;padding:0;color:var(--text-secondary);font-size:12px;">' +
      itemsHtml +
      "</ul>" +
      '<div class="notice notice-info">' +
      "Ponte passiva conectada: <strong>" +
      state.accounts.length +
      "</strong> conta(s) pokeafk.io, <strong>" +
      totalMons +
      "</strong> Pokémon lido(s) (Time + PC) e <strong>" +
      activeHunts +
      "</strong> hunt(s) ativa(s)." +
      "</div>" +
      "</div>";
  }

  function renderActivePhase4TabIfRegistered(tabId) {
    if (typeof registeredTabs[tabId] === "function") {
      var container = document.getElementById("tab-" + tabId);
      if (container) {
        registeredTabs[tabId](container, state, window.pokeAfkHub);
      }
    }
  }

  function renderPhase4Hosts() {
    renderPhase4Host(
      "hunts",
      "Simulador de Hunts",
      "Cálculo de XP/h, abates/h, dano/abate, risco e seleção direta do Time e PC.",
      [
        "Filtros por nível de treinador, regiões, passes, insígnias e faixa de risco.",
        "Seletor direto dos Pokémon lidos do Time e PC de cada conta.",
        "Comparar todos os meus Pokémon e coluna Medido com sessões reais ≥ 5 min."
      ]
    );
    renderPhase4Host(
      "calculator",
      "Calculadora de Pokémon",
      "Comparação lado a lado de dois Pokémon, atributos finais e melhores hunts.",
      [
        "Cálculo fiel de HP, Ataque, Defesa, Sp.Atk, Sp.Def, Velocidade e resistência.",
        "Comparação direta entre dois candidatos nas melhores hunts."
      ]
    );
    renderPhase4Host(
      "farm_xp",
      "Farm XP & Analisador",
      "Registro manual, importador do texto do Analisador (H → COPIAR) e Real vs Modelo.",
      [
        "Contabilização de minutos caçando vs parado, abates e desmaios.",
        "Comparativo Real vs Modelo identificando onde está a perda de XP/h."
      ]
    );
    renderPhase4Host(
      "bag",
      "Bolsa das contas",
      "O que cada conta tem, sem precisar abrir uma por uma.",
      [
        "Resumo consolidado de Dinheiro ₽, Gemas, Diamantes, Pokébolas e Cura.",
        "Comparação lado a lado de todas as suas contas pokeafk.io."
      ]
    );
    renderPhase4Host(
      "guide",
      "Guia, Tier List, Naturezas e Tipos",
      "Referência offline completa de mecânicas, 19 tipos e tier list pelo motor.",
      [
        "Guia do iniciante (farm de XP, farm de ₽ e alts dentro das regras).",
        "Tier list Nv. 100 e Nv. 150, tabela de Naturezas e Calculadora de 19 tipos."
      ]
    );
  }

  // ---- Radar ----

  function renderRadar() {
    var rulesList = document.getElementById("radar-rules-list");
    var rulesCount = document.getElementById("radar-rules-count");
    if (rulesCount) {
      rulesCount.textContent =
        state.radar_rules.length + (state.radar_rules.length === 1 ? " regra" : " regras");
    }
    if (rulesList) {
      if (!state.radar_rules.length) {
        rulesList.innerHTML =
          '<div class="empty-state">Nenhuma regra cadastrada. Crie uma regra ao lado para receber alertas com som distinto quando o anúncio aparecer no Mercado.</div>';
      } else {
        rulesList.innerHTML = state.radar_rules
          .map(function (r) {
            var criteria = [];
            criteria.push(r.species_filter ? "Espécie: " + r.species_filter : "Qualquer espécie");
            if (r.shiny_only) criteria.push("Somente Shiny");
            if (r.max_price_pokedollars !== null && r.max_price_pokedollars !== undefined) {
              criteria.push("Até ₽ " + formatNumber(r.max_price_pokedollars));
            }
            if (r.max_price_gems !== null && r.max_price_gems !== undefined) {
              criteria.push("Até " + formatNumber(r.max_price_gems) + " gemas");
            }
            if (r.min_iv !== null && r.min_iv !== undefined) {
              criteria.push("IV ≥ " + r.min_iv + "%");
            }
            if (r.min_level !== null && r.min_level !== undefined) {
              criteria.push("Nv. ≥ " + r.min_level);
            }
            return (
              '<div class="item-row">' +
              '<div class="item-main">' +
              '<div class="item-title">' +
              escapeHtml(r.name) +
              (r.enabled
                ? ' <span class="badge badge-capture">Ativa</span>'
                : ' <span class="badge badge-neutral">Pausada</span>') +
              (r.shiny_only ? ' <span class="badge badge-shiny">Shiny</span>' : "") +
              "</div>" +
              '<div class="item-meta">' +
              escapeHtml(criteria.join(" · ")) +
              "</div>" +
              "</div>" +
              '<div class="item-actions">' +
              '<button class="btn btn-secondary btn-sm" type="button" data-radar-toggle="' +
              escapeHtml(r.id) +
              '" data-enabled="' +
              (r.enabled ? "1" : "0") +
              '">' +
              (r.enabled ? "Pausar" : "Ativar") +
              "</button>" +
              '<button class="btn btn-ghost btn-sm" type="button" data-radar-edit="' +
              escapeHtml(r.id) +
              '">Editar</button>' +
              '<button class="btn btn-danger-ghost btn-sm" type="button" data-radar-delete="' +
              escapeHtml(r.id) +
              '">Excluir</button>' +
              "</div>" +
              "</div>"
            );
          })
          .join("");
      }
    }

    var hitsList = document.getElementById("radar-hits-list");
    if (hitsList) {
      if (!state.radar_hits.length) {
        hitsList.innerHTML =
          '<div class="empty-state">Nenhum alerta disparado ainda. Abra o Mercado normalmente em qualquer conta pokeafk.io para o Radar avaliar os anúncios visíveis.</div>';
      } else {
        hitsList.innerHTML = state.radar_hits
          .map(function (h) {
            var priceParts = [];
            if (h.price_pokedollars !== null && h.price_pokedollars !== undefined) {
              priceParts.push("₽ " + formatNumber(h.price_pokedollars));
            }
            if (h.price_gems !== null && h.price_gems !== undefined) {
              priceParts.push(formatNumber(h.price_gems) + " gemas");
            }
            var dealBadge = "";
            if (typeof h.deal_pct === "number" && h.market_samples >= 2) {
              var medStr = h.price_pokedollars != null
                ? "₽ " + formatNumber(h.market_median_price)
                : formatNumber(h.market_median_price) + " gemas";
              if (h.deal_pct <= -10) {
                dealBadge = ' <span class="badge badge-success">' + h.deal_pct + '% abaixo · med. ' + escapeHtml(medStr) + "</span>";
              } else if (h.deal_pct >= 10) {
                dealBadge = ' <span class="badge badge-warning">+' + h.deal_pct + '% acima · med. ' + escapeHtml(medStr) + "</span>";
              } else {
                dealBadge = ' <span class="badge">Na média (' + escapeHtml(medStr) + ")</span>";
              }
            }
            var metaParts = [
              "Regra: " + ruleName(h.rule_id),
              "Conta: " + accountName(h.account_id)
            ];
            if (h.level) metaParts.push("Nv. " + h.level);
            if (h.iv_pct !== null && h.iv_pct !== undefined) metaParts.push("IV " + h.iv_pct.toFixed(1) + "%");
            if (h.seller) metaParts.push("Vendedor: " + h.seller);
            metaParts.push(formatDateTime(h.seen_at));
            return (
              '<div class="item-row">' +
              '<div class="item-main">' +
              '<div class="item-title">' +
              pokemonSpriteHtml(h.species, { size: 32, isShiny: h.is_shiny }) +
              escapeHtml(h.species) +
              (h.is_shiny ? ' <span class="badge badge-shiny">SHINY</span>' : "") +
              ' <span class="badge badge-accent">' +
              escapeHtml(priceParts.join(" · ") || "—") +
              "</span>" +
              dealBadge +
              "</div>" +
              '<div class="item-meta">' +
              escapeHtml(metaParts.join(" · ")) +
              "</div>" +
              "</div>" +
              '<div class="item-actions">' +
              '<button class="btn btn-secondary btn-sm" type="button" data-focus-account="' +
              escapeHtml(h.account_id) +
              '">Focar conta</button>' +
              "</div>" +
              "</div>"
            );
          })
          .join("");
      }
    }

    if (state.alert_prefs) {
      var ap = state.alert_prefs;
      var en = document.getElementById("alert-prefs-enabled");
      var mp = document.getElementById("alert-min-potions");
      var mb = document.getElementById("alert-min-balls");
      var mf = document.getElementById("alert-faint-streak");
      var bm = document.getElementById("alert-boost-mins");
      if (en && document.activeElement !== en) en.checked = !!ap.enabled;
      if (mp && document.activeElement !== mp) mp.value = String(ap.min_potions ?? 50);
      if (mb && document.activeElement !== mb) mb.value = String(ap.min_pokeballs ?? 30);
      if (mf && document.activeElement !== mf) mf.value = String(ap.max_faint_streak ?? 3);
      if (bm && document.activeElement !== bm) bm.value = String(ap.boost_ending_mins ?? 15);
    }
  }

  function fillRadarFormForEdit(ruleId) {
    var rule = null;
    for (var i = 0; i < state.radar_rules.length; i++) {
      if (state.radar_rules[i].id === ruleId) {
        rule = state.radar_rules[i];
        break;
      }
    }
    if (!rule) return;
    document.getElementById("radar-rule-id").value = rule.id;
    document.getElementById("radar-name").value = rule.name || "";
    document.getElementById("radar-species").value = rule.species_filter || "";
    document.getElementById("radar-max-pd").value =
      rule.max_price_pokedollars !== null && rule.max_price_pokedollars !== undefined
        ? String(rule.max_price_pokedollars)
        : "";
    document.getElementById("radar-max-gems").value =
      rule.max_price_gems !== null && rule.max_price_gems !== undefined
        ? String(rule.max_price_gems)
        : "";
    document.getElementById("radar-min-iv").value =
      rule.min_iv !== null && rule.min_iv !== undefined ? String(rule.min_iv) : "";
    document.getElementById("radar-min-level").value =
      rule.min_level !== null && rule.min_level !== undefined ? String(rule.min_level) : "";
    document.getElementById("radar-shiny-only").checked = Boolean(rule.shiny_only);
    document.getElementById("radar-form-title").textContent = "Editar regra do Radar";
    document.getElementById("radar-submit-btn").textContent = "Atualizar regra";
    document.getElementById("radar-form-cancel").classList.remove("is-hidden");
  }

  function resetRadarForm() {
    document.getElementById("radar-rule-form").reset();
    document.getElementById("radar-rule-id").value = "";
    document.getElementById("radar-form-title").textContent = "Nova regra do Radar";
    document.getElementById("radar-submit-btn").textContent = "Salvar regra";
    document.getElementById("radar-form-cancel").classList.add("is-hidden");
  }

  // ---- Histórico + Gráfico SVG de XP ----

  function getHistoryFilters() {
    return {
      account_id: document.getElementById("hist-account-filter").value || "",
      kind: document.getElementById("hist-kind-filter").value || "",
      species: (document.getElementById("hist-species-search").value || "").trim().toLowerCase()
    };
  }

  function syncAccountSelect() {
    var sel = document.getElementById("hist-account-filter");
    if (!sel) return;
    var prev = sel.value;
    var opts = '<option value="">Todas as contas</option>';
    for (var i = 0; i < state.accounts.length; i++) {
      var acc = state.accounts[i];
      opts +=
        '<option value="' +
        escapeHtml(acc.id) +
        '">' +
        escapeHtml(acc.account_name) +
        "</option>";
    }
    sel.innerHTML = opts;
    if (prev) sel.value = prev;
  }

  function renderHistory() {
    syncAccountSelect();
    var filters = getHistoryFilters();
    var filtered = state.encounters.filter(function (enc) {
      if (filters.account_id && enc.account_id !== filters.account_id) return false;
      if (filters.kind === "shiny") {
        if (!enc.is_shiny && enc.kind !== "shiny") return false;
      } else if (filters.kind && enc.kind !== filters.kind) {
        return false;
      }
      if (
        filters.species &&
        (!enc.species || enc.species.toLowerCase().indexOf(filters.species) === -1)
      ) {
        return false;
      }
      return true;
    });

    var captures = 0;
    var flees = 0;
    var shinies = 0;
    for (var i = 0; i < filtered.length; i++) {
      if (filtered[i].kind === "capture") captures++;
      if (filtered[i].kind === "flee") flees++;
      if (filtered[i].is_shiny || filtered[i].kind === "shiny") shinies++;
    }
    document.getElementById("kpi-total").textContent = formatNumber(filtered.length);
    var capEl = document.getElementById("kpi-captures");
    var fleeEl = document.getElementById("kpi-flees");
    var shinyEl = document.getElementById("kpi-shinies");
    capEl.textContent = formatNumber(captures);
    capEl.className = "kpi-value" + (captures > 0 ? " kpi-success" : "");
    fleeEl.textContent = formatNumber(flees);
    fleeEl.className = "kpi-value" + (flees > 0 ? " kpi-warning" : "");
    shinyEl.textContent = formatNumber(shinies);
    shinyEl.className = "kpi-value" + (shinies > 0 ? " kpi-accent" : "");
    document.getElementById("hist-table-count").textContent =
      filtered.length + (filtered.length === 1 ? " registro" : " registros");

    var tbody = document.getElementById("hist-table-body");
    if (tbody) {
      if (!filtered.length) {
        tbody.innerHTML =
          '<tr><td colspan="9" style="text-align:center;color:var(--text-secondary);padding:18px;">Nenhum encontro registrado para o filtro atual.</td></tr>';
      } else {
        tbody.innerHTML = filtered
          .slice(0, 300)
          .map(function (enc) {
            var kindBadge =
              enc.kind === "capture"
                ? '<span class="badge badge-capture">Captura</span>'
                : enc.kind === "flee"
                ? '<span class="badge badge-flee">Fuga</span>'
                : '<span class="badge badge-shiny">Shiny</span>';
            var shinyTag = enc.is_shiny && enc.kind !== "shiny"
              ? ' <span class="badge badge-shiny">Shiny</span>'
              : "";
            return (
              "<tr>" +
              "<td>" + escapeHtml(formatDateTime(enc.occurred_at)) + "</td>" +
              "<td>" + escapeHtml(accountName(enc.account_id)) + "</td>" +
              "<td>" + kindBadge + "</td>" +
              '<td><span class="poke-inline-sm">' +
              pokemonSpriteHtml(enc.species, { size: 28, isShiny: enc.is_shiny || enc.kind === "shiny" }) +
              "<strong>" + escapeHtml(enc.species) + "</strong>" + shinyTag + "</span></td>" +
              '<td class="num">' + (enc.level !== null && enc.level !== undefined ? escapeHtml(enc.level) : "—") + "</td>" +
              '<td class="num">' + (enc.iv_pct !== null && enc.iv_pct !== undefined ? enc.iv_pct.toFixed(1) + "%" : "—") + "</td>" +
              "<td>" + escapeHtml(enc.nature || "—") + "</td>" +
              "<td>" + escapeHtml(enc.ball || "—") + "</td>" +
              "<td>" + escapeHtml(enc.location || "—") + "</td>" +
              "</tr>"
            );
          })
          .join("");
      }
    }

    renderXpChart(filters.account_id);
  }

  function renderXpChart(accountFilter) {
    var container = document.getElementById("xp-chart-container");
    var latestLabel = document.getElementById("xp-chart-latest");
    if (!container) return;

    var W = Math.max(300, Math.round(container.clientWidth || 640));
    var H = 180;
    var padL = 68;
    var padR = 16;
    var padT = 16;
    var padB = 28;
    var plotW = Math.max(120, W - padL - padR);
    var plotH = H - padT - padB;

    var snaps = state.xp_snapshots.filter(function (s) {
      return !accountFilter || s.account_id === accountFilter;
    });

    if (!snaps.length) {
      if (latestLabel) latestLabel.textContent = "Sem amostras";
      container.innerHTML =
        '<svg class="chart-svg" viewBox="0 0 ' + W + " " + H + '" role="img" aria-label="Gráfico de evolução de XP (sem amostras)">' +
        '<line x1="' + padL + '" y1="' + padT + '" x2="' + (W - padR) + '" y2="' + padT + '" stroke="var(--border)" stroke-dasharray="3,3" />' +
        '<line x1="' + padL + '" y1="' + (padT + plotH / 2) + '" x2="' + (W - padR) + '" y2="' + (padT + plotH / 2) + '" stroke="var(--border)" stroke-dasharray="3,3" />' +
        '<line x1="' + padL + '" y1="' + (padT + plotH) + '" x2="' + (W - padR) + '" y2="' + (padT + plotH) + '" stroke="var(--border-strong)" />' +
        '<text x="' + (padL - 8) + '" y="' + (padT + plotH + 4) + '" text-anchor="end" font-size="11" fill="var(--text-secondary)">0</text>' +
        '<text x="' + (padL + plotW / 2) + '" y="' + (padT + plotH / 2 + 4) + '" text-anchor="middle" font-size="12" fill="var(--text-secondary)">Sem amostras de XP coletadas ainda</text>' +
        "</svg>";
      return;
    }

    var targetAccount = accountFilter;
    if (!targetAccount) {
      var counts = {};
      var bestAcc = snaps[0].account_id;
      var bestCnt = 0;
      for (var i = 0; i < snaps.length; i++) {
        var aid = snaps[i].account_id;
        counts[aid] = (counts[aid] || 0) + 1;
        if (counts[aid] > bestCnt) {
          bestCnt = counts[aid];
          bestAcc = aid;
        }
      }
      targetAccount = bestAcc;
      snaps = snaps.filter(function (s) {
        return s.account_id === targetAccount;
      });
    }

    snaps = snaps.slice().sort(function (a, b) {
      return Number(a.recorded_at || 0) - Number(b.recorded_at || 0);
    });

    var latest = snaps[snaps.length - 1];
    if (latestLabel) {
      var parts = [accountName(targetAccount)];
      if (latest.trainer_level) parts.push("Nv. " + latest.trainer_level);
      parts.push(formatNumber(latest.trainer_xp) + " XP");
      if (latest.measured_xp_per_hour) {
        parts.push(formatNumber(Math.round(latest.measured_xp_per_hour)) + " XP/h");
      }
      latestLabel.textContent = parts.join(" · ");
    }

    var minXp = snaps[0].trainer_xp;
    var maxXp = snaps[0].trainer_xp;
    var minTs = Number(snaps[0].recorded_at || 0);
    var maxTs = Number(snaps[snaps.length - 1].recorded_at || 0);
    for (var k = 1; k < snaps.length; k++) {
      if (snaps[k].trainer_xp < minXp) minXp = snaps[k].trainer_xp;
      if (snaps[k].trainer_xp > maxXp) maxXp = snaps[k].trainer_xp;
    }
    var xpSpan = Math.max(maxXp - minXp, 100);
    var yTop = maxXp + Math.round(xpSpan * 0.08);
    var yBot = Math.max(0, minXp - Math.round(xpSpan * 0.05));
    var yRange = Math.max(yTop - yBot, 1);
    var tsSpan = Math.max(maxTs - minTs, 1);

    var points = snaps.map(function (s, idx) {
      var x =
        snaps.length === 1
          ? padL + plotW / 2
          : maxTs > minTs
          ? padL + ((Number(s.recorded_at || 0) - minTs) / tsSpan) * plotW
          : padL + (idx / (snaps.length - 1)) * plotW;
      var y = padT + plotH - ((s.trainer_xp - yBot) / yRange) * plotH;
      return { x: x, y: y, snap: s };
    });

    var polyPoints = points
      .map(function (p) {
        return p.x.toFixed(1) + "," + p.y.toFixed(1);
      })
      .join(" ");
    var areaPath =
      "M " +
      points[0].x.toFixed(1) +
      " " +
      (padT + plotH) +
      " L " +
      points
        .map(function (p) {
          return p.x.toFixed(1) + " " + p.y.toFixed(1);
        })
        .join(" L ") +
      " L " +
      points[points.length - 1].x.toFixed(1) +
      " " +
      (padT + plotH) +
      " Z";

    var yTicksHtml = "";
    for (var t = 0; t <= 3; t++) {
      var frac = t / 3;
      var ty = padT + plotH * (1 - frac);
      var val = Math.round(yBot + yRange * frac);
      yTicksHtml +=
        '<line x1="' + padL + '" y1="' + ty.toFixed(1) + '" x2="' + (W - padR) + '" y2="' + ty.toFixed(1) + '" stroke="' + (t === 0 ? "var(--border-strong)" : "var(--border)") + '"' + (t === 0 ? "" : ' stroke-dasharray="3,3"') + " />" +
        '<text x="' + (padL - 8) + '" y="' + (ty + 4).toFixed(1) + '" text-anchor="end" font-size="11" fill="var(--text-secondary)">' + escapeHtml(formatNumber(val)) + "</text>";
    }

    var endPoint = points[points.length - 1];
    var endTitle =
      formatDateTime(endPoint.snap.recorded_at) +
      " — " +
      formatNumber(endPoint.snap.trainer_xp) +
      " XP";
    var endMarker =
      '<circle cx="' + endPoint.x.toFixed(1) + '" cy="' + endPoint.y.toFixed(1) + '" r="3.5" fill="var(--accent)"><title>' + escapeHtml(endTitle) + "</title></circle>";

    var firstTime = formatDateTime(snaps[0].recorded_at);
    var lastTime = formatDateTime(latest.recorded_at);

    container.innerHTML =
      '<svg class="chart-svg" viewBox="0 0 ' + W + " " + H + '" role="img" aria-label="Gráfico de evolução de XP">' +
      yTicksHtml +
      '<text x="' + padL + '" y="' + (H - 6) + '" text-anchor="start" font-size="11" fill="var(--text-secondary)">' + escapeHtml(firstTime) + "</text>" +
      '<text x="' + (W - padR) + '" y="' + (H - 6) + '" text-anchor="end" font-size="11" fill="var(--text-secondary)">' + escapeHtml(lastTime) + "</text>" +
      '<path d="' + areaPath + '" fill="var(--accent-soft)" />' +
      '<polyline fill="none" stroke="var(--accent)" stroke-width="2" points="' + polyPoints + '" />' +
      endMarker +
      "</svg>";
  }

  // ---- Diagnóstico ----

  function renderDiagnostic() {
    var toggle = document.getElementById("diag-toggle");
    var label = document.getElementById("diag-toggle-label");
    if (toggle) toggle.checked = Boolean(state.diagnostic_enabled);
    if (label) label.textContent = state.diagnostic_enabled ? "Ativado" : "Desativado";

    var trainersEl = document.getElementById("diag-trainers-container");
    if (trainersEl) {
      if (!state.accounts.length) {
        trainersEl.innerHTML = '<div class="empty-state">Nenhuma conta pokeafk.io cadastrada.</div>';
      } else {
        trainersEl.innerHTML = state.accounts
          .map(function (acc) {
            var ts = null;
            for (var i = 0; i < state.trainer_states.length; i++) {
              if (state.trainer_states[i].account_id === acc.id) {
                ts = state.trainer_states[i];
                break;
              }
            }
            if (!ts) {
              return (
                '<div class="item-row">' +
                '<div class="item-main">' +
                '<div class="item-title">' + escapeHtml(acc.account_name) + ' <span class="badge badge-neutral">Aguardando dados</span></div>' +
                '<div class="item-meta">Nenhum estado de treinador/time capturado ainda para esta conta.</div>' +
                "</div>" +
                '<button class="btn btn-secondary btn-sm" type="button" data-focus-account="' + escapeHtml(acc.id) + '">Focar conta</button>' +
                "</div>"
              );
            }
            var meta = [];
            if (ts.trainer_name) meta.push("Treinador: " + ts.trainer_name);
            if (ts.trainer_level) meta.push("Nv. " + ts.trainer_level);
            if (ts.trainer_xp !== null && ts.trainer_xp !== undefined) meta.push(formatNumber(ts.trainer_xp) + " XP");
            if (ts.vip_active) meta.push("VIP ativo");
            if (ts.badges && ts.badges.length) meta.push(ts.badges.length + " insígnia(s)");
            meta.push("Time: " + (ts.party ? ts.party.length : 0));
            meta.push("PC: " + (ts.pc ? ts.pc.length : 0));
            meta.push("Atualizado: " + formatDateTime(ts.updated_at));

            var huntHtml = "";
            if (ts.current_hunt) {
              var hParts = [ts.current_hunt.hunt_name];
              if (ts.current_hunt.xp_per_hour_real) {
                hParts.push(formatNumber(Math.round(ts.current_hunt.xp_per_hour_real)) + " XP/h");
              }
              if (ts.current_hunt.kills_per_hour) {
                hParts.push(formatNumber(Math.round(ts.current_hunt.kills_per_hour)) + " abates/h");
              }
              huntHtml =
                '<div style="margin-top:6px;"><span class="badge badge-accent">Caçando agora: ' +
                escapeHtml(hParts.join(" · ")) +
                "</span></div>";
            }

            var partyHtml = "";
            if (ts.party && ts.party.length) {
              partyHtml =
                '<div class="pokemon-grid">' +
                ts.party
                  .map(function (p) {
                    var movesStr = (p.moves || [])
                      .map(function (m) {
                        return m.name;
                      })
                      .join(", ");
                    return (
                      '<div class="pokemon-card">' +
                      '<div class="pokemon-card-head"><span class="poke-inline-sm">' +
                      pokemonSpriteHtml(p.species, { size: 28, isShiny: p.is_shiny }) +
                      escapeHtml(p.species) +
                      (p.is_shiny ? ' <span class="badge badge-shiny">Shiny</span>' : "") +
                      "</span><span>Nv. " +
                      escapeHtml(p.level) +
                      "</span></div>" +
                      '<div class="item-meta">' +
                      (p.iv_pct !== null && p.iv_pct !== undefined ? "IV " + p.iv_pct.toFixed(1) + "% · " : "") +
                      escapeHtml(p.nature || "Natureza —") +
                      "</div>" +
                      (movesStr ? '<div class="item-meta">' + escapeHtml(movesStr) + "</div>" : "") +
                      "</div>"
                    );
                  })
                  .join("") +
                "</div>";
            }

            return (
              '<div class="item-row" style="display:block;">' +
              '<div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap;">' +
              '<div class="item-title">' + escapeHtml(acc.account_name) + ' <span class="badge badge-capture">Conectada</span></div>' +
              '<button class="btn btn-secondary btn-sm" type="button" data-focus-account="' + escapeHtml(acc.id) + '">Focar conta</button>' +
              "</div>" +
              '<div class="item-meta" style="margin-top:4px;">' + escapeHtml(meta.join(" · ")) + "</div>" +
              huntHtml +
              partyHtml +
              "</div>"
            );
          })
          .join("");
      }
    }

    var transportFilter = document.getElementById("diag-transport-filter")
      ? document.getElementById("diag-transport-filter").value
      : "";
    var samples = state.diagnostic_samples.filter(function (s) {
      return !transportFilter || s.transport === transportFilter;
    });
    var samplesCount = document.getElementById("diag-samples-count");
    if (samplesCount) {
      samplesCount.textContent =
        samples.length + (samples.length === 1 ? " amostra" : " amostras");
    }
    var samplesList = document.getElementById("diag-samples-list");
    if (samplesList) {
      if (!samples.length) {
        samplesList.innerHTML =
          '<div class="empty-state">' +
          (state.diagnostic_enabled
            ? "Modo Diagnóstico ativo. Interaja normalmente no pokeafk.io para inspecionar pacotes sanitizados aqui."
            : "Ative o Modo Diagnóstico acima para registrar pacotes sanitizados recebidos pelo cliente.") +
          "</div>";
      } else {
        samplesList.innerHTML = samples
          .slice(0, 120)
          .map(function (s) {
            var pretty = s.sanitized_schema_json;
            try {
              pretty = JSON.stringify(JSON.parse(s.sanitized_schema_json), null, 2);
            } catch (_e) {}
            return (
              '<details class="packet-card">' +
              '<summary class="packet-summary">' +
              '<span style="display:flex;align-items:center;gap:6px;min-width:0;">' +
              '<span class="badge badge-accent">' + escapeHtml(s.transport.toUpperCase()) + "</span>" +
              "<strong>" + escapeHtml(s.event_name) + "</strong>" +
              '<span class="muted-label">· ' + escapeHtml(accountName(s.account_id)) + "</span>" +
              "</span>" +
              '<span class="muted-label">' + escapeHtml(formatDateTime(s.captured_at)) + "</span>" +
              "</summary>" +
              '<pre class="packet-pre">' + escapeHtml(pretty) + "</pre>" +
              "</details>"
            );
          })
          .join("");
      }
    }

    if (state.alert_prefs) {
      var ap = state.alert_prefs;
      var en = document.getElementById("alert-prefs-enabled");
      var mp = document.getElementById("alert-min-potions");
      var mb = document.getElementById("alert-min-balls");
      var mf = document.getElementById("alert-faint-streak");
      var bm = document.getElementById("alert-boost-mins");
      if (en && document.activeElement !== en) en.checked = !!ap.enabled;
      if (mp && document.activeElement !== mp) mp.value = String(ap.min_potions ?? 50);
      if (mb && document.activeElement !== mb) mb.value = String(ap.min_pokeballs ?? 30);
      if (mf && document.activeElement !== mf) mf.value = String(ap.max_faint_streak ?? 3);
      if (bm && document.activeElement !== bm) bm.value = String(ap.boost_ending_mins ?? 15);
    }
  }

  function renderActiveTab() {
    if (activeTab === "radar") {
      renderRadar();
    } else if (activeTab === "history") {
      renderHistory();
    } else if (activeTab === "diagnostic") {
      renderDiagnostic();
    } else {
      renderPhase4HostsFor(activeTab);
    }
  }

  function renderPhase4HostsFor(tabId) {
    if (tabId === "hunts") {
      renderPhase4Host("hunts", "Simulador de Hunts", "Cálculo de XP/h, abates/h, dano/abate, risco e seleção direta do Time e PC.", []);
    } else if (tabId === "calculator") {
      renderPhase4Host("calculator", "Calculadora de Pokémon", "Comparação lado a lado de dois Pokémon, atributos finais e melhores hunts.", []);
    } else if (tabId === "farm_xp") {
      renderPhase4Host("farm_xp", "Farm XP & Analisador", "Registro manual, importador do texto do Analisador (H → COPIAR) e Real vs Modelo.", []);
    } else if (tabId === "bag") {
      renderPhase4Host("bag", "Bolsa das contas", "O que cada conta tem, sem precisar abrir uma por uma.", []);
    } else if (tabId === "lives") {
      renderPhase4Host("lives", "Lives", "Fila de canais parceiros e custo dos bônus.", []);
    } else if (tabId === "guide") {
      renderPhase4Host("guide", "Guia, Tier List, Naturezas e Tipos", "Referência offline completa de mecânicas, 19 tipos e tier list pelo motor.", []);
    }
  }

  function renderAll() {
    renderHeader();
    renderActiveTab();
  }

  // ---- Event Listeners ----

  function bindEvents() {
    var tabBar = document.querySelector(".tab-bar");
    tabBar.addEventListener("click", function (ev) {
      var btn = ev.target.closest(".tab-btn");
      if (!btn) return;
      switchTab(btn.getAttribute("data-tab"));
    });
    tabBar.addEventListener("keydown", function (ev) {
      var curIdx = TAB_ORDER.indexOf(activeTab);
      var nextIdx = -1;
      if (ev.key === "ArrowRight") nextIdx = (curIdx + 1) % TAB_ORDER.length;
      else if (ev.key === "ArrowLeft") nextIdx = (curIdx - 1 + TAB_ORDER.length) % TAB_ORDER.length;
      else if (ev.key === "Home") nextIdx = 0;
      else if (ev.key === "End") nextIdx = TAB_ORDER.length - 1;
      if (nextIdx !== -1) {
        ev.preventDefault();
        switchTab(TAB_ORDER[nextIdx]);
        var targetBtn = document.getElementById("tab-btn-" + TAB_ORDER[nextIdx]);
        if (targetBtn) targetBtn.focus();
      }
    });

    document.addEventListener("keydown", function (ev) {
      var restoreModal = document.getElementById("restore-modal");
      if (ev.key === "Escape") {
        if (restoreModal && !restoreModal.classList.contains("is-hidden")) {
          restoreModal.classList.add("is-hidden");
          var openBtn = document.getElementById("btn-restore-json");
          if (openBtn) openBtn.focus();
          return;
        }
        var closeTierBtn = document.querySelector("[data-tier-detail-close]");
        if (closeTierBtn) closeTierBtn.click();
        return;
      }
      var tag = ev.target && ev.target.tagName ? ev.target.tagName.toLowerCase() : "";
      if (tag === "input" || tag === "textarea" || tag === "select" || ev.metaKey || ev.ctrlKey || ev.altKey) {
        return;
      }
      if (ev.key === "/") {
        var activePanel = document.querySelector(".tab-panel.is-active");
        var searchInput = activePanel && activePanel.querySelector('input[type="search"]');
        if (searchInput) {
          ev.preventDefault();
          searchInput.focus();
        }
        return;
      }
      var num = parseInt(ev.key, 10);
      if (num >= 1 && num <= TAB_ORDER.length) {
        switchTab(TAB_ORDER[num - 1]);
      }
    });

    if (typeof ResizeObserver === "function") {
      var chartEl = document.getElementById("xp-chart-container");
      if (chartEl) {
        var ro = new ResizeObserver(function () {
          if (activeTab === "history") {
            renderXpChart(getHistoryFilters().account_id);
          }
        });
        ro.observe(chartEl);
      }
    }

    document.getElementById("btn-toggle-dock").addEventListener("click", function () {
      sendAction("toggle_dock_mode");
    });
    document.getElementById("btn-close-hub").addEventListener("click", function () {
      sendAction("close_hub");
    });
    var revalBtn = document.getElementById("btn-engine-revalidate");
    if (revalBtn) {
      revalBtn.addEventListener("click", function () {
        sendAction("engine_revalidate");
      });
    }

    document.getElementById("radar-rule-form").addEventListener("submit", function (ev) {
      ev.preventDefault();
      var id = document.getElementById("radar-rule-id").value || null;
      var name = document.getElementById("radar-name").value.trim();
      if (!name) {
        showToast("Informe um nome para a regra do Radar.", "error");
        return;
      }
      var species = document.getElementById("radar-species").value.trim();
      var shinyOnly = document.getElementById("radar-shiny-only").checked;
      var pdRaw = document.getElementById("radar-max-pd").value.trim();
      var gemsRaw = document.getElementById("radar-max-gems").value.trim();
      var ivRaw = document.getElementById("radar-min-iv").value.trim();
      var lvlRaw = document.getElementById("radar-min-level").value.trim();
      if (!species && !shinyOnly && !pdRaw && !gemsRaw && !ivRaw && !lvlRaw) {
        showToast("Defina ao menos um critério (espécie, Shiny, preço, IV ou nível) para evitar alertas em todos os anúncios.", "error");
        return;
      }
      sendAction("upsert_radar_rule", {
        id: id,
        name: name,
        species_filter: species,
        shiny_only: shinyOnly,
        max_price_pokedollars: pdRaw !== "" ? parseInt(pdRaw, 10) : null,
        max_price_gems: gemsRaw !== "" ? parseInt(gemsRaw, 10) : null,
        min_iv: ivRaw !== "" ? parseFloat(ivRaw) : null,
        min_level: lvlRaw !== "" ? parseInt(lvlRaw, 10) : null
      });
      resetRadarForm();
    });

    var alertForm = document.getElementById("alert-prefs-form");
    if (alertForm) {
      alertForm.addEventListener("submit", function (ev) {
        ev.preventDefault();
        sendAction("save_alert_prefs", {
          enabled: !!document.getElementById("alert-prefs-enabled").checked,
          min_potions: parseInt(document.getElementById("alert-min-potions").value || "0", 10) || 0,
          min_pokeballs: parseInt(document.getElementById("alert-min-balls").value || "0", 10) || 0,
          max_faint_streak: parseInt(document.getElementById("alert-faint-streak").value || "0", 10) || 0,
          boost_ending_mins: parseInt(document.getElementById("alert-boost-mins").value || "0", 10) || 0
        });
      });
    }

    document.getElementById("radar-form-cancel").addEventListener("click", resetRadarForm);
    document.getElementById("radar-clear-hits").addEventListener("click", function (ev) {
      armConfirmClick(ev.currentTarget, function () {
        sendAction("clear_radar_hits");
      });
    });

    document.getElementById("tab-radar").addEventListener("click", function (ev) {
      var toggleBtn = ev.target.closest("[data-radar-toggle]");
      if (toggleBtn) {
        sendAction("toggle_radar_rule", {
          id: toggleBtn.getAttribute("data-radar-toggle"),
          enabled: toggleBtn.getAttribute("data-enabled") !== "1"
        });
        return;
      }
      var editBtn = ev.target.closest("[data-radar-edit]");
      if (editBtn) {
        fillRadarFormForEdit(editBtn.getAttribute("data-radar-edit"));
        return;
      }
      var delBtn = ev.target.closest("[data-radar-delete]");
      if (delBtn) {
        armConfirmClick(delBtn, function () {
          sendAction("delete_radar_rule", { id: delBtn.getAttribute("data-radar-delete") });
        });
        return;
      }
      var focusBtn = ev.target.closest("[data-focus-account]");
      if (focusBtn) {
        sendAction("focus_account", { account_id: focusBtn.getAttribute("data-focus-account") });
      }
    });

    document.getElementById("diag-trainers-container").addEventListener("click", function (ev) {
      var focusBtn = ev.target.closest("[data-focus-account]");
      if (focusBtn) {
        sendAction("focus_account", { account_id: focusBtn.getAttribute("data-focus-account") });
      }
    });

    document.getElementById("hist-account-filter").addEventListener("change", renderHistory);
    document.getElementById("hist-kind-filter").addEventListener("change", renderHistory);
    document.getElementById("hist-species-search").addEventListener("input", renderHistory);

    document.getElementById("btn-export-csv").addEventListener("click", function () {
      sendAction("export_csv", getHistoryFilters());
    });
    document.getElementById("btn-backup-json").addEventListener("click", function () {
      sendAction("export_backup_json");
    });

    var restoreModal = document.getElementById("restore-modal");
    var restoreError = document.getElementById("restore-error");
    var closeRestoreModal = function () {
      restoreModal.classList.add("is-hidden");
      if (restoreError) {
        restoreError.classList.add("is-hidden");
        restoreError.textContent = "";
      }
      var trigger = document.getElementById("btn-restore-json");
      if (trigger) trigger.focus();
    };
    document.getElementById("btn-restore-json").addEventListener("click", function () {
      restoreModal.classList.remove("is-hidden");
      if (restoreError) {
        restoreError.classList.add("is-hidden");
        restoreError.textContent = "";
      }
      var ta = document.getElementById("restore-json-input");
      if (ta) ta.focus();
    });
    document.getElementById("restore-modal-close").addEventListener("click", closeRestoreModal);
    document.getElementById("restore-cancel-btn").addEventListener("click", closeRestoreModal);
    document.getElementById("restore-pick-file").addEventListener("click", function () {
      sendAction("pick_restore_file");
    });
    document.getElementById("restore-confirm-btn").addEventListener("click", function () {
      var ta = document.getElementById("restore-json-input");
      var raw = ta ? ta.value.trim() : "";
      if (!raw) {
        if (restoreError) {
          restoreError.textContent = "Cole o conteúdo JSON ou escolha um arquivo de backup antes de importar.";
          restoreError.classList.remove("is-hidden");
        }
        return;
      }
      try {
        var parsed = JSON.parse(raw);
        if (!parsed || typeof parsed !== "object") {
          throw new Error("O JSON precisa ser um objeto de backup válido.");
        }
      } catch (err) {
        if (restoreError) {
          restoreError.textContent = "JSON inválido: " + (err && err.message ? err.message : "verifique a formatação") + ". Seus dados colados foram mantidos.";
          restoreError.classList.remove("is-hidden");
        }
        return;
      }
      if (restoreError) {
        restoreError.classList.add("is-hidden");
        restoreError.textContent = "";
      }
      sendAction("import_backup_json", { json: raw });
    });

    document.getElementById("diag-toggle").addEventListener("change", function (ev) {
      sendAction("set_diagnostic_enabled", { enabled: Boolean(ev.target.checked) });
    });
    document.getElementById("diag-inspect-now").addEventListener("click", function () {
      sendAction("inspect_now");
    });
    document.getElementById("diag-export-json").addEventListener("click", function () {
      sendAction("export_diagnostic_json");
    });
    document.getElementById("diag-clear").addEventListener("click", function (ev) {
      armConfirmClick(ev.currentTarget, function () {
        sendAction("clear_diagnostic_samples");
      });
    });
    document.getElementById("diag-transport-filter").addEventListener("change", renderDiagnostic);
  }

  window.pokeAfkHub = {
    setState: function (nextState) {
      if (!nextState || typeof nextState !== "object") return;
      for (var k in nextState) {
        if (Object.prototype.hasOwnProperty.call(nextState, k)) {
          state[k] = nextState[k];
        }
      }
      renderAll();
    },
    setTheme: setTheme,
    setDockMode: setDockMode,
    setEngineStatus: setEngineStatus,
    switchTab: switchTab,
    showToast: function (message, tone, filePath) {
      if (filePath) {
        showToast(message, tone, "Mostrar no Finder", function () {
          sendAction("reveal_in_finder", { path: filePath });
        });
      } else {
        showToast(message, tone);
      }
    },
    closeRestoreModal: function () {
      var modal = document.getElementById("restore-modal");
      var ta = document.getElementById("restore-json-input");
      if (ta) ta.value = "";
      if (modal) modal.classList.add("is-hidden");
    },
    armConfirmClick: armConfirmClick,
    /**
     * Hook da Fase 4: registra um renderizador customizado para abas como
     * 'hunts', 'calculator', 'farm_xp' ou 'guide'.
     */
    registerTab: function (tabId, rendererFn) {
      if (typeof rendererFn === "function") {
        registeredTabs[tabId] = rendererFn;
        renderActivePhase4TabIfRegistered(tabId);
      }
    },
    onActionResult: function (action, listenerFn) {
      if (typeof listenerFn !== "function") return;
      if (!actionListeners[action]) actionListeners[action] = [];
      actionListeners[action].push(listenerFn);
    },
    receiveActionResult: function (action, data) {
      var list = actionListeners[action];
      if (!list || !list.length) return;
      for (var i = 0; i < list.length; i++) {
        try {
          list[i](data, state);
        } catch (err) {
          console.error("[pokeAFK UI] erro no listener de " + action + ":", err);
        }
      }
    },
    getState: function () {
      return state;
    },
    sendAction: sendAction,
    utils: {
      escapeHtml: escapeHtml,
      formatNumber: formatNumber,
      formatDateTime: formatDateTime,
      accountName: accountName,
      resolveDexId: resolveDexId,
      pokemonSpriteHtml: pokemonSpriteHtml
    }
  };

  document.addEventListener("DOMContentLoaded", function () {
    bindEvents();
    switchTab(activeTab);
    renderHeader();
    sendAction("ready");
  });
})();
