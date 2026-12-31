(function () {
  "use strict";

  var hub = window.pokeAfkHub;
  if (!hub || typeof hub.registerTab !== "function") {
    return;
  }

  var utils = hub.utils || {};
  var escapeHtml = utils.escapeHtml || function (v) { return String(v || ""); };
  var formatNumber = utils.formatNumber || function (n) { return String(n || "0"); };
  var formatDateTime = utils.formatDateTime || function (ts) { return String(ts || "—"); };
  var accountName = utils.accountName || function (id) { return id || "Conta"; };
  var pokemonSpriteHtml = utils.pokemonSpriteHtml || function () { return ""; };

  function formatCompactPt(n) {
    if (n === null || n === undefined || isNaN(Number(n))) return "—";
    var num = Number(n);
    var abs = Math.abs(num);
    if (abs >= 1e9) return (num / 1e9).toFixed(2).replace(".", ",") + " bi";
    if (abs >= 1e6) return (num / 1e6).toFixed(1).replace(".", ",") + " mi";
    if (abs >= 1e4) return (num / 1e3).toFixed(1).replace(".", ",") + " mil";
    return formatNumber(Math.round(num));
  }

  function formatXpHour(n) {
    if (n === null || n === undefined || isNaN(Number(n)) || Number(n) <= 0) return "—";
    return formatCompactPt(n) + "/h";
  }

  function svgIcon(name, extraClass) {
    var cls = "icon" + (extraClass ? " " + extraClass : "");
    var body = "";
    switch (name) {
      case "star":
        body = '<polygon points="12 2.5 14.9 8.4 21.4 9.3 16.7 13.9 17.8 20.4 12 17.3 6.2 20.4 7.3 13.9 2.6 9.3 9.1 8.4 12 2.5"/>';
        break;
      case "coin":
        body = '<circle cx="12" cy="12" r="9"/><path d="M10 16V8h3a2.5 2.5 0 0 1 0 5h-3"/><line x1="8.5" y1="13" x2="13.5" y2="13"/>';
        break;
      case "gem":
        body = '<polygon points="12 2.5 20 9.5 12 21.5 4 9.5 12 2.5"/><polyline points="4 9.5 20 9.5"/>';
        break;
      case "diamond":
        body = '<polygon points="6 4 18 4 21.5 9.5 12 21 2.5 9.5 6 4"/><line x1="2.5" y1="9.5" x2="21.5" y2="9.5"/>';
        break;
      case "pokeball":
        body = '<circle cx="12" cy="12" r="9"/><path d="M3 12h6"/><path d="M15 12h6"/><circle cx="12" cy="12" r="3"/>';
        break;
      case "potion":
        body = '<path d="M9 3h6"/><path d="M10 3v4l-4.5 7.5A3 3 0 0 0 8.1 19h7.8a3 3 0 0 0 2.6-4.5L14 7V3"/><line x1="7.5" y1="14" x2="16.5" y2="14"/>';
        break;
      case "revive":
        body = '<polygon points="12 2.5 19.5 12 12 21.5 4.5 12 12 2.5"/><line x1="12" y1="8.5" x2="12" y2="15.5"/><line x1="8.5" y1="12" x2="15.5" y2="12"/>';
        break;
      default:
        body = '<circle cx="12" cy="12" r="8"/>';
    }
    return '<svg class="' + cls + '" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' + body + "</svg>";
  }

  // Estado local preservado entre atualizações passivas
  var local = {
    // Hunts 2.6.4
    huntsAccountId: "",
    huntsSubmode: "detail", // "spots" | "detail" | "route"
    huntsLastSim: null,
    huntsMoves: [],
    huntsMovesSource: "default",
    huntsSortKey: "effective_xp_per_hour",
    huntsSortDir: "desc",
    huntsCompareAllRows: null,
    huntsAutoSimulated: false,
    huntsAutoSelectedOwned: false,
    huntsRouteId: "",
    huntsRouteRegion: "",
    huntsRouteSearch: "",
    huntsRouteSim: null,

    // Calculadora 2.6.4
    calcSubmode: "all", // "mine" | "all" | "compare"
    calcPreset: "lv450_sinnoh",
    calcSpecies: "Tyranitar",
    calcBuild: "farm", // "coringa" | "farm" | "pvp"
    calcSearch: "",
    calcTypeFilter: "",
    calcRankings: null,
    calcRankingsRequested: false,
    calcMineShiny: false,
    calcLastResult: null,
    calcAutoCompared: false,

    // Farm XP 2.5.5
    farmAccountId: "",
    farmLastMetrics: null,
    farmLastSource: "manual",

    // Bolsa 2.5.5
    bagBallFilter: "all",
    bagShowAll: false,

    // Guia + Tier List 2.5.5
    guideSubtab: "beginner",
    tierMode: "farm_xp",
    tierPreset: "lv100_kanto_johto",
    tierFinalOnly: true,
    tierShowLegendaries: false,
    tierSelectedSpecies: null,
    calcOwned: {},
    huntsManualEdit: false,
    huntsAppliedMon: null,
    tierListData: null,
    typeCalcResult: null,
    typeCalcRequested: false
  };

  // O uid do jogo não muda quando o time é reordenado; a posição só serve para leituras antigas.
  function ownedKey(accountId, mon, position) {
    return accountId + ":" + (mon.uid ? "uid:" + mon.uid : position);
  }

  function allOwnedPokemon(state, filterAccountId) {
    var list = [];
    var states = (state && state.trainer_states) || [];
    for (var i = 0; i < states.length; i++) {
      var ts = states[i];
      if (filterAccountId && ts.account_id !== filterAccountId) continue;
      var accLabel = accountName(ts.account_id);
      var party = ts.party || [];
      for (var p = 0; p < party.length; p++) {
        list.push({
          key: ownedKey(ts.account_id, party[p], "party:" + p),
          account_id: ts.account_id,
          account_name: accLabel,
          vip_active: Boolean(ts.vip_active),
          trainer_level: ts.trainer_level || null,
          badges_count: (ts.badges || []).length,
          storage: "Time",
          mon: party[p]
        });
      }
      var pc = ts.pc || [];
      for (var c = 0; c < pc.length; c++) {
        list.push({
          key: ownedKey(ts.account_id, pc[c], "pc:" + c),
          account_id: ts.account_id,
          account_name: accLabel,
          vip_active: Boolean(ts.vip_active),
          trainer_level: ts.trainer_level || null,
          badges_count: (ts.badges || []).length,
          storage: "PC",
          mon: pc[c]
        });
      }
    }
    return list;
  }

  function ensureSharedDatalist(state) {
    var meta = state && state.catalog_meta;
    if (!meta || !meta.species) return;
    var dl = document.getElementById("pokeafk-species-datalist");
    if (!dl) {
      dl = document.createElement("datalist");
      dl.id = "pokeafk-species-datalist";
      document.body.appendChild(dl);
    }
    if (dl.children.length !== meta.species.length) {
      dl.innerHTML = meta.species
        .map(function (s) {
          return '<option value="' + escapeHtml(s.name) + '">#' + s.dex_id + " " + escapeHtml(s.name) + "</option>";
        })
        .join("");
    }
    if (meta.moves && meta.moves.length) {
      var mdl = document.getElementById("pokeafk-moves-datalist");
      if (!mdl) {
        mdl = document.createElement("datalist");
        mdl.id = "pokeafk-moves-datalist";
        document.body.appendChild(mdl);
      }
      if (mdl.children.length !== meta.moves.length) {
        mdl.innerHTML = meta.moves
          .map(function (mv) {
            return '<option value="' + escapeHtml(mv) + '"></option>';
          })
          .join("");
      }
    }
  }

  function natureOptionsHtml(state, selected) {
    var natures = (state && state.catalog_meta && state.catalog_meta.natures) || [];
    var html = '<option value="Hardy">Neutra (Hardy)</option>';
    for (var i = 0; i < natures.length; i++) {
      var n = natures[i];
      if (n.name_en === "Hardy") continue;
      var mod = n.is_neutral ? "Neutra" : "+" + n.increased + " / -" + n.decreased;
      var sel = selected === n.name_en ? " selected" : "";
      html +=
        '<option value="' +
        escapeHtml(n.name_en) +
        '"' +
        sel +
        ">" +
        escapeHtml(n.name_pt + " · " + mod) +
        "</option>";
    }
    return html;
  }

  function ownedPickerOptionsHtml(state, filterAccountId) {
    var owned = allOwnedPokemon(state, filterAccountId);
    var html = '<option value="">— Escolher do Time / PC (ou editar manual) —</option>';
    for (var i = 0; i < owned.length; i++) {
      var item = owned[i];
      var m = item.mon;
      var ivStr = m.iv_pct !== null && m.iv_pct !== undefined ? " · IV " + Number(m.iv_pct).toFixed(0) + "%" : "";
      var label =
        "[" +
        item.account_name +
        " · " +
        item.storage +
        "] " +
        (m.is_shiny ? "[Shiny] " : "") +
        m.species +
        " Nv." +
        m.level +
        ivStr +
        (m.nature ? " · " + m.nature : "");
      html += '<option value="' + escapeHtml(item.key) + '">' + escapeHtml(label) + "</option>";
    }
    return html;
  }

  function hexLuminance(hex) {
    var clean = String(hex || "").replace("#", "");
    if (clean.length !== 6) return 0.2;
    var r = parseInt(clean.slice(0, 2), 16) / 255;
    var g = parseInt(clean.slice(2, 4), 16) / 255;
    var b = parseInt(clean.slice(4, 6), 16) / 255;
    function lin(c) { return c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4); }
    return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
  }

  function renderTypePill(name, color) {
    var bg = color || "#475569";
    var lum = hexLuminance(bg);
    // Garante contraste >= 4.5:1 sem depender de text-shadow:
    // tons médios/claros usam tinta escura; azul-água médio (#3b82f6) aprofunda para #1d4ed8.
    var safeBg = bg.toLowerCase() === "#3b82f6" ? "#1d4ed8" : bg;
    var fg = hexLuminance(safeBg) > 0.22 ? "#0f172a" : "#ffffff";
    return (
      '<span class="type-pill" style="background:' +
      escapeHtml(safeBg) +
      ";color:" +
      fg +
      ';">' +
      escapeHtml(name) +
      "</span>"
    );
  }

  function colorForPtType(state, ptName) {
    var types = (state && state.catalog_meta && state.catalog_meta.types) || [];
    var q = String(ptName || "").toLowerCase();
    for (var i = 0; i < types.length; i++) {
      if (
        types[i].pt_name.toLowerCase() === q ||
        types[i].en_name.toLowerCase() === q ||
        types[i].id.toLowerCase() === q
      ) {
        return types[i].color;
      }
    }
    return "#64748b";
  }

  function ptTypeLabel(state, raw) {
    var types = (state && state.catalog_meta && state.catalog_meta.types) || [];
    var q = String(raw || "").toLowerCase();
    for (var i = 0; i < types.length; i++) {
      if (
        types[i].id.toLowerCase() === q ||
        types[i].en_name.toLowerCase() === q ||
        types[i].pt_name.toLowerCase() === q
      ) {
        return types[i].pt_name;
      }
    }
    return raw || "Normal";
  }

  function riskBadgeHtml(riskLevel, label, pct) {
    var cls =
      riskLevel === "safe"
        ? "risk-safe"
        : riskLevel === "danger"
        ? "risk-danger"
        : "risk-high";
    var pctStr = pct !== null && pct !== undefined ? " (" + Number(pct).toFixed(1) + "%)" : "";
    return '<span class="badge ' + cls + '">' + escapeHtml(label + pctStr) + "</span>";
  }

  function renderAccountPillsHtml(accounts, selectedId, dataAttr) {
    var html =
      '<button type="button" class="account-pill' +
      (!selectedId ? " is-active" : "") +
      '" aria-pressed="' + (!selectedId ? "true" : "false") + '" ' +
      dataAttr +
      '="">Todas as contas</button>';
    for (var i = 0; i < accounts.length; i++) {
      var a = accounts[i];
      var isAct = selectedId === a.id;
      html +=
        '<button type="button" class="account-pill' +
        (isAct ? " is-active" : "") +
        '" aria-pressed="' + (isAct ? "true" : "false") + '" ' +
        dataAttr +
        '="' +
        escapeHtml(a.id) +
        '">' +
        escapeHtml(a.account_name) +
        "</button>";
    }
    return html;
  }

  // =========================================================================
  // 1. ABA HUNTS (2.5.5 — Layout 2 Colunas, Hero Melhor Farm, Moveset Perfeito)
  // =========================================================================

  var REGION_HINTS = {
    "Kanto": "Kanto",
    "Johto": "Johto",
    "Hoenn": "Hoenn",
    "Sinnoh": "Sinnoh · Nv 400+",
    "Outland": "Outland · Nv 300+",
    "Batalha da Fronteira": "Fronteira · Nv 290+",
    "Orre": "Orre · Nv 500+",
    "Nightmare": "Nightmare · Nv 1000+"
  };

  function initHuntsTab(container, state) {
    container.innerHTML =
      '<div class="hunts-topbar">' +
      '  <div class="submode-bar" id="hunts-submode-bar" role="tablist" aria-label="Modo de Hunts">' +
      '    <button type="button" class="submode-btn" data-hunts-mode="spots">Melhores spots</button>' +
      '    <button type="button" class="submode-btn is-active" data-hunts-mode="detail">Um Pokémon em detalhe</button>' +
      '    <button type="button" class="submode-btn" data-hunts-mode="route">Simular uma rota</button>' +
      "  </div>" +
      '  <div id="hunts-account-pills" class="account-pills"></div>' +
      "</div>" +
      '<div id="hunts-mode-spots" class="is-hidden">' +
      '  <div class="card">' +
      '    <div class="card-header"><div><h2>Melhores Spots · Todos os Seus Pokémon</h2><p class="card-subtitle">Ranking automático do melhor spot seguro para cada Pokémon lido do Time e do PC.</p></div><button id="hunts-spots-refresh" class="btn btn-primary btn-sm" type="button">Atualizar comparativo</button></div>' +
      '    <div id="hunts-spots-body" class="table-wrap"><div class="empty-state">Calculando melhores spots para o seu Time e PC…</div></div>' +
      "  </div>" +
      "</div>" +
      '<div id="hunts-mode-route" class="is-hidden">' +
      '  <div class="route-sim-2col">' +
      '    <div class="card">' +
      '      <div class="card-header"><h2>1. Seu Pokémon</h2></div>' +
      '      <label class="field"><span>Quem vai farmar</span><select id="route-owned-picker"></select></label>' +
      '      <div class="card-header mt-md"><h2>2. Rota</h2></div>' +
      '      <div class="form-grid grid-1col">' +
      '        <label class="field"><span>Região</span><select id="route-region-filter"><option value="">Todas as regiões</option></select></label>' +
      '        <label class="field"><span>Buscar</span><input id="route-search-input" type="search" placeholder="Ex.: Ralts, Magcargo, Tropius…" /></label>' +
      "      </div>" +
      '      <div id="route-picker-list" class="route-list-box"></div>' +
      "    </div>" +
      '    <div id="hunts-route-sim-output" class="stack-list"><div class="empty-state">Selecione uma rota à esquerda para simular o rendimento do seu Pokémon e comparar todo o seu time.</div></div>' +
      "  </div>" +
      "</div>" +
      '<div id="hunts-mode-detail" class="hunts-2col">' +
      '  <div class="hunts-left-col">' +
      '    <div class="card">' +
      '      <div class="card-header"><h2>Seu Pokémon</h2></div>' +
      '      <label class="field mb-sm"><span>Origem (Time / PC da conta)</span><select id="hunts-owned-picker"></select></label>' +
      '      <div id="hunts-mon-summary" class="mon-summary-box"></div>' +
      '      <div class="mt-sm"><div class="row-between mb-sm"><div class="field-group-label mb-0">Golpes ativos (2×2)</div><span id="hunts-moves-source" class="badge badge-neutral">Padrão</span></div><div id="hunts-moves-grid" class="moves-grid-2x2"></div><div id="hunts-move-editor" class="is-hidden row-inline mt-sm"><input id="hunts-move-edit-input" type="text" class="flex-1" list="pokeafk-moves-datalist" placeholder="Digite o golpe (ex.: Surf, Earthquake)…" /><button id="hunts-move-edit-apply" class="btn btn-primary btn-sm" type="button">Aplicar</button><button id="hunts-move-edit-cancel" class="btn btn-ghost btn-sm" type="button" aria-label="Cancelar edição">Cancelar</button></div></div>' +
      '      <div class="toolbar-group mt-sm">' +
      '        <button id="hunts-btn-simulate" class="btn btn-primary btn-sm" type="button">Simular com mudanças</button>' +
      '        <button id="hunts-btn-perfect-moves" class="btn btn-secondary btn-sm" type="button">Moveset perfeito</button>' +
      '        <button id="hunts-btn-compare-all" class="btn btn-ghost btn-sm" type="button">Comparar todos</button>' +
      "      </div>" +
      '      <details class="collapse-box mt-sm">' +
      '        <summary><span>Editar espécie, nível, IV e Shiny</span><span class="collapse-summary-meta">Simulação livre</span></summary>' +
      '        <div class="collapse-body">' +
      '          <div class="form-grid">' +
      '            <label class="field"><span>Espécie</span><input id="hunts-species" type="text" list="pokeafk-species-datalist" value="Blastoise" placeholder="Ex.: Tyranitar, Blastoise" /></label>' +
      '            <label class="field"><span>Nível</span><input id="hunts-level" type="number" min="1" max="1000" value="133" /></label>' +
      '            <label class="field"><span>IV médio (%)</span><input id="hunts-iv-pct" type="number" min="0" max="100" step="0.1" value="50" /></label>' +
      '            <label class="field"><span>Natureza</span><select id="hunts-nature"></select></label>' +
      '            <label class="checkbox-field field-full"><input id="hunts-shiny" type="checkbox" /><span>Pokémon Shiny (1,5× atributos)</span></label>' +
      '            <label class="checkbox-field field-full"><input id="hunts-exp-share" type="checkbox" /><span>Exp. Share ativo (divide XP do Pokémon no time)</span></label>' +
      "          </div>" +
      "        </div>" +
      "      </details>" +
      "    </div>" +
      '    <div class="card">' +
      '      <div class="card-header"><h2>Filtros da Caçada</h2></div>' +
      '      <div class="form-grid">' +
      '        <label class="field"><span>Risco aceito</span><select id="hunts-filter-risk"><option value="">Todos os riscos</option><option value="safe">Seguro (≤ 25%)</option><option value="danger">Até Perigo (≤ 50%)</option></select></label>' +
      '        <label class="field"><span>Buscar Hunt</span><input id="hunts-filter-search" type="search" placeholder="Ex.: Magcargo, Tropius…" /></label>' +
      '        <label class="checkbox-field"><input id="hunts-vip" type="checkbox" /><span>VIP (+25% XP)</span></label>' +
      '        <label class="checkbox-field"><input id="hunts-include-passes" type="checkbox" checked /><span>Incluir Pesca/Passes</span></label>' +
      "      </div>" +
      '      <div class="mt-md">' +
      '        <div class="row-between mb-sm">' +
      '          <div id="hunts-regions-label" class="field-group-label mb-0">Regiões</div>' +
      '          <div class="row-inline-nowrap">' +
      '            <button id="hunts-regions-all" class="btn btn-ghost btn-xs" type="button">Todas</button>' +
      '            <button id="hunts-regions-none" class="btn btn-ghost btn-xs" type="button">Nenhuma</button>' +
      "          </div>" +
      "        </div>" +
      '        <div id="hunts-region-chips" class="chip-group"></div>' +
      "      </div>" +
      '      <details id="hunts-trainer-details" class="collapse-box mt-sm">' +
      '        <summary><span>Treinador, Insígnias e Bônus XP</span><span id="hunts-trainer-summary" class="collapse-summary-meta">8·8·8·8 · 1,00× XP</span></summary>' +
      '        <div class="collapse-body">' +
      '          <div class="form-grid">' +
      '            <label class="field"><span>Nível Treinador</span><input id="hunts-filter-tlvl" type="number" min="1" max="2000" placeholder="Todos" /></label>' +
      '            <label class="field"><span>Meta (Nv. Pokémon)</span><input id="hunts-target-level" type="number" min="2" max="1000" placeholder="Ex.: 150" /></label>' +
      '            <label class="field field-full"><span>Bônus total de XP × (VIP 1,25 · Voto · Clã · Discord)</span><input id="hunts-xp-bonus" type="number" min="0.1" max="100" step="0.01" value="1.00" /></label>' +
      "          </div>" +
      '          <div class="mt-sm"><div class="field-group-label">Insígnias por região (0–8)</div>' +
      '            <div class="badges-grid">' +
      '              <label class="field"><span>Kanto</span><input id="hunts-badge-kanto" type="number" min="0" max="8" value="8" /></label>' +
      '              <label class="field"><span>Johto</span><input id="hunts-badge-johto" type="number" min="0" max="8" value="8" /></label>' +
      '              <label class="field"><span>Hoenn</span><input id="hunts-badge-hoenn" type="number" min="0" max="8" value="8" /></label>' +
      '              <label class="field"><span>Sinnoh</span><input id="hunts-badge-sinnoh" type="number" min="0" max="8" value="8" /></label>' +
      "            </div>" +
      "          </div>" +
      "        </div>" +
      "      </details>" +
      "    </div>" +
      "  </div>" +
      '  <div class="hunts-right-col">' +
      '    <div id="hunts-live-banner" class="live-hunt-banner is-hidden"></div>' +
      '    <div id="hunts-hero-wrap"></div>' +
      '    <div id="hunts-compare-all-card" class="card is-hidden">' +
      '      <div class="card-header"><div><h2>Comparativo: Todos os Meus Pokémon (Time + PC)</h2><p class="card-subtitle">Melhor hunt recomendada para cada Pokémon lido das suas contas.</p></div><button id="hunts-close-compare-all" class="btn btn-ghost btn-sm" type="button">Ocultar</button></div>' +
      '      <div id="hunts-compare-all-body" class="table-wrap"></div>' +
      "    </div>" +
      '    <div class="card">' +
      '      <div class="card-header"><div><h2>Ranking Completo de Caçadas</h2><p class="card-subtitle">Clique em uma linha para simular a rota · Medido usa sessões reais ≥ 5 min.</p></div><span id="hunts-results-count" class="muted-label">0 hunts</span></div>' +
      '      <div class="table-wrap">' +
      '        <table class="data-table">' +
      '          <thead id="hunts-table-head"><tr>' +
      '            <th class="col-rank">#</th>' +
      '            <th>Caçada</th>' +
      '            <th class="num">Nível</th>' +
      '            <th class="num" aria-sort="none"><button type="button" class="sort-btn" data-sort="kills_per_hour">Abates/h</button></th>' +
      '            <th class="num" aria-sort="none"><button type="button" class="sort-btn" data-sort="risk_pct">Segurança</button></th>' +
      '            <th class="num" aria-sort="none"><button type="button" class="sort-btn" data-sort="xp_per_kill">XP/Abate</button></th>' +
      '            <th class="num" aria-sort="descending"><button type="button" class="sort-btn is-sorted" data-sort="effective_xp_per_hour">XP/h ↓</button></th>' +
      '            <th class="num" aria-sort="none"><button type="button" class="sort-btn" data-sort="pokemon_xp_per_hour">XP Poké/h</button></th>' +
      '            <th class="num" aria-sort="none"><button type="button" class="sort-btn" data-sort="measured_xp_per_hour">Medido</button></th>' +
      "          </tr></thead>" +
      '          <tbody id="hunts-table-body"><tr><td colspan="9" class="cell-center">Carregando simulação…</td></tr></tbody>' +
      "        </table>" +
      "      </div>" +
      "    </div>" +
      "  </div>" +
      "</div>";

    container.dataset.initialized = "1";
    populateHuntsChips(state);

    document.getElementById("hunts-submode-bar").addEventListener("click", function (ev) {
      var btn = ev.target.closest("[data-hunts-mode]");
      if (!btn) return;
      switchHuntsSubmode(btn.getAttribute("data-hunts-mode") || "detail");
    });

    document.getElementById("hunts-spots-refresh").addEventListener("click", function () {
      hub.sendAction("hunts_compare_all", {
        account_id: local.huntsAccountId || null,
        filters: readHuntsFilters()
      });
    });

    document.getElementById("route-owned-picker").addEventListener("change", function (ev) {
      var key = ev.target.value;
      if (key) {
        var owned = allOwnedPokemon(hub.getState(), "");
        for (var i = 0; i < owned.length; i++) {
          if (owned[i].key === key) {
            var mainPicker = document.getElementById("hunts-owned-picker");
            if (mainPicker) mainPicker.value = key;
            applyOwnedPokemonToHunts(owned[i]);
            break;
          }
        }
      }
      if (local.huntsRouteId) runRouteSimulation(local.huntsRouteId);
    });

    document.getElementById("route-region-filter").addEventListener("change", function (ev) {
      local.huntsRouteRegion = ev.target.value || "";
      renderRoutePickerList(hub.getState());
    });

    document.getElementById("route-search-input").addEventListener("input", function (ev) {
      local.huntsRouteSearch = (ev.target.value || "").trim().toLowerCase();
      renderRoutePickerList(hub.getState());
    });

    document.getElementById("route-picker-list").addEventListener("click", function (ev) {
      var btn = ev.target.closest("[data-route-id]");
      if (!btn) return;
      var rid = btn.getAttribute("data-route-id");
      if (!rid) return;
      local.huntsRouteId = rid;
      renderRoutePickerList(hub.getState());
      runRouteSimulation(rid);
    });

    document.getElementById("hunts-route-sim-output").addEventListener("click", function (ev) {
      var jump = ev.target.closest("[data-jump-route]");
      if (!jump) return;
      var rid = jump.getAttribute("data-jump-route");
      if (!rid) return;
      local.huntsRouteId = rid;
      renderRoutePickerList(hub.getState());
      runRouteSimulation(rid);
    });

    document.getElementById("hunts-hero-wrap").addEventListener("click", function (ev) {
      var card = ev.target.closest("[data-open-route]");
      if (!card) return;
      openRouteSimulatorFor(card.getAttribute("data-open-route"));
    });

    document.getElementById("hunts-table-body").addEventListener("click", function (ev) {
      var tr = ev.target.closest("tr[data-open-route]");
      if (!tr) return;
      openRouteSimulatorFor(tr.getAttribute("data-open-route"));
    });

    document.getElementById("hunts-account-pills").addEventListener("click", function (ev) {
      var pill = ev.target.closest("[data-hunts-acc]");
      if (!pill) return;
      local.huntsAccountId = pill.getAttribute("data-hunts-acc") || "";
      var st = hub.getState();
      syncHuntsAccountContext(st, true);
      if (local.huntsSubmode === "spots") {
        hub.sendAction("hunts_compare_all", {
          account_id: local.huntsAccountId || null,
          filters: readHuntsFilters()
        });
      } else if (local.huntsSubmode === "route" && local.huntsRouteId) {
        runRouteSimulation(local.huntsRouteId);
      }
    });

    document.getElementById("hunts-owned-picker").addEventListener("change", function (ev) {
      var key = ev.target.value;
      if (!key) return;
      var owned = allOwnedPokemon(hub.getState(), "");
      for (var i = 0; i < owned.length; i++) {
        if (owned[i].key === key) {
          applyOwnedPokemonToHunts(owned[i]);
          runHuntsSimulation();
          break;
        }
      }
    });

    document.getElementById("hunts-vip").addEventListener("change", function (ev) {
      var bonusEl = document.getElementById("hunts-xp-bonus");
      var cur = parseFloat(bonusEl.value) || 1.0;
      if (ev.target.checked && cur <= 1.01) {
        bonusEl.value = "1.25";
      } else if (!ev.target.checked && Math.abs(cur - 1.25) < 0.01) {
        bonusEl.value = "1.00";
      }
      runHuntsSimulation();
    });

    document.getElementById("hunts-species").addEventListener("change", function () {
      local.huntsMoves = [];
      local.huntsMovesSource = "default";
      document.getElementById("hunts-owned-picker").value = "";
      runHuntsSimulation();
    });
    ["hunts-level", "hunts-iv-pct", "hunts-nature", "hunts-shiny", "hunts-exp-share"].forEach(function (id) {
      var el = document.getElementById(id);
      if (el) {
        el.addEventListener("change", function () {
          local.huntsManualEdit = true;
        });
      }
    });

    var editSlotIdx = -1;
    var movesGridEl = document.getElementById("hunts-moves-grid");
    var moveEditorEl = document.getElementById("hunts-move-editor");
    var moveEditInput = document.getElementById("hunts-move-edit-input");
    if (movesGridEl && moveEditorEl && moveEditInput) {
      movesGridEl.addEventListener("click", function (ev) {
        var tile = ev.target.closest("[data-move-slot]");
        if (!tile) return;
        editSlotIdx = parseInt(tile.getAttribute("data-move-slot"), 10);
        if (isNaN(editSlotIdx)) return;
        var cur = shownHuntsMoves()[editSlotIdx] || null;
        moveEditInput.value = cur ? cur.name : "";
        moveEditorEl.classList.remove("is-hidden");
        moveEditInput.focus();
      });
      var applyEditedMove = function () {
        if (editSlotIdx < 0 || editSlotIdx > 3) return;
        var val = (moveEditInput.value || "").trim();
        var base = (local.huntsMoves && local.huntsMoves.length)
          ? local.huntsMoves.slice(0, 4)
          : ((local.huntsLastSim && local.huntsLastSim.moves) || []).slice(0, 4);
        if (val) {
          base[editSlotIdx] = { name: val };
        } else {
          base.splice(editSlotIdx, 1);
        }
        local.huntsMoves = base.filter(Boolean);
        local.huntsMovesSource = "custom";
        moveEditorEl.classList.add("is-hidden");
        editSlotIdx = -1;
        runHuntsSimulation();
      };
      document.getElementById("hunts-move-edit-apply").addEventListener("click", applyEditedMove);
      document.getElementById("hunts-move-edit-cancel").addEventListener("click", function () {
        moveEditorEl.classList.add("is-hidden");
        editSlotIdx = -1;
      });
      moveEditInput.addEventListener("keydown", function (ev) {
        if (ev.key === "Enter") {
          ev.preventDefault();
          applyEditedMove();
        } else if (ev.key === "Escape") {
          moveEditorEl.classList.add("is-hidden");
          editSlotIdx = -1;
        }
      });
    }

    var btnRegAll = document.getElementById("hunts-regions-all");
    var btnRegNone = document.getElementById("hunts-regions-none");
    if (btnRegAll) {
      btnRegAll.addEventListener("click", function () {
        var inputs = document.querySelectorAll("#hunts-region-chips input");
        for (var i = 0; i < inputs.length; i++) {
          inputs[i].checked = true;
          var lbl = inputs[i].closest(".chip-toggle");
          if (lbl) lbl.classList.add("is-checked");
        }
        updateRegionsLabelCount();
        runHuntsSimulation();
      });
    }
    if (btnRegNone) {
      btnRegNone.addEventListener("click", function () {
        var inputs = document.querySelectorAll("#hunts-region-chips input");
        for (var i = 0; i < inputs.length; i++) {
          inputs[i].checked = false;
          var lbl = inputs[i].closest(".chip-toggle");
          if (lbl) lbl.classList.remove("is-checked");
        }
        updateRegionsLabelCount();
        runHuntsSimulation();
      });
    }

    document.getElementById("hunts-btn-simulate").addEventListener("click", runHuntsSimulation);
    document.getElementById("hunts-btn-perfect-moves").addEventListener("click", function () {
      var species = (document.getElementById("hunts-species").value || "").trim() || "Blastoise";
      var level = parseInt(document.getElementById("hunts-level").value, 10) || 100;
      hub.sendAction("hunts_perfect_moveset", { species: species, level: level });
    });
    document.getElementById("hunts-btn-compare-all").addEventListener("click", function () {
      switchHuntsSubmode("spots");
    });
    document.getElementById("hunts-close-compare-all").addEventListener("click", function () {
      document.getElementById("hunts-compare-all-card").classList.add("is-hidden");
    });

    var autoReRunIds = [
      "hunts-level",
      "hunts-iv-pct",
      "hunts-nature",
      "hunts-shiny",
      "hunts-exp-share",
      "hunts-target-level",
      "hunts-xp-bonus",
      "hunts-badge-kanto",
      "hunts-badge-johto",
      "hunts-badge-hoenn",
      "hunts-badge-sinnoh",
      "hunts-include-passes",
      "hunts-filter-tlvl",
      "hunts-filter-risk",
      "hunts-filter-search"
    ];
    for (var k = 0; k < autoReRunIds.length; k++) {
      var el = document.getElementById(autoReRunIds[k]);
      if (el) el.addEventListener("change", runHuntsSimulation);
    }

    var headEl = document.getElementById("hunts-table-head");
    if (headEl) {
      headEl.addEventListener("click", function (ev) {
        var btn = ev.target.closest("[data-sort]");
        if (!btn) return;
        var key = btn.getAttribute("data-sort");
        if (local.huntsSortKey === key) {
          local.huntsSortDir = local.huntsSortDir === "desc" ? "asc" : "desc";
        } else {
          local.huntsSortKey = key;
          local.huntsSortDir = key === "risk_pct" || key === "time_to_next_level_secs" ? "asc" : "desc";
        }
        updateHuntsSortHeaders();
        renderHuntsResults();
      });
    }
  }

  function switchHuntsSubmode(mode) {
    local.huntsSubmode = mode || "detail";
    var btns = document.querySelectorAll("#hunts-submode-bar [data-hunts-mode]");
    for (var i = 0; i < btns.length; i++) {
      btns[i].classList.toggle("is-active", btns[i].getAttribute("data-hunts-mode") === local.huntsSubmode);
    }
    var spotsEl = document.getElementById("hunts-mode-spots");
    var detailEl = document.getElementById("hunts-mode-detail");
    var routeEl = document.getElementById("hunts-mode-route");
    if (spotsEl) spotsEl.classList.toggle("is-hidden", local.huntsSubmode !== "spots");
    if (detailEl) detailEl.classList.toggle("is-hidden", local.huntsSubmode !== "detail");
    if (routeEl) routeEl.classList.toggle("is-hidden", local.huntsSubmode !== "route");

    if (local.huntsSubmode === "spots") {
      hub.sendAction("hunts_compare_all", {
        account_id: local.huntsAccountId || null,
        filters: readHuntsFilters()
      });
    } else if (local.huntsSubmode === "route") {
      var st = hub.getState();
      syncRoutePickerControls(st);
      renderRoutePickerList(st);
      if (!local.huntsRouteId) {
        var idx = (st && st.catalog_meta && st.catalog_meta.hunts_index) || [];
        var bestId = (local.huntsLastSim && local.huntsLastSim.results && local.huntsLastSim.results[0] && local.huntsLastSim.results[0].hunt_id) || (idx[0] && idx[0].id) || "";
        local.huntsRouteId = bestId;
      }
      if (local.huntsRouteId) {
        renderRoutePickerList(st);
        runRouteSimulation(local.huntsRouteId);
      }
    }
  }

  function openRouteSimulatorFor(huntId) {
    if (!huntId) return;
    local.huntsRouteId = huntId;
    switchHuntsSubmode("route");
  }

  function syncRoutePickerControls(state) {
    var rPicker = document.getElementById("route-owned-picker");
    var mainPicker = document.getElementById("hunts-owned-picker");
    if (rPicker) {
      var prev = (mainPicker && mainPicker.value) || rPicker.value;
      rPicker.innerHTML = ownedPickerOptionsHtml(state, local.huntsAccountId);
      if (prev) rPicker.value = prev;
    }
    var regSel = document.getElementById("route-region-filter");
    var regions = (state && state.catalog_meta && state.catalog_meta.regions) || [];
    if (regSel && regSel.options.length <= 1 && regions.length) {
      regSel.innerHTML =
        '<option value="">Todas as regiões</option>' +
        regions
          .map(function (r) {
            return '<option value="' + escapeHtml(r) + '">' + escapeHtml(r) + "</option>";
          })
          .join("");
      if (local.huntsRouteRegion) regSel.value = local.huntsRouteRegion;
    }
  }

  function renderRoutePickerList(state) {
    var listEl = document.getElementById("route-picker-list");
    if (!listEl) return;
    var hunts = (state && state.catalog_meta && state.catalog_meta.hunts_index) || [];
    var filtered = hunts.filter(function (h) {
      if (local.huntsRouteRegion && h.region !== local.huntsRouteRegion) return false;
      if (local.huntsRouteSearch) {
        var hay = (h.name + " " + h.enemy_species + " " + h.region).toLowerCase();
        if (hay.indexOf(local.huntsRouteSearch) === -1) return false;
      }
      return true;
    });
    if (!filtered.length) {
      listEl.innerHTML = '<div class="empty-state">Nenhuma rota encontrada.</div>';
      return;
    }
    listEl.innerHTML = filtered
      .slice(0, 120)
      .map(function (h) {
        var isSel = h.id === local.huntsRouteId;
        return (
          '<button type="button" class="route-list-item' +
          (isSel ? " is-selected" : "") +
          '" data-route-id="' +
          escapeHtml(h.id) +
          '">' +
          pokemonSpriteHtml(h.enemy_species || h.name, { size: 28 }) +
          '<div class="route-pick-body">' +
          '  <div class="route-pick-name">' +
          escapeHtml(h.name) +
          "</div>" +
          '  <div class="item-meta">Nv ' +
          escapeHtml(h.level) +
          " · " +
          escapeHtml(h.region) +
          "</div>" +
          "</div>" +
          "</button>"
        );
      })
      .join("");
  }

  function buildCurrentHuntsPokemonPayload() {
    var speciesEl = document.getElementById("hunts-species");
    var species = (speciesEl && speciesEl.value.trim()) || "Blastoise";
    var level = parseInt((document.getElementById("hunts-level") || {}).value, 10) || 100;
    var ivPct = parseFloat((document.getElementById("hunts-iv-pct") || {}).value);
    var nature = ((document.getElementById("hunts-nature") || {}).value) || "Hardy";
    var targetRaw = (((document.getElementById("hunts-target-level") || {}).value) || "").trim();
    var vip = Boolean((document.getElementById("hunts-vip") || {}).checked);
    var isShiny = Boolean((document.getElementById("hunts-shiny") || {}).checked);
    var expShare = Boolean((document.getElementById("hunts-exp-share") || {}).checked);
    var xpBonus = parseFloat((document.getElementById("hunts-xp-bonus") || {}).value);
    var tlvlRaw = (((document.getElementById("hunts-filter-tlvl") || {}).value) || "").trim();

    var st = hub.getState();
    var partyCount = 1;
    var tStates = (st && st.trainer_states) || [];
    for (var i = 0; i < tStates.length; i++) {
      if (!local.huntsAccountId || tStates[i].account_id === local.huntsAccountId) {
        var pc = (tStates[i].party || []).length;
        if (pc > 0) {
          partyCount = Math.min(6, pc);
          break;
        }
      }
    }
    if (expShare && partyCount < 2) partyCount = 2;

    return {
      species: species,
      level: level,
      iv_pct: isNaN(ivPct) ? 50 : ivPct,
      nature: nature,
      vip_active: vip,
      xp_bonus_mult: isNaN(xpBonus) || xpBonus <= 0 ? 1.0 : xpBonus,
      is_shiny: isShiny,
      target_level: targetRaw ? parseInt(targetRaw, 10) : null,
      trainer_level: tlvlRaw ? parseInt(tlvlRaw, 10) : null,
      exp_share_active: expShare,
      exp_share_party_count: partyCount,
      moves: local.huntsMoves || []
    };
  }

  function runRouteSimulation(huntId) {
    if (!huntId) return;
    hub.sendAction("hunts_simulate_route", {
      account_id: local.huntsAccountId || null,
      hunt_id: huntId,
      pokemon: buildCurrentHuntsPokemonPayload(),
      filters: readHuntsFilters()
    });
  }

  function renderRouteSimOutput(data) {
    var out = document.getElementById("hunts-route-sim-output");
    if (!out) return;
    if (!data || !data.found || !data.route) {
      out.innerHTML = '<div class="empty-state">Selecione uma rota à esquerda para simular.</div>';
      return;
    }
    var r = data.route;
    var movesLine = (data.moves || [])
      .map(function (m) { return m.name; })
      .join(", ");
    var verdictCls =
      r.risk_level === "safe" ? "" : r.risk_level === "danger" ? " is-warn" : " is-bad";
    var betterHtml = "";
    if (data.better_route) {
      betterHtml =
        '<div class="route-better-strip">' +
        "  <div>Para ele, rende mais em <strong>" +
        escapeHtml(data.better_route.hunt_name) +
        "</strong>: <strong>" +
        escapeHtml(formatXpHour(data.better_route.trainer_xp_per_hour)) +
        "</strong> (+" +
        Number(data.better_route.gain_pct).toFixed(0) +
        "%).</div>" +
        '  <button type="button" class="btn btn-secondary btn-sm" data-jump-route="' +
        escapeHtml(data.better_route.hunt_id) +
        '">Ver essa rota</button>' +
        "</div>";
    }

    var ownedRows = (data.owned_on_route || [])
      .slice(0, 20)
      .map(function (o) {
        var rCls = o.risk_level === "safe" ? "risk-safe" : o.risk_level === "danger" ? "risk-danger" : "risk-high";
        return (
          "<tr>" +
          '<td><span class="poke-inline-sm">' +
          pokemonSpriteHtml(o.species, { size: 32, isShiny: o.is_shiny }) +
          "<strong>" +
          escapeHtml(o.species) +
          " Nv. " +
          o.level +
          (o.is_shiny ? " ★" : "") +
          "</strong></span></td>" +
          '<td><span class="badge ' + rCls + '">' + escapeHtml(o.risk_label) + "</span></td>" +
          '<td class="num">' + formatNumber(Math.round(o.kills_per_hour)) + "</td>" +
          '<td class="num"><strong>' + escapeHtml(formatCompactPt(o.trainer_xp_per_hour)) + "</strong></td>" +
          '<td class="num">' + escapeHtml(formatCompactPt(o.pokemon_xp_per_hour)) + "</td>" +
          "</tr>"
        );
      })
      .join("");

    out.innerHTML =
      '<div class="hero-best-farm mb-0">' +
      '  <div class="hero-best-head">' +
      '    <div class="poke-inline">' +
      pokemonSpriteHtml(r.enemy_species || r.hunt_name, { size: 40 }) +
      '      <h3 class="hero-best-name">' + escapeHtml(r.hunt_name) + "</h3>" +
      "    </div>" +
      '    <span class="badge badge-accent">' + escapeHtml(data.species) + " Nv. " + data.level + (movesLine ? " · " + escapeHtml(movesLine) : "") + "</span>" +
      "  </div>" +
      '  <div class="hero-subline">' +
      escapeHtml(r.region) +
      " · selvagens até o nível " + r.enemy_level +
      " · até " + (r.horde_size || 1) + " de uma vez" +
      (r.move_is_aoe ? " · golpe em área" : " · alvo único") +
      "  </div>" +
      '  <div class="route-kpi-5">' +
      '    <div class="hero-kpi-box"><strong>' + escapeHtml(formatCompactPt(r.model_xp_per_hour)) + "</strong><span>XP treinador/h</span></div>" +
      '    <div class="hero-kpi-box"><strong>' + escapeHtml(formatCompactPt(r.pokemon_xp_per_hour)) + "</strong><span>XP do Pokémon/h</span></div>" +
      '    <div class="hero-kpi-box"><strong>' + formatNumber(Math.round(r.kills_per_hour)) + "</strong><span>abates/h</span></div>" +
      '    <div class="hero-kpi-box"><strong>' + escapeHtml(r.time_to_next_level_label) + "</strong><span>até o nível " + (data.level + 1) + "</span></div>" +
      '    <div class="hero-kpi-box"><strong>' + (r.measured_xp_per_hour ? escapeHtml(formatCompactPt(r.measured_xp_per_hour)) : "—") + "</strong><span>sua média medida</span></div>" +
      "  </div>" +
      "</div>" +
      '<div class="route-verdict-banner' + verdictCls + '">' +
      '  <div class="route-verdict-tag">' + escapeHtml(data.verdict_badge) + "</div>" +
      '  <div><strong>' + escapeHtml(data.verdict_title) + '</strong><div class="item-meta mt-xs">' + escapeHtml(data.verdict_detail) + "</div></div>" +
      "</div>" +
      betterHtml +
      '<div class="card">' +
      '  <div class="card-header"><h2>Seus Pokémon nesta rota</h2><span class="muted-label">' + (data.owned_on_route || []).length + " Pokémon</span></div>" +
      '  <div class="table-wrap">' +
      (ownedRows
        ? '<table class="data-table"><thead><tr><th>Pokémon</th><th>Segurança</th><th class="num">Abates/h</th><th class="num">XP Treinador/h</th><th class="num">XP Poké/h</th></tr></thead><tbody>' +
          ownedRows +
          "</tbody></table>"
        : '<div class="empty-state">Nenhum Pokémon lido das suas contas ainda. Abra o pokeafk.io para comparar seu time nesta rota.</div>') +
      "  </div>" +
      "</div>";
  }

  var SORT_LABELS = {
    effective_xp_per_hour: "XP/h",
    xp_per_kill: "XP/Abate",
    pokemon_xp_per_hour: "XP Poké/h",
    kills_per_hour: "Abates/h",
    risk_pct: "Segurança",
    measured_xp_per_hour: "Medido",
    time_to_next_level_secs: "Próx. Nv."
  };

  function updateHuntsSortHeaders() {
    var btns = document.querySelectorAll("#hunts-table-head [data-sort]");
    for (var i = 0; i < btns.length; i++) {
      var b = btns[i];
      var key = b.getAttribute("data-sort");
      var th = b.closest("th");
      var isAct = key === local.huntsSortKey;
      var arrow = isAct ? (local.huntsSortDir === "asc" ? " ↑" : " ↓") : "";
      b.textContent = (SORT_LABELS[key] || key) + arrow;
      b.classList.toggle("is-sorted", isAct);
      if (th) {
        th.setAttribute("aria-sort", isAct ? (local.huntsSortDir === "asc" ? "ascending" : "descending") : "none");
      }
    }
  }

  function updateHuntsTrainerSummary() {
    var el = document.getElementById("hunts-trainer-summary");
    if (!el) return;
    var bk = document.getElementById("hunts-badge-kanto") ? document.getElementById("hunts-badge-kanto").value : "8";
    var bj = document.getElementById("hunts-badge-johto") ? document.getElementById("hunts-badge-johto").value : "8";
    var bh = document.getElementById("hunts-badge-hoenn") ? document.getElementById("hunts-badge-hoenn").value : "8";
    var bonus = parseFloat(document.getElementById("hunts-xp-bonus") ? document.getElementById("hunts-xp-bonus").value : "1") || 1;
    var bs = document.getElementById("hunts-badge-sinnoh") ? document.getElementById("hunts-badge-sinnoh").value : "8";
    el.textContent = bk + "·" + bj + "·" + bh + "·" + bs + " · " + bonus.toFixed(2).replace(".", ",") + "× XP";
  }

  // VIP, bônus e nível são da conta: trocam junto com ela. Um bônus digitado à mão fica.
  function applyTrainerToHunts(vip, trainerLevel) {
    document.getElementById("hunts-vip").checked = vip;
    var bonusEl = document.getElementById("hunts-xp-bonus");
    var bonus = parseFloat(bonusEl.value) || 1.0;
    if (vip && bonus <= 1.01) {
      bonusEl.value = "1.25";
    } else if (!vip && Math.abs(bonus - 1.25) < 0.01) {
      bonusEl.value = "1.00";
    }
    document.getElementById("hunts-filter-tlvl").value = trainerLevel ? String(trainerLevel) : "";
  }

  // Conta ainda sem Pokémon lido: volta ao padrão em vez de herdar o da conta anterior.
  function resetHuntsPokemon(state) {
    ["hunts-species", "hunts-level", "hunts-iv-pct"].forEach(function (id) {
      var el = document.getElementById(id);
      el.value = el.defaultValue;
    });
    document.getElementById("hunts-nature").value = "Hardy";
    document.getElementById("hunts-shiny").checked = false;
    var trainer = ((state && state.trainer_states) || []).filter(function (ts) {
      return ts.account_id === local.huntsAccountId;
    })[0] || {};
    applyTrainerToHunts(Boolean(trainer.vip_active), trainer.trainer_level);
    local.huntsMoves = [];
    local.huntsMovesSource = "default";
    local.huntsManualEdit = false;
  }

  function applyOwnedPokemonToHunts(item) {
    var m = item.mon;
    document.getElementById("hunts-species").value = m.species || "Blastoise";
    document.getElementById("hunts-level").value = String(m.level || 100);
    var hasIv = m.iv_pct !== null && m.iv_pct !== undefined;
    document.getElementById("hunts-iv-pct").value = hasIv ? Number(m.iv_pct).toFixed(1) : "50";
    document.getElementById("hunts-nature").value = m.nature || "Hardy";
    document.getElementById("hunts-shiny").checked = Boolean(m.is_shiny);
    applyTrainerToHunts(Boolean(item.vip_active), item.trainer_level);
    local.huntsManualEdit = false;
    local.huntsAppliedMon = JSON.stringify(m);
    if (m.moves && m.moves.length) {
      local.huntsMoves = m.moves.slice(0, 4).map(function (mv) {
        return {
          name: mv.name,
          move_type: mv.move_type || null,
          power: mv.power || null,
          cooldown_secs: mv.cooldown_secs || null,
          is_aoe: mv.is_aoe === true ? true : null
        };
      });
      local.huntsMovesSource = "game";
    } else {
      local.huntsMoves = [];
      local.huntsMovesSource = "default";
    }
  }

  function syncHuntsAccountContext(state, autoSelectLead) {
    var pillsWrap = document.getElementById("hunts-account-pills");
    if (pillsWrap) {
      pillsWrap.innerHTML = renderAccountPillsHtml(
        (state && state.accounts) || [],
        local.huntsAccountId,
        "data-hunts-acc"
      );
    }
    var picker = document.getElementById("hunts-owned-picker");
    var owned = allOwnedPokemon(state, local.huntsAccountId);
    if (picker) {
      var prev = picker.value;
      picker.innerHTML = ownedPickerOptionsHtml(state, local.huntsAccountId);
      if (prev && !autoSelectLead) {
        picker.value = prev;
        // O jogo mostrou algo novo deste Pokémon (nível, golpes, IVs): acompanha, a menos que o
        // usuário tenha editado o formulário.
        if (!local.huntsManualEdit && local.huntsMovesSource !== "perfect" && local.huntsMovesSource !== "custom") {
          for (var oi = 0; oi < owned.length; oi++) {
            if (owned[oi].key === prev) {
              if (JSON.stringify(owned[oi].mon) !== local.huntsAppliedMon) {
                applyOwnedPokemonToHunts(owned[oi]);
                runHuntsSimulation();
              }
              break;
            }
          }
        }
      } else if (owned.length > 0 && (autoSelectLead || !local.huntsAutoSelectedOwned)) {
        local.huntsAutoSelectedOwned = true;
        picker.value = owned[0].key;
        applyOwnedPokemonToHunts(owned[0]);
        local.huntsAutoSimulated = true;
        runHuntsSimulation();
      } else if (autoSelectLead) {
        resetHuntsPokemon(state);
        runHuntsSimulation();
      }
    }
  }

  function updateRegionsLabelCount() {
    var lbl = document.getElementById("hunts-regions-label");
    if (!lbl) return;
    var all = document.querySelectorAll("#hunts-region-chips input");
    var checked = document.querySelectorAll("#hunts-region-chips input:checked");
    lbl.textContent = "Regiões (" + checked.length + "/" + all.length + ")";
  }

  function populateHuntsChips(state) {
    var meta = state && state.catalog_meta;
    if (!meta) return;
    var regWrap = document.getElementById("hunts-region-chips");
    if (regWrap && meta.regions && meta.regions.length) {
      var prevKey = regWrap.dataset.regionsKey || "";
      var nextKey = meta.regions.join("|");
      if (prevKey !== nextKey) {
        var prevUnchecked = {};
        var oldInputs = regWrap.querySelectorAll("input");
        var noneSelected = oldInputs.length > 0 && !regWrap.querySelector("input:checked");
        for (var oi = 0; oi < oldInputs.length; oi++) {
          if (!oldInputs[oi].checked) prevUnchecked[oldInputs[oi].value] = true;
        }
        regWrap.dataset.regionsKey = nextKey;
        regWrap.innerHTML = meta.regions
          .map(function (r) {
            var hint = REGION_HINTS[r] || r;
            var isChk = !noneSelected && !prevUnchecked[r];
            return (
              '<label class="chip-toggle' + (isChk ? " is-checked" : "") + '"><input class="sr-only" type="checkbox" value="' +
              escapeHtml(r) +
              '"' + (isChk ? " checked" : "") + " />" +
              escapeHtml(hint) +
              "</label>"
            );
          })
          .join("");
        if (!regWrap.dataset.bound) {
          regWrap.dataset.bound = "1";
          regWrap.addEventListener("change", function (ev) {
            var lbl = ev.target.closest(".chip-toggle");
            if (lbl) lbl.classList.toggle("is-checked", ev.target.checked);
            updateRegionsLabelCount();
            runHuntsSimulation();
          });
        }
        updateRegionsLabelCount();
        // As regiões mudam quando o bundle vivo chega: o ranking na tela ficou para trás.
        if (oldInputs.length) runHuntsSimulation();
      }
    }
  }

  function readHuntsFilters() {
    var tlvlRaw = (document.getElementById("hunts-filter-tlvl").value || "").trim();
    var riskRaw = document.getElementById("hunts-filter-risk").value || "";
    var searchRaw = (document.getElementById("hunts-filter-search").value || "").trim();

    var bk = parseInt(document.getElementById("hunts-badge-kanto").value, 10);
    var bj = parseInt(document.getElementById("hunts-badge-johto").value, 10);
    var bh = parseInt(document.getElementById("hunts-badge-hoenn").value, 10);
    var bs = parseInt(document.getElementById("hunts-badge-sinnoh").value, 10);

    var regions = [];
    var allRegInputs = document.querySelectorAll("#hunts-region-chips input");
    var regInputs = document.querySelectorAll("#hunts-region-chips input:checked");
    for (var i = 0; i < regInputs.length; i++) regions.push(regInputs[i].value);
    if (allRegInputs.length > 0 && regions.length === 0) {
      regions = ["__none__"];
    }

    return {
      trainer_level: tlvlRaw ? parseInt(tlvlRaw, 10) : null,
      badges_by_region: {
        kanto: isNaN(bk) ? 8 : Math.max(0, Math.min(8, bk)),
        johto: isNaN(bj) ? 8 : Math.max(0, Math.min(8, bj)),
        hoenn: isNaN(bh) ? 8 : Math.max(0, Math.min(8, bh)),
        sinnoh: isNaN(bs) ? 8 : Math.max(0, Math.min(8, bs))
      },
      regions: regions,
      include_locked_passes: Boolean(document.getElementById("hunts-include-passes").checked),
      max_risk: riskRaw || null,
      search: searchRaw || null
    };
  }

  function runHuntsSimulation() {
    var speciesEl = document.getElementById("hunts-species");
    if (!speciesEl) return;
    updateHuntsTrainerSummary();
    hub.sendAction("hunts_simulate", {
      account_id: local.huntsAccountId || null,
      pokemon: buildCurrentHuntsPokemonPayload(),
      filters: readHuntsFilters()
    });
  }

  // Golpes do formulário com tipo e potência do simulador. Só para exibir: o que o motor
  // calculou não vira golpe do usuário.
  function shownHuntsMoves() {
    var simulated = (local.huntsLastSim && local.huntsLastSim.moves) || [];
    if (!local.huntsMoves.length) return simulated;
    return local.huntsMoves.map(function (mv) {
      var name = String(mv.name || "").toLowerCase();
      return simulated.filter(function (s) { return String(s.name || "").toLowerCase() === name; })[0] || mv;
    });
  }

  function renderHuntsMonSummaryAndMoves(state) {
    var sim = local.huntsLastSim;
    var sumEl = document.getElementById("hunts-mon-summary");
    var movesEl = document.getElementById("hunts-moves-grid");
    if (!sumEl || !movesEl) return;

    var spName = (sim && sim.species) || (document.getElementById("hunts-species") ? document.getElementById("hunts-species").value : "Blastoise");
    var lvl = (sim && sim.level) || (document.getElementById("hunts-level") ? document.getElementById("hunts-level").value : 133);
    var ivPct = parseFloat(document.getElementById("hunts-iv-pct") ? document.getElementById("hunts-iv-pct").value : "50");
    if (isNaN(ivPct)) ivPct = 50;
    var iv186 = Math.round((ivPct / 100) * 186);
    var nat = document.getElementById("hunts-nature") ? document.getElementById("hunts-nature").value : "Hardy";
    var isShiny = Boolean(document.getElementById("hunts-shiny") && document.getElementById("hunts-shiny").checked);
    var typesHtml = ((sim && sim.types) || [])
      .map(function (t) { return renderTypePill(t, colorForPtType(state, t)); })
      .join(" ");

    sumEl.innerHTML =
      '<div class="mon-portrait-stage' + (isShiny ? " is-shiny" : "") + '">' +
      pokemonSpriteHtml(spName, { size: 88, isShiny: isShiny }) +
      "</div>" +
      '<div class="mon-summary-header">' +
      '  <div class="mon-summary-title">' +
      escapeHtml(spName) +
      (isShiny ? ' <span class="badge badge-shiny">' + svgIcon("star", "icon-sm") + " Shiny</span>" : "") +
      "  </div>" +
      '  <span class="badge badge-accent">Nv. ' + escapeHtml(lvl) + "</span>" +
      "</div>" +
      '<div class="chip-group mt-xs mb-sm">' + typesHtml + "</div>" +
      '<div class="item-meta">' + escapeHtml(nat) + " · IV " + iv186 + "/186 (" + ivPct.toFixed(0) + "%)" +
      (sim && sim.stats ? " · HP " + formatNumber(sim.stats.hp) + " · Bulk " + Number(sim.stats.bulk_index).toFixed(0) : "") +
      "</div>";

    var srcBadge = document.getElementById("hunts-moves-source");
    if (srcBadge) {
      if (local.huntsMovesSource === "game") {
        srcBadge.className = "badge badge-capture";
        srcBadge.textContent = "Lido do jogo";
        srcBadge.title = "Golpes lidos da barra de batalha / resumo do seu Pokémon. Clique em qualquer golpe para editar.";
      } else if (local.huntsMovesSource === "perfect") {
        srcBadge.className = "badge badge-accent";
        srcBadge.textContent = "Moveset perfeito";
        srcBadge.title = "Moveset otimizado pelo motor. Clique em qualquer golpe para editar.";
      } else if (local.huntsMovesSource === "custom") {
        srcBadge.className = "badge badge-accent";
        srcBadge.textContent = "Editado";
        srcBadge.title = "Golpes editados manualmente. Clique em qualquer golpe para trocar.";
      } else {
        srcBadge.className = "badge badge-neutral";
        srcBadge.textContent = "Padrão da espécie";
        srcBadge.title = "Abra o resumo do Pokémon ou entre em batalha para ler os golpes reais, ou clique em um golpe para editar.";
      }
    }

    var moves = shownHuntsMoves();
    var tiles = [];
    for (var i = 0; i < 4; i++) {
      var mv = moves[i];
      if (mv) {
        var tLabel = ptTypeLabel(state, mv.move_type);
        var tColor = colorForPtType(state, tLabel);
        tiles.push(
          '<div class="move-tile is-clickable" data-move-slot="' + i + '" title="Clique para trocar este golpe">' +
          '  <div class="move-tile-head"><span>' + escapeHtml(mv.name) + '</span><span class="move-tile-power">' + escapeHtml(mv.power || "—") + "</span></div>" +
          '  <div class="move-tile-meta">' +
          '<span class="move-type-dot" style="background:' + escapeHtml(tColor) + ';"></span>' +
          '<span>' + escapeHtml(tLabel) + "</span>" +
          '<span>· ' + Number(mv.cooldown_secs || 1.5).toFixed(1) + "s</span>" +
          (mv.is_aoe ? ' <span class="badge badge-capture">ÁREA</span>' : "") +
          "  </div>" +
          "</div>"
        );
      } else {
        tiles.push(
          '<div class="move-tile is-clickable is-empty-slot" data-move-slot="' + i + '" title="Clique para adicionar um golpe"><div class="move-tile-head"><span>Slot ' + (i + 1) + '</span><span class="move-tile-power">—</span></div><div class="move-tile-meta">+ Escolher golpe</div></div>'
        );
      }
    }
    movesEl.innerHTML = tiles.join("");
  }

  function findActiveHuntForContext(state) {
    var live = (state && state.live_hunts) || [];
    for (var i = 0; i < live.length; i++) {
      if (!local.huntsAccountId || live[i].account_id === local.huntsAccountId) {
        return live[i];
      }
    }
    var tStates = (state && state.trainer_states) || [];
    for (var j = 0; j < tStates.length; j++) {
      if (local.huntsAccountId && tStates[j].account_id !== local.huntsAccountId) continue;
      if (tStates[j].current_hunt && tStates[j].current_hunt.hunt_name) {
        return {
          account_id: tStates[j].account_id,
          hunt_name: tStates[j].current_hunt.hunt_name,
          elapsed_minutes: 0,
          current_xp_per_hour: tStates[j].current_hunt.xp_per_hour_real || null,
          promoted_to_measured: false
        };
      }
    }
    return null;
  }

  function renderHuntsLiveBanner(state) {
    var banner = document.getElementById("hunts-live-banner");
    if (!banner) return;
    var live = (state && state.live_hunts) || [];
    var tStates = (state && state.trainer_states) || [];
    var combined = [];
    for (var i = 0; i < live.length; i++) {
      if (!local.huntsAccountId || live[i].account_id === local.huntsAccountId) {
        combined.push(live[i]);
      }
    }
    for (var j = 0; j < tStates.length; j++) {
      if (local.huntsAccountId && tStates[j].account_id !== local.huntsAccountId) continue;
      if (tStates[j].current_hunt && tStates[j].current_hunt.hunt_name) {
        var exists = combined.some(function (x) { return x.account_id === tStates[j].account_id; });
        if (!exists) {
          combined.push({
            account_id: tStates[j].account_id,
            hunt_name: tStates[j].current_hunt.hunt_name,
            elapsed_minutes: 0,
            current_xp_per_hour: tStates[j].current_hunt.xp_per_hour_real || null,
            promoted_to_measured: false
          });
        }
      }
    }
    if (!combined.length) {
      banner.classList.add("is-hidden");
      return;
    }
    var measured = (state && state.measured_hunts) || {};
    banner.classList.remove("is-hidden");
    banner.innerHTML =
      '<div class="stack-tight">' +
      combined
        .map(function (item) {
          var mEntry = measured[item.hunt_name];
          var avgTxt = mEntry ? " · média " + formatXpHour(mEntry.avg_xp_per_hour_real) + " (" + mEntry.session_count + "×)" : "";
          var statusBadge = item.promoted_to_measured
            ? '<span class="badge badge-capture">Salvo em Medido</span>'
            : '<span class="badge badge-neutral">' + Number(item.elapsed_minutes || 0).toFixed(1) + " min</span>";
          var xpTxt = item.current_xp_per_hour
            ? " · <strong>" + formatXpHour(item.current_xp_per_hour) + " real</strong>"
            : "";
          return (
            '<div class="live-hunt-item">' +
            '<span class="badge badge-accent">CAÇANDO AGORA</span>' +
            pokemonSpriteHtml(item.hunt_name, { size: 24 }) +
            "<strong>" + escapeHtml(accountName(item.account_id)) + ":</strong> " +
            escapeHtml(item.hunt_name) +
            xpTxt +
            escapeHtml(avgTxt) +
            " " +
            statusBadge +
            "</div>"
          );
        })
        .join("") +
      "</div>";
  }

  function renderHuntsResults() {
    var state = hub.getState();
    var sim = local.huntsLastSim;
    renderHuntsMonSummaryAndMoves(state);

    var heroWrap = document.getElementById("hunts-hero-wrap");
    var tbody = document.getElementById("hunts-table-body");
    var countEl = document.getElementById("hunts-results-count");
    if (!tbody || !sim) return;

    var allRows = (sim.results || []).slice();
    var topRanked = allRows.slice().sort(function (a, b) {
      return (b.effective_xp_per_hour || 0) - (a.effective_xp_per_hour || 0);
    });
    var maxXp = topRanked.length ? Math.max(topRanked[0].effective_xp_per_hour || 1, 1) : 1;

    if (heroWrap) {
      if (!topRanked.length) {
        heroWrap.innerHTML =
          '<div class="empty-state">' +
          (sim.species_recognized === false
            ? "Não reconheci a espécie “" + escapeHtml(sim.species) + "”. Escolha uma da lista para simular."
            : "Nenhuma caçada disponível para os filtros atuais.") +
          "</div>";
      } else {
        // Prefere o melhor spot seguro (ou Perigo se não houver seguro) no Hero
        var safeRanked = topRanked.filter(function (r) { return r.risk_level === "safe" && (r.kills_per_hour || 0) > 0; });
        var dangerRanked = topRanked.filter(function (r) { return r.risk_level === "danger" && (r.kills_per_hour || 0) > 0; });
        var heroPool = safeRanked.length ? safeRanked : (dangerRanked.length ? dangerRanked : topRanked);
        var best = heroPool[0];
        var activeHunt = findActiveHuntForContext(state);
        var compareNote = "";
        if (activeHunt && activeHunt.hunt_name) {
          var activeRow = allRows.filter(function (r) {
            return r.hunt_name.toLowerCase() === activeHunt.hunt_name.toLowerCase();
          })[0];
          var curRate = (activeRow && activeRow.effective_xp_per_hour) || activeHunt.current_xp_per_hour || 0;
          if (curRate > 0 && best.hunt_name.toLowerCase() !== activeHunt.hunt_name.toLowerCase()) {
            var diffPct = ((best.effective_xp_per_hour - curRate) / curRate) * 100;
            if (Math.abs(diffPct) >= 1) {
              compareNote =
                '<div class="hero-compare-note">Você está em <strong>' +
                escapeHtml(activeHunt.hunt_name) +
                "</strong> (" +
                escapeHtml(formatXpHour(curRate)) +
                "): trocar rende <strong>" +
                (diffPct > 0 ? "+" : "") +
                diffPct.toFixed(0) +
                "%</strong>.</div>";
            }
          }
        }

        // Top 3 + Mais segura (4º card verde esmeralda como no SkyAFK 2.6.4)
        var top3 = topRanked.slice(0, 3);
        var top3Ids = top3.map(function (r) { return r.hunt_id; });
        var safePool = topRanked.filter(function (r) {
          return r.risk_level === "safe" && top3Ids.indexOf(r.hunt_id) === -1;
        });
        safePool.sort(function (a, b) {
          if (Math.abs((a.risk_pct || 0) - (b.risk_pct || 0)) > 2) {
            return (a.risk_pct || 0) - (b.risk_pct || 0);
          }
          return (b.effective_xp_per_hour || 0) - (a.effective_xp_per_hour || 0);
        });
        var safest = safePool[0] || topRanked[3] || null;
        var stripCards = top3.map(function (r, idx) {
          return { row: r, label: "Top " + (idx + 1), cls: idx === 0 ? " is-top1" : "" };
        });
        if (safest) {
          stripCards.push({ row: safest, label: "Mais segura", cls: " is-safest" });
        }

        var top4Html = stripCards
          .map(function (entry) {
            var r = entry.row;
            return (
              '<button type="button" class="top4-card' + entry.cls + '" data-open-route="' + escapeHtml(r.hunt_id) + '">' +
              '  <span class="top4-rank">' + escapeHtml(entry.label) + "</span>" +
              '  <span class="poke-inline-sm">' + pokemonSpriteHtml(r.enemy_species || r.hunt_name, { size: 22 }) + '<span class="top4-title" title="' + escapeHtml(r.hunt_name) + '">' + escapeHtml(r.hunt_name) + "</span></span>" +
              '  <span class="top4-xp">' + escapeHtml(formatXpHour(r.pokemon_xp_per_hour || r.effective_xp_per_hour)) + "</span>" +
              '  <span class="item-meta">Nv ' + r.enemy_level + " · " + escapeHtml(r.region) + " · " + escapeHtml(r.risk_label.toLowerCase()) + "</span>" +
              "</button>"
            );
          })
          .join("");

        heroWrap.innerHTML =
          '<div class="hero-best-farm">' +
          '  <div class="hero-best-head">' +
          '    <div class="poke-inline">' +
          pokemonSpriteHtml(best.enemy_species || best.hunt_name, { size: 42 }) +
          '      <h3 class="hero-best-name">' + escapeHtml(best.hunt_name) + "</h3>" +
          "    </div>" +
          '    <span class="badge badge-accent">Melhor farm · ' + escapeHtml(sim.species || "") + " Nv. " + sim.level + "</span>" +
          "  </div>" +
          '  <div class="hero-subline">' +
          "    <span>Nível " + best.enemy_level + "</span>" +
          "    <span>· " + formatNumber(Math.round(best.kills_per_hour)) + " abates/h</span>" +
          (best.move_is_aoe ? "<span>· golpe em área no bando (até " + (best.horde_size || 1) + ")</span>" : "<span>· alvo único</span>") +
          "    <span>· dano por abate " + Number(best.risk_pct).toFixed(0) + "% do HP</span>" +
          "    " + riskBadgeHtml(best.risk_level, best.risk_label, null) +
          "  </div>" +
          '  <div class="hero-kpi-row">' +
          '    <div class="hero-kpi-box"><strong>' + escapeHtml(formatCompactPt(best.pokemon_xp_per_hour || best.effective_xp_per_hour)) + "</strong><span>XP do Pokémon/h</span></div>" +
          '    <div class="hero-kpi-box"><strong>' + escapeHtml(formatCompactPt(best.effective_xp_per_hour)) + "</strong><span>XP treinador/h</span></div>" +
          (best.measured_xp_per_hour !== null && best.measured_xp_per_hour !== undefined
            ? '<div class="hero-kpi-box"><strong>' + escapeHtml(formatCompactPt(best.measured_xp_per_hour)) + "</strong><span>sua média medida (" + (best.measured_sessions || 1) + "×)</span></div>"
            : '<div class="hero-kpi-box"><strong>' + escapeHtml(best.time_to_next_level_label) + "</strong><span>próximo nível</span></div>") +
          "  </div>" +
          compareNote +
          "</div>" +
          '<div class="top4-grid">' + top4Html + "</div>";
      }
    }

    var sortKey = local.huntsSortKey;
    var dir = local.huntsSortDir === "asc" ? 1 : -1;
    allRows.sort(function (a, b) {
      var va = a[sortKey];
      var vb = b[sortKey];
      if (va === null || va === undefined) va = -1;
      if (vb === null || vb === undefined) vb = -1;
      return (va - vb) * dir;
    });

    if (countEl) {
      countEl.textContent = allRows.length + (allRows.length === 1 ? " hunt" : " hunts");
    }
    if (!allRows.length) {
      tbody.innerHTML =
        '<tr><td colspan="9" class="cell-center">Nenhuma hunt corresponde aos filtros selecionados.</td></tr>';
      return;
    }

    tbody.innerHTML = allRows
      .slice(0, 200)
      .map(function (r, idx) {
        var pctBar = Math.max(3, Math.min(100, Math.round(((r.effective_xp_per_hour || 0) / maxXp) * 100)));
        var areaTag = r.move_is_aoe || r.horde_size > 1 ? ' <span class="badge badge-capture">ÁREA</span>' : "";
        var typesPills = (r.enemy_types || [])
          .map(function (t) { return renderTypePill(t, colorForPtType(state, t)); })
          .join(" ");
        var measuredHtml =
          r.measured_xp_per_hour !== null && r.measured_xp_per_hour !== undefined
            ? '<span class="measured-cell">' + formatCompactPt(r.measured_xp_per_hour) + '</span> <span class="badge badge-capture">' + (r.measured_sessions || 1) + "×</span>"
            : '<span class="muted-label">—</span>';
        return (
          '<tr class="is-clickable" data-open-route="' + escapeHtml(r.hunt_id) + '" title="Clique para simular esta rota">' +
          '<td class="muted-label-strong">' + (idx + 1) + "</td>" +
          '<td><div class="poke-inline">' + pokemonSpriteHtml(r.enemy_species || r.hunt_name, { size: 30 }) + "<div><strong>" + escapeHtml(r.hunt_name) + "</strong>" + areaTag +
          '<div class="item-meta">' + escapeHtml(r.region) + " · até " + (r.horde_size || 1) + " de uma vez · " + escapeHtml(r.best_move) + " (" + r.type_multiplier + "×)</div>" +
          (typesPills ? '<div class="chip-group mt-xs">' + typesPills + "</div>" : "") +
          "</div></div></td>" +
          '<td class="num"><strong>' + r.enemy_level + "</strong></td>" +
          '<td class="num">' + formatNumber(Math.round(r.kills_per_hour)) + "</td>" +
          '<td class="num">' + riskBadgeHtml(r.risk_level, r.risk_label, null) + '<div class="item-meta">dano ' + Number(r.risk_pct).toFixed(0) + "%</div></td>" +
          '<td class="num">' + escapeHtml(formatCompactPt(r.xp_per_kill)) + "</td>" +
          '<td class="num xp-bar-cell"><strong>' + escapeHtml(formatCompactPt(r.effective_xp_per_hour)) + '</strong><div class="xp-bar-track"><div class="xp-bar-fill" style="width:' + pctBar + '%;"></div></div></td>' +
          '<td class="num"><strong>' + escapeHtml(formatCompactPt(r.pokemon_xp_per_hour)) + '</strong><div class="item-meta">' + escapeHtml(r.time_to_next_level_label) + "</div></td>" +
          '<td class="num">' + measuredHtml + "</td>" +
          "</tr>"
        );
      })
      .join("");
  }

  function renderCompareAllResults(rows) {
    var spotsBody = document.getElementById("hunts-spots-body");
    var card = document.getElementById("hunts-compare-all-card");
    var body = document.getElementById("hunts-compare-all-body");
    var tableHtml;
    if (!rows || !rows.length) {
      tableHtml =
        '<div class="empty-state">Nenhum Pokémon lido do Time/PC ainda. Abra sua conta pokeafk.io normalmente para a ponte passiva ler o Time e o PC.</div>';
    } else {
      tableHtml =
        '<table class="data-table"><thead><tr>' +
        '<th>Conta</th><th>Pokémon</th><th class="num">Nv. / IV</th><th>Melhor Hunt</th><th class="num">XP/h Efetivo</th><th class="num">Medido</th><th class="num">Abates/h</th><th class="num">Segurança</th>' +
        "</tr></thead><tbody>" +
        rows
          .map(function (r) {
            return (
              "<tr>" +
              "<td>" + escapeHtml(accountName(r.account_id)) + ' <span class="badge badge-neutral">' + escapeHtml(r.storage === "pc" ? "PC" : "Time") + "</span></td>" +
              '<td><span class="poke-inline-sm">' + pokemonSpriteHtml(r.species, { size: 28, isShiny: r.is_shiny }) + "<strong>" + (r.is_shiny ? svgIcon("star", "icon-sm icon-gold") + " " : "") + escapeHtml(r.species) + "</strong>" + (r.nickname ? " (" + escapeHtml(r.nickname) + ")" : "") + "</span></td>" +
              '<td class="num">Nv. ' + r.level + " · " + Number(r.iv_pct).toFixed(0) + "%</td>" +
              '<td><span class="poke-inline-sm">' + pokemonSpriteHtml(r.best_hunt_name, { size: 24 }) + "<strong>" + escapeHtml(r.best_hunt_name) + '</strong> <span class="muted-label">(' + escapeHtml(r.best_hunt_region) + ")</span></span></td>" +
              '<td class="num"><strong>' + escapeHtml(formatXpHour(r.effective_xp_per_hour)) + "</strong></td>" +
              '<td class="num">' + (r.measured_xp_per_hour ? '<span class="measured-cell">' + formatCompactPt(r.measured_xp_per_hour) + "</span>" : "—") + "</td>" +
              '<td class="num">' + formatNumber(Math.round(r.kills_per_hour)) + "</td>" +
              '<td class="num">' + riskBadgeHtml(r.risk_level, r.risk_label, r.risk_pct) + "</td>" +
              "</tr>"
            );
          })
          .join("") +
        "</tbody></table>";
    }
    if (spotsBody) spotsBody.innerHTML = tableHtml;
    if (local.huntsSubmode === "detail" && card && body) {
      card.classList.remove("is-hidden");
      body.innerHTML = tableHtml;
    }
  }

  hub.registerTab("hunts", function (container, state) {
    ensureSharedDatalist(state);
    if (container.dataset.initialized !== "1") {
      initHuntsTab(container, state);
    }
    populateHuntsChips(state);
    var natSel = document.getElementById("hunts-nature");
    if (natSel && natSel.options.length <= 1 && state && state.catalog_meta) {
      natSel.innerHTML = natureOptionsHtml(state, "Hardy");
    }
    syncHuntsAccountContext(state, false);
    syncRoutePickerControls(state);
    if (local.huntsSubmode === "route") {
      renderRoutePickerList(state);
    }
    renderHuntsLiveBanner(state);
    renderHuntsMonSummaryAndMoves(state);

    if (!local.huntsAutoSimulated && state && state.catalog_meta) {
      local.huntsAutoSimulated = true;
      runHuntsSimulation();
    }
  });

  hub.onActionResult("hunts_simulate", function (data) {
    local.huntsLastSim = data;
    renderHuntsResults();
  });

  hub.onActionResult("hunts_simulate_route", function (data) {
    local.huntsRouteSim = data;
    renderRouteSimOutput(data);
  });

  hub.onActionResult("hunts_perfect_moveset", function (data) {
    if (!data || !data.moves) return;
    local.huntsMoves = data.moves.slice(0, 4);
    local.huntsMovesSource = "perfect";
    if (data.recommended_nature) {
      var natSel = document.getElementById("hunts-nature");
      if (natSel) natSel.value = data.recommended_nature;
    }
    renderHuntsMonSummaryAndMoves(hub.getState());
    runHuntsSimulation();
  });

  hub.onActionResult("hunts_compare_all", function (data) {
    local.huntsCompareAllRows = (data && data.rows) || [];
    renderCompareAllResults(local.huntsCompareAllRows);
  });

  // =========================================================================
  // 2. ABA CALCULADORA (2.6.4 — Meu Pokémon · Todos os Pokémon · Comparar A × B)
  // =========================================================================

  var CALC_PRESETS = [
    { id: "lv100_kanto_johto", label: "Nv. 100 · Kanto/Johto" },
    { id: "lv150_hoenn", label: "Nv. 150 · Hoenn" },
    { id: "lv350_outland", label: "Nv. 350 · Outland" },
    { id: "lv450_sinnoh", label: "Nv. 450 · Sinnoh" }
  ];

  function initCalculatorTab(container, state) {
    container.innerHTML =
      '<div class="calc-topbar">' +
      '  <div class="row-inline" id="calc-preset-bar">' +
      CALC_PRESETS.map(function (p) {
        return (
          '<button type="button" class="account-pill' +
          (p.id === local.calcPreset ? " is-active" : "") +
          '" data-calc-preset="' +
          p.id +
          '">' +
          escapeHtml(p.label) +
          "</button>"
        );
      }).join("") +
      '    <label class="inline-bonus-label">Bônus XP ×<input id="calc-rank-bonus" type="number" class="input-compact" min="0.5" max="20" step="0.05" value="1.25" /></label>' +
      "  </div>" +
      '  <div class="submode-bar" id="calc-submode-bar" role="tablist" aria-label="Modo da Calculadora">' +
      '    <button type="button" class="submode-btn" data-calc-mode="mine">Meu Pokémon</button>' +
      '    <button type="button" class="submode-btn is-active" data-calc-mode="all">Todos os Pokémon</button>' +
      '    <button type="button" class="submode-btn" data-calc-mode="compare">Comparar A × B</button>' +
      "  </div>" +
      "</div>" +
      '<div id="calc-mode-rankings" class="calc-264-2col">' +
      '  <div class="card">' +
      '    <label class="field"><span>Dos meus Pokémon</span><select id="calc-rank-owned"></select></label>' +
      '    <label class="field mt-sm"><span>Procurar Pokémon</span><input id="calc-rank-search" type="search" placeholder="Nome ou número…" /></label>' +
      '    <label class="field mt-sm"><span>Tipo</span><select id="calc-rank-type"><option value="">Todos</option></select></label>' +
      '    <div id="calc-species-list" class="calc-species-list"></div>' +
      "  </div>" +
      '  <div id="calc-rankings-main" class="stack-list"><div class="empty-state">Calculando fichas PvP, Farm e Coringa…</div></div>' +
      "</div>" +
      '<div id="calc-mode-compare" class="is-hidden">' +
      '<div class="split-grid">' +
      '  <div class="card">' +
      '    <div class="card-header"><h2>Pokémon A</h2><span class="badge badge-accent">Esquerda</span></div>' +
      '    <div class="form-grid">' +
      '      <label class="field field-full"><span>Escolher do Time / PC</span><select id="calc-left-owned"></select></label>' +
      '      <label class="field"><span>Espécie</span><input id="calc-left-species" type="text" list="pokeafk-species-datalist" value="Blastoise" /></label>' +
      '      <label class="field"><span>Nível</span><input id="calc-left-level" type="number" min="1" max="1000" value="133" /></label>' +
      '      <label class="field"><span>IV (%)</span><input id="calc-left-iv" type="number" min="0" max="100" step="0.1" value="75" /></label>' +
      '      <label class="field"><span>Natureza</span><select id="calc-left-nature"></select></label>' +
      '      <label class="checkbox-field field-full"><input id="calc-left-vip" type="checkbox" /><span>VIP ativo (+25% XP)</span></label>' +
      "    </div>" +
      "  </div>" +
      '  <div class="card">' +
      '    <div class="card-header"><h2>Pokémon B</h2><span class="badge badge-capture">Direita</span></div>' +
      '    <div class="form-grid">' +
      '      <label class="field field-full"><span>Escolher do Time / PC</span><select id="calc-right-owned"></select></label>' +
      '      <label class="field"><span>Espécie</span><input id="calc-right-species" type="text" list="pokeafk-species-datalist" value="Swampert" /></label>' +
      '      <label class="field"><span>Nível</span><input id="calc-right-level" type="number" min="1" max="1000" value="133" /></label>' +
      '      <label class="field"><span>IV (%)</span><input id="calc-right-iv" type="number" min="0" max="100" step="0.1" value="75" /></label>' +
      '      <label class="field"><span>Natureza</span><select id="calc-right-nature"></select></label>' +
      '      <label class="checkbox-field field-full"><input id="calc-right-vip" type="checkbox" /><span>VIP ativo (+25% XP)</span></label>' +
      "    </div>" +
      "  </div>" +
      "</div>" +
      '<div class="toolbar">' +
      '  <span class="muted-label">Compare atributos finais, índice de resistência e melhores hunts lado a lado.</span>' +
      '  <button id="calc-btn-compare" class="btn btn-primary" type="button">Comparar Pokémon</button>' +
      "</div>" +
      '<div id="calc-comparison-output" class="stack-list"></div>' +
      "</div>";

    container.dataset.initialized = "1";

    document.getElementById("calc-submode-bar").addEventListener("click", function (ev) {
      var btn = ev.target.closest("[data-calc-mode]");
      if (!btn) return;
      switchCalcSubmode(btn.getAttribute("data-calc-mode") || "all");
    });

    document.getElementById("calc-preset-bar").addEventListener("click", function (ev) {
      var btn = ev.target.closest("[data-calc-preset]");
      if (!btn) return;
      local.calcPreset = btn.getAttribute("data-calc-preset") || "lv450_sinnoh";
      var all = document.querySelectorAll("#calc-preset-bar [data-calc-preset]");
      for (var i = 0; i < all.length; i++) {
        all[i].classList.toggle("is-active", all[i].getAttribute("data-calc-preset") === local.calcPreset);
      }
      requestCalcRankings();
    });

    document.getElementById("calc-rank-bonus").addEventListener("change", requestCalcRankings);

    document.getElementById("calc-rank-owned").addEventListener("change", function (ev) {
      var key = ev.target.value;
      if (!key) return;
      var owned = allOwnedPokemon(hub.getState(), "");
      for (var i = 0; i < owned.length; i++) {
        if (owned[i].key === key) {
          local.calcSpecies = owned[i].mon.species || "Tyranitar";
          local.calcMineShiny = Boolean(owned[i].mon.is_shiny);
          renderCalcSpeciesList(hub.getState());
          requestCalcRankings();
          break;
        }
      }
    });

    document.getElementById("calc-rank-search").addEventListener("input", function (ev) {
      local.calcSearch = (ev.target.value || "").trim().toLowerCase();
      renderCalcSpeciesList(hub.getState());
    });

    document.getElementById("calc-rank-type").addEventListener("change", function (ev) {
      local.calcTypeFilter = ev.target.value || "";
      renderCalcSpeciesList(hub.getState());
    });

    document.getElementById("calc-species-list").addEventListener("click", function (ev) {
      var btn = ev.target.closest("[data-calc-species]");
      if (!btn) return;
      local.calcSpecies = btn.getAttribute("data-calc-species") || "Tyranitar";
      local.calcMineShiny = btn.getAttribute("data-calc-shiny") === "1";
      renderCalcSpeciesList(hub.getState());
      requestCalcRankings();
    });

    document.getElementById("calc-rankings-main").addEventListener("click", function (ev) {
      var buildBtn = ev.target.closest("[data-calc-build]");
      if (buildBtn) {
        local.calcBuild = buildBtn.getAttribute("data-calc-build") || "farm";
        renderCalcRankings(local.calcRankings);
        return;
      }
      var lbBtn = ev.target.closest("[data-calc-pick]");
      if (lbBtn) {
        local.calcSpecies = lbBtn.getAttribute("data-calc-pick") || "Tyranitar";
        local.calcMineShiny = false;
        renderCalcSpeciesList(hub.getState());
        requestCalcRankings();
      }
    });

    function bindSidePicker(side) {
      var sel = document.getElementById("calc-" + side + "-owned");
      sel.addEventListener("change", function (ev) {
        var key = ev.target.value;
        if (!key) return;
        var owned = allOwnedPokemon(hub.getState(), "");
        for (var i = 0; i < owned.length; i++) {
          if (owned[i].key === key) {
            var m = owned[i].mon;
            document.getElementById("calc-" + side + "-species").value = m.species || "Blastoise";
            document.getElementById("calc-" + side + "-level").value = String(m.level || 100);
            if (m.iv_pct !== null && m.iv_pct !== undefined) {
              document.getElementById("calc-" + side + "-iv").value = Number(m.iv_pct).toFixed(1);
            }
            if (m.nature) document.getElementById("calc-" + side + "-nature").value = m.nature;
            document.getElementById("calc-" + side + "-vip").checked = Boolean(owned[i].vip_active);
            local.calcOwned[side] = { moves: m.moves || [], is_shiny: Boolean(m.is_shiny) };
            runCalcCompare();
            break;
          }
        }
      });
    }
    ["left", "right"].forEach(function (side) {
      document.getElementById("calc-" + side + "-species").addEventListener("change", function () {
        local.calcOwned[side] = null;
        document.getElementById("calc-" + side + "-owned").value = "";
      });
    });
    bindSidePicker("left");
    bindSidePicker("right");

    document.getElementById("calc-btn-compare").addEventListener("click", runCalcCompare);
    var ids = [
      "calc-left-species", "calc-left-level", "calc-left-iv", "calc-left-nature", "calc-left-vip",
      "calc-right-species", "calc-right-level", "calc-right-iv", "calc-right-nature", "calc-right-vip"
    ];
    for (var i = 0; i < ids.length; i++) {
      document.getElementById(ids[i]).addEventListener("change", runCalcCompare);
    }

    if (state) {
      syncCalcRankingControls(state);
      renderCalcSpeciesList(state);
    }
  }

  function switchCalcSubmode(mode) {
    local.calcSubmode = mode || "all";
    var btns = document.querySelectorAll("#calc-submode-bar [data-calc-mode]");
    for (var i = 0; i < btns.length; i++) {
      btns[i].classList.toggle("is-active", btns[i].getAttribute("data-calc-mode") === local.calcSubmode);
    }
    var rankWrap = document.getElementById("calc-mode-rankings");
    var cmpWrap = document.getElementById("calc-mode-compare");
    var presetBar = document.getElementById("calc-preset-bar");
    var isCmp = local.calcSubmode === "compare";
    if (rankWrap) rankWrap.classList.toggle("is-hidden", isCmp);
    if (cmpWrap) cmpWrap.classList.toggle("is-hidden", !isCmp);
    if (presetBar) presetBar.classList.toggle("is-hidden", isCmp);

    if (isCmp) {
      if (!local.calcAutoCompared) {
        local.calcAutoCompared = true;
        runCalcCompare();
      }
    } else {
      var st = hub.getState();
      if (local.calcSubmode === "mine") {
        var owned = allOwnedPokemon(st, "");
        if (owned.length) {
          local.calcSpecies = owned[0].mon.species || local.calcSpecies;
          local.calcMineShiny = Boolean(owned[0].mon.is_shiny);
        }
      } else {
        local.calcMineShiny = false;
      }
      renderCalcSpeciesList(st);
      requestCalcRankings();
    }
  }

  function syncCalcRankingControls(state) {
    var ownedSel = document.getElementById("calc-rank-owned");
    if (ownedSel) {
      var prev = ownedSel.value;
      ownedSel.innerHTML = ownedPickerOptionsHtml(state, "");
      if (prev) ownedSel.value = prev;
    }
    var typeSel = document.getElementById("calc-rank-type");
    var types = (state && state.catalog_meta && state.catalog_meta.types) || [];
    if (typeSel && typeSel.options.length <= 1 && types.length) {
      typeSel.innerHTML =
        '<option value="">Todos</option>' +
        types
          .map(function (t) {
            return '<option value="' + escapeHtml(t.pt_name) + '">' + escapeHtml(t.pt_name) + "</option>";
          })
          .join("");
    }
  }

  function renderCalcSpeciesList(state) {
    var listEl = document.getElementById("calc-species-list");
    if (!listEl) return;
    if (local.calcSubmode === "mine") {
      var owned = allOwnedPokemon(state, "");
      var filteredOwned = owned.filter(function (item) {
        if (!local.calcSearch) return true;
        return (item.mon.species + " " + item.account_name).toLowerCase().indexOf(local.calcSearch) !== -1;
      });
      if (!filteredOwned.length) {
        listEl.innerHTML = '<div class="empty-state">Nenhum Pokémon lido ainda. Abra o pokeafk.io ou use “Todos os Pokémon”.</div>';
        return;
      }
      listEl.innerHTML = filteredOwned
        .slice(0, 120)
        .map(function (item) {
          var m = item.mon;
          var isSel = m.species.toLowerCase() === String(local.calcSpecies || "").toLowerCase();
          return (
            '<button type="button" class="calc-species-item' +
            (isSel ? " is-selected" : "") +
            '" data-calc-species="' +
            escapeHtml(m.species) +
            '" data-calc-shiny="' +
            (m.is_shiny ? "1" : "0") +
            '">' +
            '<span class="poke-inline-sm">' +
            pokemonSpriteHtml(m.species, { size: 24, isShiny: m.is_shiny }) +
            "<strong>" + escapeHtml(m.species) + (m.is_shiny ? " ★" : "") + "</strong></span>" +
            '<span class="muted-label">Nv.' + m.level + "</span>" +
            "</button>"
          );
        })
        .join("");
      return;
    }

    var species = (state && state.catalog_meta && state.catalog_meta.species) || [];
    var filtered = species.filter(function (sp) {
      if (local.calcTypeFilter) {
        var tq = local.calcTypeFilter.toLowerCase();
        var pMatch = sp.primary && sp.primary.toLowerCase() === tq;
        var sMatch = sp.secondary && sp.secondary.toLowerCase() === tq;
        if (!pMatch && !sMatch) return false;
      }
      if (local.calcSearch) {
        var hay = ("#" + sp.dex_id + " " + sp.name).toLowerCase();
        if (hay.indexOf(local.calcSearch) === -1) return false;
      }
      return true;
    });
    if (!filtered.length) {
      listEl.innerHTML = '<div class="empty-state">Nenhuma espécie encontrada.</div>';
      return;
    }
    listEl.innerHTML = filtered
      .slice(0, 180)
      .map(function (sp) {
        var isSel = sp.name.toLowerCase() === String(local.calcSpecies || "").toLowerCase();
        var pills = renderTypePill(sp.primary, colorForPtType(state, sp.primary));
        if (sp.secondary) pills += " " + renderTypePill(sp.secondary, colorForPtType(state, sp.secondary));
        return (
          '<button type="button" class="calc-species-item' +
          (isSel ? " is-selected" : "") +
          '" data-calc-species="' +
          escapeHtml(sp.name) +
          '">' +
          '<span class="poke-inline-sm"><span class="muted-label">#' + sp.dex_id + "</span>" +
          pokemonSpriteHtml(sp.name, { size: 24, dexId: sp.dex_id }) +
          "<strong>" + escapeHtml(sp.name) + "</strong></span>" +
          '<span class="row-inline-nowrap">' + pills + "</span>" +
          "</button>"
        );
      })
      .join("");
  }

  function requestCalcRankings() {
    var bonusEl = document.getElementById("calc-rank-bonus");
    var bonus = bonusEl ? parseFloat(bonusEl.value) : 1.25;
    if (isNaN(bonus) || bonus <= 0) bonus = 1.0;
    hub.sendAction("calc_pokemon_rankings", {
      species: local.calcSpecies || "Tyranitar",
      preset: local.calcPreset || "lv450_sinnoh",
      xp_bonus_mult: bonus
    });
  }

  function renderCalcRankings(data) {
    var wrap = document.getElementById("calc-rankings-main");
    if (!wrap || !data) return;
    var state = hub.getState();
    var buildMoves =
      local.calcBuild === "coringa"
        ? data.coringa_moves || []
        : local.calcBuild === "pvp"
        ? data.pvp_moves || []
        : data.farm_moves || [];
    var typesHtml = (data.types || [])
      .map(function (t) { return renderTypePill(t, colorForPtType(state, t)); })
      .join(" ");
    var movesHtml = buildMoves
      .slice(0, 4)
      .map(function (mv) {
        var tLabel = ptTypeLabel(state, mv.move_type);
        var tColor = colorForPtType(state, tLabel);
        return (
          '<div class="move-tile">' +
          '  <div class="move-tile-head"><span>' + escapeHtml(mv.name) + "</span></div>" +
          '  <div class="move-tile-meta">' +
          renderTypePill(tLabel, tColor) +
          "<span>Poder " + escapeHtml(mv.power || "—") + (mv.is_aoe ? " · área" : "") + "</span>" +
          "  </div>" +
          "</div>"
        );
      })
      .join("");

    var totalRanked = Math.max(data.total_ranked || 1, 1);
    var farmPct = Math.max(6, Math.round(((totalRanked - (data.farm_rank || totalRanked) + 1) / totalRanked) * 100));
    var coringaPct = Math.max(6, Math.round(((totalRanked - (data.coringa_rank || totalRanked) + 1) / totalRanked) * 100));
    var pvpPct = Math.max(6, Math.min(100, Math.round(data.pvp_win_rate_pct || 50)));

    function renderLeaderboard(title, sub, headCls, rows) {
      return (
        '<div class="calc-lb-card">' +
        '  <div class="calc-lb-head ' + headCls + '"><span>' + escapeHtml(title) + '</span><span class="calc-lb-head-sub">' + escapeHtml(sub) + "</span></div>" +
        (rows || [])
          .map(function (row) {
            var pills = (row.types || [])
              .map(function (t) { return renderTypePill(t, colorForPtType(state, t)); })
              .join(" ");
            return (
              '<button type="button" class="calc-lb-row" data-calc-pick="' + escapeHtml(row.species) + '">' +
              '  <span class="poke-inline-sm">' +
              '    <strong class="calc-lb-rank">' + row.rank + "</strong>" +
              pokemonSpriteHtml(row.species, { size: 28, dexId: row.dex_id }) +
              '    <span><strong class="calc-lb-species">' + escapeHtml(row.species) + '</strong><span class="row-inline-nowrap mt-xs">' + pills + "</span></span>" +
              "  </span>" +
              '  <strong class="calc-lb-val">' + escapeHtml(row.value_label) + "</strong>" +
              "</button>"
            );
          })
          .join("") +
        "</div>"
      );
    }

    var st = data.stats || {};
    wrap.innerHTML =
      '<div class="card">' +
      '  <div class="calc-hero-grid">' +
      '    <div class="mon-portrait-stage mon-portrait-stage-tall' + (local.calcMineShiny ? " is-shiny" : "") + '">' +
      pokemonSpriteHtml(data.species, { size: 88, dexId: data.dex_id, isShiny: local.calcMineShiny }) +
      "    </div>" +
      '    <div>' +
      '      <div class="row-between">' +
      '        <div class="row-inline"><h2 class="calc-hero-title">' + escapeHtml(data.species) + "</h2>" + typesHtml + "</div>" +
      '        <span class="badge badge-accent">Nv. ' + data.level + "</span>" +
      "      </div>" +
      '      <div class="calc-build-pills">' +
      '        <button type="button" class="calc-build-pill' + (local.calcBuild === "coringa" ? " is-active" : "") + '" data-calc-build="coringa">Coringa</button>' +
      '        <button type="button" class="calc-build-pill' + (local.calcBuild === "farm" ? " is-active" : "") + '" data-calc-build="farm">Farm</button>' +
      '        <button type="button" class="calc-build-pill' + (local.calcBuild === "pvp" ? " is-active" : "") + '" data-calc-build="pvp">PvP</button>' +
      "      </div>" +
      '      <div class="moves-grid-2x2">' + movesHtml + "</div>" +
      '      <div class="item-meta mt-sm">Natureza recomendada: <strong>' + escapeHtml(data.recommended_nature) + "</strong> · Total " + formatNumber(st.total || 0) + " · HP " + formatNumber(st.hp || 0) + " · Atk " + formatNumber(st.atk || 0) + " · SpA " + formatNumber(st.spa || 0) + " · Spe " + formatNumber(st.spe || 0) + "</div>" +
      "    </div>" +
      '    <div class="stack-list">' +
      '      <div class="calc-rank-block">' +
      '        <div><div class="calc-rank-row-head"><strong>Farm</strong><span>' + data.farm_rank + "º de " + totalRanked + '</span></div><div class="calc-rank-track"><div class="calc-rank-fill is-farm" style="width:' + farmPct + '%;"></div></div></div>' +
      '        <div><div class="calc-rank-row-head"><strong>Coringa</strong><span>' + data.coringa_rank + "º de " + totalRanked + '</span></div><div class="calc-rank-track"><div class="calc-rank-fill" style="width:' + coringaPct + '%;"></div></div></div>' +
      '        <div><div class="calc-rank-row-head"><strong>PvP</strong><span>ganha ' + pvpPct + '% dos duelos</span></div><div class="calc-rank-track"><div class="calc-rank-fill is-pvp" style="width:' + pvpPct + '%;"></div></div></div>' +
      "      </div>" +
      '      <div class="calc-xp-callout">' +
      '        <span class="item-meta">XP/h com bônus (×' + Number(data.xp_bonus_mult || 1).toFixed(2).replace(".", ",") + ")</span>" +
      "        <strong>≈ " + escapeHtml(formatXpHour(data.bonus_xp_per_hour)) + "</strong>" +
      '        <span class="item-meta">' + escapeHtml(data.best_hunt_name) + " · sem bônus: " + escapeHtml(formatCompactPt(data.base_xp_per_hour)) + "</span>" +
      "      </div>" +
      "    </div>" +
      "  </div>" +
      "</div>" +
      '<div class="calc-3col-leaderboards">' +
      renderLeaderboard("Melhores no PvP", "duelos ganhos · nível 100", "is-pvp", data.top_pvp) +
      renderLeaderboard("Melhores no Farm", "nota de XP/h · " + (data.preset_label || ""), "is-farm", data.top_farm) +
      renderLeaderboard("Melhores Coringas", "força geral · nível " + data.level, "is-coringa", data.top_coringa) +
      "</div>";
  }

  function readCalcSide(side) {
    var iv = parseFloat(document.getElementById("calc-" + side + "-iv").value);
    // Golpes e shiny vêm do Pokémon escolhido na conta; digitado à mão, vale o padrão da espécie.
    var owned = local.calcOwned[side] || { moves: [], is_shiny: false };
    return {
      moves: owned.moves,
      is_shiny: owned.is_shiny,
      species: document.getElementById("calc-" + side + "-species").value.trim() || "Blastoise",
      level: parseInt(document.getElementById("calc-" + side + "-level").value, 10) || 100,
      iv_pct: isNaN(iv) ? 50 : iv,
      nature: document.getElementById("calc-" + side + "-nature").value || "Hardy",
      vip_active: Boolean(document.getElementById("calc-" + side + "-vip").checked)
    };
  }

  function runCalcCompare() {
    if (!document.getElementById("calc-left-species")) return;
    hub.sendAction("calc_compare", {
      left: readCalcSide("left"),
      right: readCalcSide("right"),
      filters: { include_locked_passes: true }
    });
  }

  function formatDelta(n, suffix) {
    var s = suffix || "";
    if (n > 0) return '<span class="delta-pos">+' + formatNumber(n) + s + "</span>";
    if (n < 0) return '<span class="delta-neg">' + formatNumber(n) + s + "</span>";
    return '<span class="delta-zero">0' + s + "</span>";
  }

  function renderCalcComparison(res) {
    var out = document.getElementById("calc-comparison-output");
    if (!out || !res || !res.left || !res.right) return;
    var L = res.left;
    var R = res.right;
    var D = res.deltas;

    var statDefs = [
      { key: "hp", label: "HP" },
      { key: "atk", label: "Ataque" },
      { key: "def", label: "Defesa" },
      { key: "spa", label: "Atq. Esp." },
      { key: "spd", label: "Def. Esp." },
      { key: "spe", label: "Veloc." }
    ];

    var barsHtml = statDefs
      .map(function (st) {
        var lv = L.stats[st.key] || 0;
        var rv = R.stats[st.key] || 0;
        var maxV = Math.max(lv, rv, 1);
        var lp = Math.round((lv / maxV) * 100);
        var rp = Math.round((rv / maxV) * 100);
        return (
          '<div class="stat-bar-row">' +
          '<span class="muted-label">' + st.label + "</span>" +
          '<strong class="stat-val-left">' + lv + "</strong>" +
          '<div class="stat-bar-track is-rtl"><div class="stat-bar-fill" style="width:' + lp + '%;"></div></div>' +
          formatDelta(D[st.key] || 0) +
          '<div class="stat-bar-track"><div class="stat-bar-fill is-right" style="width:' + rp + '%;"></div></div>' +
          "<strong>" + rv + "</strong>" +
          "</div>"
        );
      })
      .join("");

    function topHuntsTable(side) {
      if (!side.top_hunts || !side.top_hunts.length) {
        return '<div class="empty-state">Sem hunts disponíveis.</div>';
      }
      return (
        '<table class="data-table"><thead><tr><th>Hunt</th><th class="num">XP/h</th><th class="num">Abates/h</th><th class="num">Risco</th></tr></thead><tbody>' +
        side.top_hunts
          .slice(0, 6)
          .map(function (h) {
            return (
              "<tr>" +
              '<td><span class="poke-inline-sm">' + pokemonSpriteHtml(h.hunt_name, { size: 24 }) + "<strong>" + escapeHtml(h.hunt_name) + "</strong></span></td>" +
              '<td class="num">' + escapeHtml(formatXpHour(h.effective_xp_per_hour)) + "</td>" +
              '<td class="num">' + formatNumber(Math.round(h.kills_per_hour)) + "</td>" +
              '<td class="num">' + riskBadgeHtml(h.risk_level, h.risk_label, h.risk_pct) + "</td>" +
              "</tr>"
            );
          })
          .join("") +
        "</tbody></table>"
      );
    }

    out.innerHTML =
      '<div class="kpi-grid">' +
      '  <div class="kpi-card"><span class="kpi-label">Total de Atributos (A vs B)</span><strong class="kpi-value" style="font-size:16px;">' + formatNumber(L.stats.total) + " vs " + formatNumber(R.stats.total) + '</strong><span class="item-meta">Delta A−B: ' + formatDelta(D.total) + "</span></div>" +
      '  <div class="kpi-card"><span class="kpi-label">Resistência / Bulk (A vs B)</span><strong class="kpi-value" style="font-size:16px;">' + Number(L.stats.bulk_index).toFixed(1) + " vs " + Number(R.stats.bulk_index).toFixed(1) + '</strong><span class="item-meta">Delta A−B: ' + formatDelta(Number(D.bulk_index).toFixed(1)) + "</span></div>" +
      '  <div class="kpi-card"><span class="kpi-label">Melhor XP/h (A vs B)</span><strong class="kpi-value" style="font-size:16px;">' + escapeHtml(formatXpHour(L.best_xp_per_hour)) + " vs " + escapeHtml(formatXpHour(R.best_xp_per_hour)) + '</strong><span class="item-meta">Delta A−B: ' + formatDelta(Math.round(D.best_xp_per_hour)) + "</span></div>" +
      "</div>" +
      '<div class="card">' +
      '  <div class="card-header"><h2 class="poke-inline">' + pokemonSpriteHtml(L.label, { size: 32 }) + "<span>" + escapeHtml(L.label) + " × " + escapeHtml(R.label) + "</span>" + pokemonSpriteHtml(R.label, { size: 32 }) + '</h2><span class="muted-label">' + escapeHtml(L.types.join("/") + " · " + L.nature + "  vs  " + R.types.join("/") + " · " + R.nature) + "</span></div>" +
      '  <div class="stat-bars">' + barsHtml + "</div>" +
      "</div>" +
      '<div class="split-grid">' +
      '  <div class="card"><div class="card-header"><h2>Melhores Hunts · ' + escapeHtml(L.label) + '</h2></div><div class="table-wrap">' + topHuntsTable(L) + "</div></div>" +
      '  <div class="card"><div class="card-header"><h2>Melhores Hunts · ' + escapeHtml(R.label) + '</h2></div><div class="table-wrap">' + topHuntsTable(R) + "</div></div>" +
      "</div>";
  }

  hub.registerTab("calculator", function (container, state) {
    ensureSharedDatalist(state);
    if (container.dataset.initialized !== "1") {
      initCalculatorTab(container, state);
    }
    syncCalcRankingControls(state);
    renderCalcSpeciesList(state);
    var sides = ["left", "right"];
    for (var i = 0; i < sides.length; i++) {
      var s = sides[i];
      var picker = document.getElementById("calc-" + s + "-owned");
      if (picker) {
        var prev = picker.value;
        picker.innerHTML = ownedPickerOptionsHtml(state, "");
        if (prev) picker.value = prev;
      }
      var natSel = document.getElementById("calc-" + s + "-nature");
      if (natSel && natSel.options.length <= 1 && state && state.catalog_meta) {
        natSel.innerHTML = natureOptionsHtml(state, s === "left" ? "Modest" : "Adamant");
      }
    }
    if (!local.calcRankingsRequested && state && state.catalog_meta) {
      local.calcRankingsRequested = true;
      requestCalcRankings();
    }
  });

  hub.onActionResult("calc_pokemon_rankings", function (data) {
    local.calcRankings = data;
    renderCalcRankings(data);
  });

  hub.onActionResult("calc_compare", function (data) {
    local.calcLastResult = data;
    renderCalcComparison(data);
  });

  // =========================================================================
  // 3. ABA FARM XP (2.5.5 — Layout 2 Colunas, Ranking Real + Real × Modelo)
  // =========================================================================

  function initFarmXpTab(container) {
    container.innerHTML =
      '<div id="farm-account-pills" class="account-pills"></div>' +
      '<div class="farm-2col">' +
      '  <div class="farm-left-col">' +
      '    <div class="card">' +
      '      <div class="card-header"><h2>Registrar Sessão de Farm XP</h2></div>' +
      '      <details class="farm-details-box">' +
      '        <summary>Importar do Analisador (H → COPIAR)</summary>' +
      '        <div class="mt-sm">' +
      '          <textarea id="farm-analyzer-text" class="json-textarea" rows="5" placeholder="No jogo pressione H → COPIAR e cole aqui…&#10;Hunt: Magcargo&#10;Tempo ativo: 45m&#10;Tempo parado: 5m&#10;Abates: 980&#10;XP ganho: 2.850.000"></textarea>' +
      '          <div class="form-actions mt-sm"><button id="farm-btn-parse" class="btn btn-secondary btn-sm" type="button">Preencher do Analisador</button></div>' +
      "        </div>" +
      "      </details>" +
      '      <form id="farm-session-form" class="form-grid">' +
      '        <label class="field field-full"><span>Caçada</span><input id="farm-hunt-name" type="text" placeholder="Ex.: Magcargo · Burned Tower" required /></label>' +
      '        <label class="field"><span>Minutos caçando</span><input id="farm-active-mins" type="number" min="0" step="0.1" placeholder="Ex.: 45" required /></label>' +
      '        <label class="field"><span>Minutos parado</span><input id="farm-idle-mins" type="number" min="0" step="0.1" value="0" /></label>' +
      '        <label class="field field-full"><span>XP do treinador</span><input id="farm-total-xp" type="number" min="0" step="1" placeholder="Ex.: 2850000" required /></label>' +
      '        <details class="collapse-box field-full">' +
      '          <summary><span>Detalhes opcionais</span><span class="collapse-summary-meta">Build · Abates · Desmaios · Modelo</span></summary>' +
      '          <div class="form-grid collapse-body">' +
      '            <label class="field field-full"><span>Pokémon / build</span><input id="farm-pokemon-build" type="text" placeholder="Ex.: Blastoise Nv. 133 · Modest" /></label>' +
      '            <label class="field"><span>XP do Pokémon</span><input id="farm-pokemon-xp" type="number" min="0" step="1" placeholder="Opcional" /></label>' +
      '            <label class="field"><span>Abates</span><input id="farm-kills" type="number" min="0" step="1" value="0" /></label>' +
      '            <label class="field"><span>Desmaios</span><input id="farm-faints" type="number" min="0" step="1" value="0" /></label>' +
      '            <label class="field"><span>Conta</span><select id="farm-account-id"><option value="">Geral / Sem conta</option></select></label>' +
      '            <label class="field"><span>XP/h Modelo</span><input id="farm-model-xp" type="number" min="0" step="1" placeholder="Auto" /></label>' +
      '            <label class="field field-full"><span>Observações</span><input id="farm-notes" type="text" placeholder="Ex.: VIP + Boost 2×" /></label>' +
      "          </div>" +
      "        </details>" +
      '        <div class="form-actions field-full"><button class="btn btn-primary" type="submit">+ Salvar sessão</button></div>' +
      "      </form>" +
      "    </div>" +
      '    <div id="farm-kpis-wrap" class="stack-list is-hidden"></div>' +
      "  </div>" +
      '  <div class="farm-right-col">' +
      '    <div class="card">' +
      '      <div class="card-header"><h2>Ranking Real por Caçada e Build</h2><span id="farm-ranking-count" class="muted-label">0 grupos</span></div>' +
      '      <div id="farm-ranking-list" class="farm-ranking-list"></div>' +
      "    </div>" +
      '    <div class="card">' +
      '      <div class="card-header"><h2>Real × Modelo (Eficiência)</h2><span id="farm-measured-count" class="muted-label">0 hunts</span></div>' +
      '      <div id="farm-real-vs-model-table" class="table-wrap"></div>' +
      '      <details class="farm-details-box mt-md mb-0">' +
      '        <summary id="farm-sessions-summary">Sessões salvas (0)</summary>' +
      '        <div id="farm-sessions-table" class="table-wrap mt-sm"></div>' +
      "      </details>" +
      "    </div>" +
      "  </div>" +
      "</div>";

    container.dataset.initialized = "1";

    document.getElementById("farm-account-pills").addEventListener("click", function (ev) {
      var pill = ev.target.closest("[data-farm-acc]");
      if (!pill) return;
      local.farmAccountId = pill.getAttribute("data-farm-acc") || "";
      var accSel = document.getElementById("farm-account-id");
      if (accSel) accSel.value = local.farmAccountId;
      renderFarmViews(hub.getState());
    });

    document.getElementById("farm-btn-parse").addEventListener("click", function () {
      var text = document.getElementById("farm-analyzer-text").value || "";
      var modelRaw = (document.getElementById("farm-model-xp").value || "").trim();
      hub.sendAction("farm_xp_parse_analyzer", {
        text: text,
        model_xp_per_hour: modelRaw ? parseFloat(modelRaw) : null
      });
    });

    document.getElementById("farm-session-form").addEventListener("submit", function (ev) {
      ev.preventDefault();
      var modelRaw = (document.getElementById("farm-model-xp").value || "").trim();
      var pokeXpRaw = (document.getElementById("farm-pokemon-xp").value || "").trim();
      var selectedAcc = document.getElementById("farm-account-id").value || local.farmAccountId || null;
      hub.sendAction("farm_xp_save_session", {
        hunt_name: document.getElementById("farm-hunt-name").value.trim(),
        pokemon_build: document.getElementById("farm-pokemon-build").value.trim() || null,
        pokemon_xp: pokeXpRaw !== "" ? parseFloat(pokeXpRaw) : null,
        account_id: selectedAcc,
        source: local.farmLastSource || "manual",
        active_minutes: parseFloat(document.getElementById("farm-active-mins").value) || 0,
        idle_minutes: parseFloat(document.getElementById("farm-idle-mins").value) || 0,
        kills: parseInt(document.getElementById("farm-kills").value, 10) || 0,
        faints: parseInt(document.getElementById("farm-faints").value, 10) || 0,
        total_xp: parseFloat(document.getElementById("farm-total-xp").value) || 0,
        model_xp_per_hour: modelRaw ? parseFloat(modelRaw) : null,
        notes: document.getElementById("farm-notes").value.trim() || null
      });
      local.farmLastSource = "manual";
    });

    container.addEventListener("click", function (ev) {
      var delBtn = ev.target.closest("[data-farm-delete]");
      if (delBtn) {
        var doDel = function () {
          hub.sendAction("farm_xp_delete_session", { id: delBtn.getAttribute("data-farm-delete") });
        };
        if (typeof hub.armConfirmClick === "function") {
          hub.armConfirmClick(delBtn, doDel);
        } else {
          doDel();
        }
      }
    });
  }

  function renderFarmMetricsCard(metrics) {
    var wrap = document.getElementById("farm-kpis-wrap");
    if (!wrap || !metrics) return;
    wrap.classList.remove("is-hidden");
    var boxTone =
      metrics.primary_loss_source === "eficiente"
        ? "is-good"
        : metrics.primary_loss_source === "desmaios"
        ? "is-bad"
        : "is-warn";
    wrap.innerHTML =
      '<div class="kpi-grid-3">' +
      '  <div class="kpi-card"><span class="kpi-label">XP/h Real</span><strong class="kpi-value kpi-value-md kpi-success">' + escapeHtml(formatXpHour(metrics.xp_per_hour_real)) + "</strong></div>" +
      '  <div class="kpi-card"><span class="kpi-label">XP/h Ativo</span><strong class="kpi-value kpi-value-md kpi-accent">' + escapeHtml(formatXpHour(metrics.xp_per_hour_active)) + "</strong></div>" +
      '  <div class="kpi-card"><span class="kpi-label">Tempo Parado</span><strong class="kpi-value kpi-value-md kpi-warning">' + Number(metrics.idle_loss_pct).toFixed(1) + "%</strong></div>" +
      "</div>" +
      '<div class="diagnosis-box ' + boxTone + '"><strong>Leitura:</strong> ' + escapeHtml(metrics.diagnosis) + "</div>";
  }

  function renderFarmViews(state) {
    var pillsWrap = document.getElementById("farm-account-pills");
    if (pillsWrap) {
      pillsWrap.innerHTML = renderAccountPillsHtml(
        (state && state.accounts) || [],
        local.farmAccountId,
        "data-farm-acc"
      );
    }

    var accSel = document.getElementById("farm-account-id");
    if (accSel) {
      var prev = accSel.value || local.farmAccountId;
      var opts = '<option value="">Geral / Sem conta</option>';
      var accs = (state && state.accounts) || [];
      for (var i = 0; i < accs.length; i++) {
        opts += '<option value="' + escapeHtml(accs[i].id) + '">' + escapeHtml(accs[i].account_name) + "</option>";
      }
      accSel.innerHTML = opts;
      if (prev) accSel.value = prev;
    }

    var allSessions = (state && state.farm_sessions) || [];
    var sessions = allSessions.filter(function (s) {
      return !local.farmAccountId || s.account_id === local.farmAccountId;
    });

    // 1. RANKING REAL agrupado por (hunt_name, pokemon_build)
    var groupsMap = {};
    for (var j = 0; j < sessions.length; j++) {
      var s = sessions[j];
      var build = (s.pokemon_build || "").trim();
      var gKey = (s.hunt_name || "").toLowerCase() + "||" + build.toLowerCase();
      if (!groupsMap[gKey]) {
        groupsMap[gKey] = {
          hunt_name: s.hunt_name,
          pokemon_build: build,
          count: 0,
          activeMins: 0,
          idleMins: 0,
          kills: 0,
          faints: 0,
          totalXp: 0,
          minRate: Infinity,
          maxRate: 0
        };
      }
      var g = groupsMap[gKey];
      g.count += 1;
      g.activeMins += Number(s.active_minutes || 0);
      g.idleMins += Number(s.idle_minutes || 0);
      g.kills += Number(s.kills || 0);
      g.faints += Number(s.faints || 0);
      g.totalXp += Number(s.total_xp || 0);
      var rate = Number(s.xp_per_hour_real || 0);
      if (rate < g.minRate) g.minRate = rate;
      if (rate > g.maxRate) g.maxRate = rate;
    }

    var rankedGroups = Object.keys(groupsMap)
      .map(function (k) {
        var g = groupsMap[k];
        var totalMins = Math.max(g.activeMins + g.idleMins, 0.01);
        g.avgXpReal = g.totalXp > 0 ? g.totalXp / (totalMins / 60) : g.maxRate;
        g.activePct = (g.activeMins / totalMins) * 100;
        g.faintsPerH = g.faints / (totalMins / 60);
        g.killsPerH = g.kills / (totalMins / 60);
        if (!isFinite(g.minRate)) g.minRate = g.avgXpReal;
        return g;
      })
      .sort(function (a, b) { return b.avgXpReal - a.avgXpReal; });

    var rCount = document.getElementById("farm-ranking-count");
    if (rCount) rCount.textContent = rankedGroups.length + (rankedGroups.length === 1 ? " grupo" : " grupos");
    var rList = document.getElementById("farm-ranking-list");
    if (rList) {
      if (!rankedGroups.length) {
        rList.innerHTML =
          '<div class="empty-state">Nenhuma sessão registrada ainda. Importe do Analisador (H → COPIAR) ou salve manualmente à esquerda.</div>';
      } else {
        var topRate = Math.max(rankedGroups[0].avgXpReal, 1);
        rList.innerHTML = rankedGroups
          .map(function (g, idx) {
            var barPct = Math.max(4, Math.min(100, Math.round((g.avgXpReal / topRate) * 100)));
            var rangeTxt =
              g.count > 1
                ? "faixa " + formatCompactPt(g.minRate) + "–" + formatCompactPt(g.maxRate)
                : "sessão única";
            var metaLine =
              g.count +
              (g.count === 1 ? " sessão" : " sessões") +
              " · " +
              Math.round(g.activeMins + g.idleMins) +
              " min · " +
              rangeTxt +
              " · tempo ativo " +
              Math.round(g.activePct) +
              "% · " +
              g.faintsPerH.toFixed(1) +
              " desmaios/h · " +
              formatNumber(Math.round(g.killsPerH)) +
              " abates/h";
            return (
              '<div class="farm-ranking-item">' +
              '  <div class="farm-ranking-head">' +
              '    <div class="poke-inline-sm">' + pokemonSpriteHtml(g.hunt_name, { size: 28 }) + "<strong>#" + (idx + 1) + " " + escapeHtml(g.hunt_name) + "</strong>" +
              (g.pokemon_build ? ' <span class="badge badge-accent">' + escapeHtml(g.pokemon_build) + "</span>" : "") +
              "    </div>" +
              '    <span class="farm-ranking-xp">' + escapeHtml(formatXpHour(g.avgXpReal)) + "</span>" +
              "  </div>" +
              '  <div class="farm-ranking-bar-track"><div class="farm-ranking-bar-fill" style="width:' + barPct + '%;"></div></div>' +
              '  <div class="item-meta">' + escapeHtml(metaLine) + "</div>" +
              "</div>"
            );
          })
          .join("");
      }
    }

    // 2. REAL × MODELO agrupado por caçada
    var byHunt = {};
    for (var m = 0; m < sessions.length; m++) {
      var sm = sessions[m];
      var hKey = (sm.hunt_name || "").trim().toLowerCase();
      if (!byHunt[hKey]) {
        byHunt[hKey] = {
          hunt_name: sm.hunt_name,
          activeMins: 0,
          idleMins: 0,
          totalXp: 0,
          faints: 0,
          modelSum: 0,
          modelCount: 0
        };
      }
      var bh = byHunt[hKey];
      bh.activeMins += Number(sm.active_minutes || 0);
      bh.idleMins += Number(sm.idle_minutes || 0);
      bh.totalXp += Number(sm.total_xp || 0);
      bh.faints += Number(sm.faints || 0);
      if (sm.model_xp_per_hour && sm.model_xp_per_hour > 0) {
        bh.modelSum += Number(sm.model_xp_per_hour);
        bh.modelCount += 1;
      }
    }
    var cmpRows = Object.keys(byHunt)
      .map(function (k) {
        var b = byHunt[k];
        var totM = Math.max(b.activeMins + b.idleMins, 0.01);
        b.realXpH = b.totalXp / (totM / 60);
        b.modelXpH = b.modelCount > 0 ? b.modelSum / b.modelCount : null;
        b.idlePct = (b.idleMins / totM) * 100;
        b.faintsH = b.faints / (totM / 60);
        b.effPct = b.modelXpH && b.modelXpH > 0 ? (b.realXpH / b.modelXpH) * 100 : null;
        return b;
      })
      .sort(function (a, b) { return b.realXpH - a.realXpH; });

    var mCount = document.getElementById("farm-measured-count");
    if (mCount) mCount.textContent = cmpRows.length + (cmpRows.length === 1 ? " caçada" : " caçadas");
    var rvmWrap = document.getElementById("farm-real-vs-model-table");
    if (rvmWrap) {
      if (!cmpRows.length) {
        rvmWrap.innerHTML =
          '<div class="empty-state">Salve sessões de Farm XP para comparar o rendimento real contra o modelo do motor.</div>';
      } else {
        rvmWrap.innerHTML =
          '<table class="data-table"><thead><tr><th>Caçada</th><th class="num">Modelo XP/h</th><th class="num">Real XP/h</th><th class="num">Eficiência</th><th>Leitura</th></tr></thead><tbody>' +
          cmpRows
            .map(function (r) {
              var effHtml = '<span class="muted-label">—</span>';
              var reading = "sem modelo de referência";
              if (r.effPct !== null) {
                var cls = r.effPct > 115 ? "eff-pill-high" : r.effPct >= 85 ? "eff-pill-good" : "eff-pill-low";
                effHtml = '<span class="badge ' + cls + '">' + r.effPct.toFixed(0) + "%</span>";
                if (r.effPct > 115) {
                  reading = "rende acima do modelo: bônus não informados";
                } else if (r.effPct >= 85) {
                  reading = "dentro do esperado";
                } else if (r.idlePct >= 10 || r.faintsH >= 1) {
                  reading = "abaixo do modelo: perda por tempo parado/desmaios";
                } else {
                  reading = "abaixo do modelo: ritmo de abate ou recarga";
                }
              }
              return (
                "<tr>" +
                '<td><span class="poke-inline-sm">' + pokemonSpriteHtml(r.hunt_name, { size: 24 }) + "<strong>" + escapeHtml(r.hunt_name) + "</strong></span></td>" +
                '<td class="num">' + (r.modelXpH ? escapeHtml(formatXpHour(r.modelXpH)) : "—") + "</td>" +
                '<td class="num measured-cell">' + escapeHtml(formatXpHour(r.realXpH)) + "</td>" +
                '<td class="num">' + effHtml + "</td>" +
                '<td style="white-space:normal;">' + escapeHtml(reading) + "</td>" +
                "</tr>"
              );
            })
            .join("") +
          "</tbody></table>";
      }
    }

    // 3. Sessões salvas (expansível)
    var sumTitle = document.getElementById("farm-sessions-summary");
    if (sumTitle) sumTitle.textContent = "Sessões salvas (" + sessions.length + ")";
    var sWrap = document.getElementById("farm-sessions-table");
    if (sWrap) {
      if (!sessions.length) {
        sWrap.innerHTML = '<div class="empty-state">Nenhuma sessão salva para este filtro.</div>';
      } else {
        sWrap.innerHTML =
          '<table class="data-table"><thead><tr><th>Data</th><th>Caçada / Build</th><th>Origem</th><th class="num">Ativo / Parado</th><th class="num">XP/h Real</th><th></th></tr></thead><tbody>' +
          sessions
            .slice(0, 150)
            .map(function (s) {
              var srcBadge =
                s.source === "auto"
                  ? '<span class="badge badge-capture">Auto</span>'
                  : s.source === "analyzer"
                  ? '<span class="badge badge-accent">Analisador</span>'
                  : '<span class="badge badge-neutral">Manual</span>';
              return (
                "<tr>" +
                "<td>" + escapeHtml(formatDateTime(s.ended_at)) + "</td>" +
                '<td><div class="poke-inline-sm">' + pokemonSpriteHtml(s.hunt_name, { size: 24 }) + "<div><strong>" + escapeHtml(s.hunt_name) + "</strong>" +
                (s.pokemon_build ? '<div class="item-meta">' + escapeHtml(s.pokemon_build) + "</div>" : "") + "</div></div></td>" +
                "<td>" + srcBadge + "</td>" +
                '<td class="num">' + Number(s.active_minutes).toFixed(1) + "m / " + Number(s.idle_minutes).toFixed(1) + "m</td>" +
                '<td class="num"><strong>' + escapeHtml(formatXpHour(s.xp_per_hour_real)) + "</strong></td>" +
                '<td><button class="btn btn-danger-ghost btn-sm" type="button" data-farm-delete="' + escapeHtml(s.id) + '">Excluir</button></td>' +
                "</tr>"
              );
            })
            .join("") +
          "</tbody></table>";
      }
    }
  }

  hub.registerTab("farm_xp", function (container, state) {
    if (container.dataset.initialized !== "1") {
      initFarmXpTab(container);
    }
    renderFarmViews(state);
  });

  hub.onActionResult("farm_xp_parse_analyzer", function (data) {
    if (!data || !data.ok) {
      if (typeof hub.showToast === "function") {
        hub.showToast("Não foi possível ler o texto do Analisador. Use H → COPIAR no jogo e cole novamente.", "error");
      }
      return;
    }
    var r = data.report;
    local.farmLastSource = "analyzer";
    local.farmLastMetrics = data.metrics;
    document.getElementById("farm-hunt-name").value = r.hunt_name || "";
    document.getElementById("farm-active-mins").value = String(r.active_minutes || 0);
    document.getElementById("farm-idle-mins").value = String(r.idle_minutes || 0);
    document.getElementById("farm-kills").value = String(r.kills || 0);
    document.getElementById("farm-faints").value = String(r.faints || 0);
    document.getElementById("farm-total-xp").value = String(Math.round(r.total_xp || 0));
    if (r.pokemon_build) {
      document.getElementById("farm-pokemon-build").value = r.pokemon_build;
    }
    if (r.pokemon_xp !== null && r.pokemon_xp !== undefined) {
      document.getElementById("farm-pokemon-xp").value = String(Math.round(r.pokemon_xp));
    }
    if (r.notes_summary) {
      document.getElementById("farm-notes").value = r.notes_summary;
    }
    if (data.metrics && data.metrics.model_xp_per_hour) {
      document.getElementById("farm-model-xp").value = String(Math.round(data.metrics.model_xp_per_hour));
    }
    var optDetails = document.querySelector("#farm-session-form details.collapse-box");
    if (optDetails) optDetails.open = true;
    renderFarmMetricsCard(data.metrics);
  });

  hub.onActionResult("farm_xp_save_session", function (data) {
    if (data && data.metrics) {
      local.farmLastMetrics = data.metrics;
      renderFarmMetricsCard(data.metrics);
    }
  });

  // =========================================================================
  // 4. NOVA ABA BOLSA ("Bolsa das contas")
  // =========================================================================

  var BALL_FILTERS = [
    { id: "all", label: "Todas" },
    { id: "poke-ball", label: "Poké Ball", match: ["poke-ball", "pokeball", "poké ball", "poke ball"] },
    { id: "great-ball", label: "Great Ball", match: ["great-ball", "greatball", "great ball"] },
    { id: "super-ball", label: "Super Ball", match: ["super-ball", "superball", "super ball"] },
    { id: "ultra-ball", label: "Ultra Ball", match: ["ultra-ball", "ultraball", "ultra ball"] },
    { id: "afk-ball", label: "AFK Ball", match: ["afk-ball", "afkball", "afk ball"] }
  ];

  var DEFAULT_BALL_ROWS = [
    { item_id: "poke-ball", name: "Poké Ball" },
    { item_id: "great-ball", name: "Great Ball" },
    { item_id: "super-ball", name: "Super Ball" },
    { item_id: "ultra-ball", name: "Ultra Ball" },
    { item_id: "afk-ball", name: "AFK Ball" }
  ];

  var DEFAULT_HEAL_ROWS = [
    { item_id: "potion", name: "Poção" },
    { item_id: "super-potion", name: "Super Poção" },
    { item_id: "hyper-potion", name: "Hiper Poção" },
    { item_id: "revive", name: "Reviver" }
  ];

  function matchesBallFilter(item, filterId) {
    if (filterId === "all") return true;
    var fDef = null;
    for (var i = 0; i < BALL_FILTERS.length; i++) {
      if (BALL_FILTERS[i].id === filterId) { fDef = BALL_FILTERS[i]; break; }
    }
    if (!fDef || !fDef.match) return true;
    var text = ((item.item_id || "") + " " + (item.name || "")).toLowerCase();
    for (var j = 0; j < fDef.match.length; j++) {
      if (text.indexOf(fDef.match[j]) !== -1) return true;
    }
    return false;
  }

  function isReviveItem(item) {
    var t = ((item.item_id || "") + " " + (item.name || "")).toLowerCase();
    return t.indexOf("revive") !== -1 || t.indexOf("reviver") !== -1;
  }

  function isPotionItem(item) {
    var t = ((item.item_id || "") + " " + (item.name || "")).toLowerCase();
    return !isReviveItem(item) && (item.category === "healing" || t.indexOf("potion") !== -1 || t.indexOf("poç") !== -1 || t.indexOf("pocao") !== -1);
  }

  function initBagTab(container) {
    container.innerHTML =
      '<div class="card">' +
      '  <div class="card-header">' +
      '    <div><h2>Bolsa das contas</h2><p class="card-subtitle">O que cada conta tem, sem precisar abrir uma por uma. Moedas são lidas automaticamente do HUD; abra a Bolsa no jogo para sincronizar Pokébolas, curas e itens.</p></div>' +
      '    <div class="toolbar-group">' +
      '      <label class="checkbox-field"><input id="bag-show-all" type="checkbox" /><span>Mostrar todos os itens</span></label>' +
      '      <button id="bag-refresh-btn" class="btn btn-secondary btn-sm" type="button">Atualizar leitura</button>' +
      "    </div>" +
      "  </div>" +
      '  <div id="bag-ball-pills" class="account-pills"></div>' +
      "</div>" +
      '<div id="bag-account-cards" class="bag-cards-grid"></div>' +
      '<div class="card">' +
      '  <div class="card-header"><div><h2>Comparativo Consolidado das Contas</h2><p class="card-subtitle">Células em vermelho destacam estoque zerado (0).</p></div><span id="bag-table-meta" class="muted-label">0 contas</span></div>' +
      '  <div id="bag-table-wrap" class="table-wrap"></div>' +
      "</div>";

    container.dataset.initialized = "1";

    document.getElementById("bag-show-all").addEventListener("change", function (ev) {
      local.bagShowAll = Boolean(ev.target.checked);
      renderBagTab(hub.getState());
    });
    document.getElementById("bag-refresh-btn").addEventListener("click", function () {
      hub.sendAction("inspect_now");
    });
    document.getElementById("bag-ball-pills").addEventListener("click", function (ev) {
      var pill = ev.target.closest("[data-bag-ball]");
      if (!pill) return;
      local.bagBallFilter = pill.getAttribute("data-bag-ball") || "all";
      renderBagTab(hub.getState());
    });
    container.addEventListener("click", function (ev) {
      var focusBtn = ev.target.closest("[data-focus-account]");
      if (focusBtn) {
        hub.sendAction("focus_account", { account_id: focusBtn.getAttribute("data-focus-account") });
      }
    });
  }

  function renderBagTab(state) {
    var pillsWrap = document.getElementById("bag-ball-pills");
    if (pillsWrap) {
      pillsWrap.innerHTML = BALL_FILTERS.map(function (b) {
        var isAct = local.bagBallFilter === b.id;
        return (
          '<button type="button" class="account-pill' +
          (isAct ? " is-active" : "") +
          '" aria-pressed="' + (isAct ? "true" : "false") + '" data-bag-ball="' + escapeHtml(b.id) + '">' + escapeHtml(b.label) + "</button>"
        );
      }).join("");
    }
    var showAllCb = document.getElementById("bag-show-all");
    if (showAllCb) showAllCb.checked = local.bagShowAll;

    var accounts = (state && state.accounts) || [];
    var bagStates = (state && state.bag_states) || [];
    var bagByAcc = {};
    for (var i = 0; i < bagStates.length; i++) {
      bagByAcc[bagStates[i].account_id] = bagStates[i];
    }

    var cardsWrap = document.getElementById("bag-account-cards");
    var tableWrap = document.getElementById("bag-table-wrap");
    var metaEl = document.getElementById("bag-table-meta");
    if (metaEl) metaEl.textContent = accounts.length + (accounts.length === 1 ? " conta" : " contas");

    if (!accounts.length) {
      if (cardsWrap) cardsWrap.innerHTML = '<div class="empty-state">Nenhuma conta pokeafk.io cadastrada.</div>';
      if (tableWrap) tableWrap.innerHTML = '<div class="empty-state">Adicione contas pokeafk.io para acompanhar a Bolsa consolidada.</div>';
      return;
    }

    var selectedBallLabel = "Pokébolas";
    for (var bf = 0; bf < BALL_FILTERS.length; bf++) {
      if (BALL_FILTERS[bf].id === local.bagBallFilter && local.bagBallFilter !== "all") {
        selectedBallLabel = BALL_FILTERS[bf].label;
      }
    }

    if (cardsWrap) {
      cardsWrap.innerHTML = accounts
        .map(function (acc) {
          var bs = bagByAcc[acc.id];
          var items = (bs && bs.items) || [];
          var hasItemsRead = items.length > 0;
          var ballSum = 0;
          var potionSum = 0;
          var reviveSum = 0;
          for (var j = 0; j < items.length; j++) {
            var it = items[j];
            if (it.category === "pokeballs" && matchesBallFilter(it, local.bagBallFilter)) {
              ballSum += Number(it.quantity || 0);
            }
            if (isReviveItem(it)) {
              reviveSum += Number(it.quantity || 0);
            } else if (isPotionItem(it)) {
              potionSum += Number(it.quantity || 0);
            }
          }
          var moneyVal = bs && bs.money_pokedollars !== null && bs.money_pokedollars !== undefined ? bs.money_pokedollars : null;
          var gemsVal = bs && bs.gems !== null && bs.gems !== undefined ? bs.gems : null;
          var diamVal = bs && bs.diamonds !== null && bs.diamonds !== undefined ? bs.diamonds : null;

          return (
            '<div class="bag-account-card">' +
            '  <div class="bag-account-head">' +
            '    <div><strong>' + escapeHtml(acc.account_name) + '</strong><div class="item-meta">' + (bs ? (hasItemsRead ? "Bolsa lida " : "Moedas lidas ") + escapeHtml(formatDateTime(bs.updated_at)) : "Aguardando leitura") + "</div></div>" +
            '    <button class="btn btn-ghost btn-sm" type="button" data-focus-account="' + escapeHtml(acc.id) + '">Focar</button>' +
            "  </div>" +
            '  <div class="bag-currencies-row">' +
            '    <span class="bag-money-val" title="' + (moneyVal !== null ? "₽ " + formatNumber(moneyVal) : "Não lido") + '">' + svgIcon("coin", "icon-gold") + "<span>" + (moneyVal !== null ? "₽ " + escapeHtml(formatCompactPt(moneyVal)) : "₽ —") + "</span></span>" +
            '    <span class="bag-gems-val">' + svgIcon("gem", "icon-sm icon-cyan") + "<span>" + (gemsVal !== null ? formatNumber(gemsVal) : "—") + "</span>" + (diamVal !== null ? svgIcon("diamond", "icon-sm icon-accent") + "<span>" + formatNumber(diamVal) + "</span>" : "") + "</span>" +
            "  </div>" +
            '  <div class="bag-mini-kpis">' +
            '    <div class="bag-mini-kpi' + (hasItemsRead && ballSum === 0 ? " is-zero" : "") + '"><span class="bag-mini-kpi-label">' + svgIcon("pokeball", "icon-sm") + "<span>" + escapeHtml(selectedBallLabel) + '</span></span><strong class="bag-mini-kpi-val">' + (hasItemsRead ? formatNumber(ballSum) : "—") + "</strong></div>" +
            '    <div class="bag-mini-kpi' + (hasItemsRead && potionSum === 0 ? " is-zero" : "") + '"><span class="bag-mini-kpi-label">' + svgIcon("potion", "icon-sm") + '<span>Poções</span></span><strong class="bag-mini-kpi-val">' + (hasItemsRead ? formatNumber(potionSum) : "—") + "</strong></div>" +
            '    <div class="bag-mini-kpi' + (hasItemsRead && reviveSum === 0 ? " is-zero" : "") + '"><span class="bag-mini-kpi-label">' + svgIcon("revive", "icon-sm") + '<span>Reviver</span></span><strong class="bag-mini-kpi-val">' + (hasItemsRead ? formatNumber(reviveSum) : "—") + "</strong></div>" +
            "  </div>" +
            "</div>"
          );
        })
        .join("");
    }

    // Monta índice consolidado de itens por categoria
    var byCategory = { pokeballs: {}, healing: {}, other: {} };

    function seedDefaults(targetMap, defaults) {
      for (var d = 0; d < defaults.length; d++) {
        targetMap[defaults[d].item_id] = {
          item_id: defaults[d].item_id,
          name: defaults[d].name,
          counts: {}
        };
      }
    }
    seedDefaults(byCategory.pokeballs, DEFAULT_BALL_ROWS);
    seedDefaults(byCategory.healing, DEFAULT_HEAL_ROWS);

    for (var aIdx = 0; aIdx < accounts.length; aIdx++) {
      var accId = accounts[aIdx].id;
      var bs2 = bagByAcc[accId];
      var list = (bs2 && bs2.items) || [];
      for (var k = 0; k < list.length; k++) {
        var entry = list[k];
        var bucket = entry.category === "pokeballs" ? byCategory.pokeballs : entry.category === "healing" ? byCategory.healing : byCategory.other;
        var normId = (entry.item_id || entry.name || "").toLowerCase();
        if (!bucket[normId]) {
          bucket[normId] = { item_id: normId, name: entry.name || entry.item_id, counts: {} };
        }
        bucket[normId].counts[accId] = (bucket[normId].counts[accId] || 0) + Number(entry.quantity || 0);
      }
    }

    var colSpan = accounts.length + 2;
    var headerCols = accounts.map(function (a) { return '<th class="num">' + escapeHtml(a.account_name) + "</th>"; }).join("");

    function currencyRow(label, getter, prefix) {
      var total = 0;
      var hasAny = false;
      var cells = accounts
        .map(function (a) {
          var bs3 = bagByAcc[a.id];
          var v = bs3 ? getter(bs3) : null;
          if (v !== null && v !== undefined) {
            total += Number(v);
            hasAny = true;
            return '<td class="num">' + escapeHtml((prefix || "") + formatNumber(v)) + "</td>";
          }
          return '<td class="num muted-label">—</td>';
        })
        .join("");
      return (
        "<tr><td><strong>" + escapeHtml(label) + "</strong></td>" +
        cells +
        '<td class="num bag-cell-total">' + (hasAny ? escapeHtml((prefix || "") + formatNumber(total)) : "—") + "</td></tr>"
      );
    }

    function itemGroupRows(mapObj, filterFn) {
      var rows = Object.keys(mapObj)
        .map(function (k) { return mapObj[k]; })
        .filter(function (row) {
          if (filterFn && !filterFn(row)) return false;
          if (local.bagShowAll) return true;
          var sum = 0;
          for (var c = 0; c < accounts.length; c++) sum += Number(row.counts[accounts[c].id] || 0);
          return sum > 0 || mapObj === byCategory.pokeballs || mapObj === byCategory.healing;
        })
        .sort(function (a, b) { return a.name.localeCompare(b.name); });

      if (!rows.length) {
        return '<tr><td colspan="' + colSpan + '" class="muted-label" style="text-align:center;">Nenhum item lido nesta categoria ainda.</td></tr>';
      }
      return rows
        .map(function (row) {
          var total = 0;
          var anyRead = false;
          var cells = accounts
            .map(function (a) {
              var bsAcc = bagByAcc[a.id];
              var accRead = bsAcc && bsAcc.items && bsAcc.items.length > 0;
              if (!accRead) {
                return '<td class="num muted-label">—</td>';
              }
              anyRead = true;
              var q = Number(row.counts[a.id] || 0);
              total += q;
              var cls = q === 0 ? "num bag-cell-zero" : "num";
              return '<td class="' + cls + '">' + formatNumber(q) + "</td>";
            })
            .join("");
          return (
            "<tr><td>" + escapeHtml(row.name) + "</td>" +
            cells +
            '<td class="num bag-cell-total' + (anyRead && total === 0 ? " bag-cell-zero" : "") + '">' + (anyRead ? formatNumber(total) : "—") + "</td></tr>"
          );
        })
        .join("");
    }

    var tbodyHtml =
      '<tr class="bag-table-group-row"><td colspan="' + colSpan + '">Dinheiro</td></tr>' +
      currencyRow("Dinheiro ₽", function (b) { return b.money_pokedollars; }, "₽ ") +
      currencyRow("Gemas", function (b) { return b.gems; }, "") +
      currencyRow("Diamantes", function (b) { return b.diamonds; }, "") +
      '<tr class="bag-table-group-row"><td colspan="' + colSpan + '">Pokébolas</td></tr>' +
      itemGroupRows(byCategory.pokeballs, function (row) { return matchesBallFilter(row, local.bagBallFilter); }) +
      '<tr class="bag-table-group-row"><td colspan="' + colSpan + '">Cura e reviver</td></tr>' +
      itemGroupRows(byCategory.healing, null) +
      '<tr class="bag-table-group-row"><td colspan="' + colSpan + '">Frutas e outros itens</td></tr>' +
      itemGroupRows(byCategory.other, null);

    if (tableWrap) {
      tableWrap.innerHTML =
        '<table class="data-table"><thead><tr><th>Item</th>' +
        headerCols +
        '<th class="num">Total</th></tr></thead><tbody>' +
        tbodyHtml +
        "</tbody></table>";
    }
  }

  hub.registerTab("bag", function (container, state) {
    if (container.dataset.initialized !== "1") {
      initBagTab(container);
    }
    renderBagTab(state);
  });

  // =========================================================================
  // 5. ABA GUIA (Iniciante, Tier List 2.5.5 Bands, 25 Naturezas, 19 Tipos)
  // =========================================================================

  var TIER_PRESETS = [
    { id: "lv100_kanto_johto", label: "Nível 100 · Kanto e Johto", level: 100 },
    { id: "lv150_hoenn", label: "Nível 150 · até Hoenn", level: 150 },
    { id: "lv350_outland", label: "Nível 350 · até Outland", level: 350 },
    { id: "lv450_sinnoh", label: "Nível 450 · Sinnoh", level: 450 }
  ];

  var TIER_BANDS = [
    { id: "S", sub: "os melhores", cls: "tier-band-s" },
    { id: "A", sub: "ótimos", cls: "tier-band-a" },
    { id: "B", sub: "bons", cls: "tier-band-b" },
    { id: "C", sub: "medianos", cls: "tier-band-c" },
    { id: "D", sub: "fracos", cls: "tier-band-d" }
  ];

  function initGuideTab(container) {
    container.innerHTML =
      '<div class="subtab-bar">' +
      '  <button class="subtab-btn is-active" type="button" data-guide-sub="beginner">Guia do Iniciante</button>' +
      '  <button class="subtab-btn" type="button" data-guide-sub="tier_list">Tier list</button>' +
      '  <button class="subtab-btn" type="button" data-guide-sub="natures">Naturezas (25)</button>' +
      '  <button class="subtab-btn" type="button" data-guide-sub="types">Calculadora de Tipos (19)</button>' +
      "</div>" +
      '<div id="guide-panel-beginner" class="stack-list"></div>' +
      '<div id="guide-panel-tier_list" class="stack-list is-hidden"></div>' +
      '<div id="guide-panel-natures" class="stack-list is-hidden"></div>' +
      '<div id="guide-panel-types" class="stack-list is-hidden"></div>';

    container.dataset.initialized = "1";
    renderGuideBeginner();

    container.querySelector(".subtab-bar").addEventListener("click", function (ev) {
      var btn = ev.target.closest("[data-guide-sub]");
      if (!btn) return;
      switchGuideSubtab(btn.getAttribute("data-guide-sub"), hub.getState());
    });
  }

  function switchGuideSubtab(subId, state) {
    local.guideSubtab = subId;
    var root = document.getElementById("tab-guide");
    if (!root) return;
    var btns = root.querySelectorAll("[data-guide-sub]");
    for (var i = 0; i < btns.length; i++) {
      var isAct = btns[i].getAttribute("data-guide-sub") === subId;
      btns[i].classList.toggle("is-active", isAct);
      btns[i].setAttribute("aria-pressed", isAct ? "true" : "false");
    }
    var panels = ["beginner", "tier_list", "natures", "types"];
    for (var j = 0; j < panels.length; j++) {
      var p = document.getElementById("guide-panel-" + panels[j]);
      if (p) p.classList.toggle("is-hidden", panels[j] !== subId);
    }
    if (subId === "tier_list") {
      renderTierListShell();
      if (!local.tierListData) {
        requestTierListV2();
      } else {
        renderTierListBands(state);
      }
    } else if (subId === "natures") {
      renderNaturesPanel(state);
    } else if (subId === "types") {
      renderTypesPanel(state);
      if (!local.typeCalcRequested) {
        local.typeCalcRequested = true;
        requestTypeCalc();
      }
    }
  }

  function renderGuideBeginner() {
    var el = document.getElementById("guide-panel-beginner");
    if (!el) return;
    el.innerHTML =
      '<div class="guide-grid">' +
      '  <div class="card guide-article">' +
      "    <h3>1. Primeiros Passos</h3>" +
      "    <ul>" +
      "      <li>Escolha um inicial com golpe em área (AoE) rápido — <strong>Blastoise</strong> (Surf) e <strong>Charizard</strong> (Heat Wave) escalam muito bem até hunts de nível alto.</li>" +
      "      <li>Priorize desbloquear insígnias em Kanto e Johto para avançar para Hoenn, Sinnoh, Outland e Fronteira, onde o XP por abate escala muito mais rápido.</li>" +
      "      <li>Use a aba <strong>Hunts</strong> selecionando seu Pokémon direto do Time/PC para descobrir o melhor ponto com risco <strong>Seguro (≤ 25%)</strong>.</li>" +
      "    </ul>" +
      "  </div>" +
      '  <div class="card guide-article">' +
      "    <h3>2. Farm de XP Eficiente</h3>" +
      "    <ul>" +
      "      <li>Prefira hunts com <strong>vantagem 2× ou 4×</strong> (ex.: Água em Magcargo = 4×) para abater em 1 golpe e minimizar dano recebido.</li>" +
      "      <li>Em bandos (2× a 4× inimigos), golpes <strong>AoE</strong> multiplicam drasticamente os abates/h.</li>" +
      "      <li>Use o Analisador do jogo (<strong>H → COPIAR</strong>) na aba <strong>Farm XP</strong>: tempo parado acima de 15% derruba mais o XP/h real do que a diferença entre IVs.</li>" +
      "      <li>Sessões contínuas ≥ 5 min entram automaticamente na coluna <strong>Medido</strong> e substituem estimativas em hunts de alto risco.</li>" +
      "    </ul>" +
      "  </div>" +
      '  <div class="card guide-article">' +
      "    <h3>3. Farm de ₽, Bolsa e Mercado</h3>" +
      "    <ul>" +
      "      <li>Hunts de abate rápido (1 hit) geram mais encontros por hora, aumentando chances de Shiny, drops e Pokédollars (₽).</li>" +
      "      <li>Use a aba <strong>Bolsa</strong> para ver ₽, Gemas, Pokébolas, Poções e Reviver de todas as contas sem precisar abrir uma por uma.</li>" +
      "      <li>Configure regras no <strong>Radar</strong> (ex.: Shiny barato ou IV ≥ 85%) — o Radar apenas observa passivamente o Mercado quando você o abre, sem automação de compra.</li>" +
      "    </ul>" +
      "  </div>" +
      '  <div class="card guide-article">' +
      "    <h3>4. Alts Dentro das Regras</h3>" +
      "    <ul>" +
      "      <li><strong>Limite de contas:</strong> respeite o máximo de <strong>até 4 contas por pessoa</strong> e <strong>até 4 contas online simultaneamente por rede/IP</strong>.</li>" +
      "      <li><strong>Proibido transferir entre alts:</strong> nunca transfira Pokémon, itens, gemas ou ₽ entre contas próprias (cada conta deve progredir de forma independente).</li>" +
      "      <li>No Idle Hub, use a <strong>Grade 2×2</strong> com perfis WebKit isolados para acompanhar suas contas. O modo <code>⇆ Sincronizar</code> possui trava explícita contra botões de compra, venda, troca e chat.</li>" +
      "    </ul>" +
      "  </div>" +
      '  <div class="card guide-article span-full">' +
      "    <h3>5. Resumo das Mecânicas do Motor</h3>" +
      "    <ul>" +
      "      <li><strong>STAB (1,5×):</strong> golpes do mesmo tipo do Pokémon causam +50% de dano. Combinado com fraqueza dupla (4×), chega a 6× de multiplicador.</li>" +
      "      <li><strong>IVs (0–31) &amp; Natureza (±10%):</strong> naturezas ofensivas (Modest/Adamant/Timid/Jolly) aumentam em 10% o atributo principal e reduzem 10% um secundário.</li>" +
      "      <li><strong>Modelo de Risco:</strong> <strong>Seguro (≤ 25% HP/abate)</strong> sem perda · <strong>Perigo (≤ 50%)</strong> ativa cura automática com leve desaceleração · <strong>Alto risco (&gt; 50%)</strong> aplica desconto estimado por desmaios até haver histórico <strong>Medido</strong>.</li>" +
      "      <li><strong>Bônus de XP ×:</strong> informe seu multiplicador total (VIP 1,25×, Boosts, Clã, Veterano) na aba Hunts para alinhar o modelo com o seu XP/h real.</li>" +
      "    </ul>" +
      "  </div>" +
      "</div>";
  }

  function renderTierListShell() {
    var panel = document.getElementById("guide-panel-tier_list");
    if (!panel || panel.dataset.built === "1") return;
    panel.dataset.built = "1";

    var presetsHtml = TIER_PRESETS.map(function (p) {
      return (
        '<button type="button" class="account-pill' +
        (local.tierPreset === p.id ? " is-active" : "") +
        '" data-tier-preset="' + p.id + '">' + escapeHtml(p.label) + "</button>"
      );
    }).join("");

    panel.innerHTML =
      '<div class="card">' +
      '  <div class="card-header">' +
      '    <div><h2>Tier List do Motor pokeAFK</h2><p class="card-subtitle">Clique em qualquer Pokémon para ver o moveset recomendado, natureza ideal, atributos no nível do preset e simular em Hunts.</p></div>' +
      '    <div class="account-pills" id="tier-mode-pills">' +
      '      <button type="button" class="account-pill is-active" data-tier-mode="farm_xp">Farm de XP</button>' +
      '      <button type="button" class="account-pill" data-tier-mode="general_strength">Força geral</button>' +
      "    </div>" +
      "  </div>" +
      '  <div class="account-pills mb-sm" id="tier-preset-pills">' + presetsHtml + "</div>" +
      '  <div class="toolbar-group">' +
      '    <select id="tier-filter-type"><option value="">Todos os tipos</option></select>' +
      '    <input id="tier-search" type="search" placeholder="Procurar Pokémon…" />' +
      '    <label class="checkbox-field"><input id="tier-final-only" type="checkbox" checked /><span>só formas finais</span></label>' +
      '    <label class="checkbox-field"><input id="tier-show-legendaries" type="checkbox" /><span>mostrar lendários</span></label>' +
      '    <span id="tier-count" class="muted-label">Carregando…</span>' +
      "  </div>" +
      "</div>" +
      '<div id="tier-detail-wrap" class="is-hidden"></div>' +
      '<div id="tier-bands-container" class="tier-bands-wrap"></div>';

    document.getElementById("tier-mode-pills").addEventListener("click", function (ev) {
      var btn = ev.target.closest("[data-tier-mode]");
      if (!btn) return;
      local.tierMode = btn.getAttribute("data-tier-mode");
      local.tierSelectedSpecies = null;
      syncTierControlPills();
      requestTierListV2();
    });

    document.getElementById("tier-preset-pills").addEventListener("click", function (ev) {
      var btn = ev.target.closest("[data-tier-preset]");
      if (!btn) return;
      local.tierPreset = btn.getAttribute("data-tier-preset");
      local.tierSelectedSpecies = null;
      syncTierControlPills();
      requestTierListV2();
    });

    document.getElementById("tier-final-only").addEventListener("change", function (ev) {
      local.tierFinalOnly = Boolean(ev.target.checked);
      requestTierListV2();
    });

    document.getElementById("tier-show-legendaries").addEventListener("change", function (ev) {
      local.tierShowLegendaries = Boolean(ev.target.checked);
      requestTierListV2();
    });

    document.getElementById("tier-search").addEventListener("input", function () {
      renderTierListBands(hub.getState());
    });
    document.getElementById("tier-filter-type").addEventListener("change", function () {
      renderTierListBands(hub.getState());
    });

    document.getElementById("tier-bands-container").addEventListener("click", function (ev) {
      var card = ev.target.closest("[data-tier-species]");
      if (!card) return;
      var sp = card.getAttribute("data-tier-species");
      local.tierSelectedSpecies = local.tierSelectedSpecies === sp ? null : sp;
      renderTierListBands(hub.getState());
    });

    document.getElementById("tier-detail-wrap").addEventListener("click", function (ev) {
      var closeBtn = ev.target.closest("[data-tier-detail-close]");
      if (closeBtn) {
        local.tierSelectedSpecies = null;
        renderTierListBands(hub.getState());
        return;
      }
      var simBtn = ev.target.closest("[data-tier-open-hunts]");
      if (simBtn) {
        openTierEntryInHunts(simBtn.getAttribute("data-tier-open-hunts"));
      }
    });
  }

  function syncTierControlPills() {
    var modeBtns = document.querySelectorAll("#tier-mode-pills [data-tier-mode]");
    for (var i = 0; i < modeBtns.length; i++) {
      var mAct = modeBtns[i].getAttribute("data-tier-mode") === local.tierMode;
      modeBtns[i].classList.toggle("is-active", mAct);
      modeBtns[i].setAttribute("aria-pressed", mAct ? "true" : "false");
    }
    var presetBtns = document.querySelectorAll("#tier-preset-pills [data-tier-preset]");
    for (var j = 0; j < presetBtns.length; j++) {
      var pAct = presetBtns[j].getAttribute("data-tier-preset") === local.tierPreset;
      presetBtns[j].classList.toggle("is-active", pAct);
      presetBtns[j].setAttribute("aria-pressed", pAct ? "true" : "false");
    }
  }

  function requestTierListV2() {
    var countEl = document.getElementById("tier-count");
    if (countEl) countEl.textContent = "Calculando…";
    hub.sendAction("guide_tier_list", {
      mode: local.tierMode,
      preset: local.tierPreset,
      final_forms_only: local.tierFinalOnly,
      show_legendaries: local.tierShowLegendaries
    });
  }

  function openTierEntryInHunts(speciesName) {
    if (!local.tierListData || !local.tierListData.entries) return;
    var entry = null;
    for (var i = 0; i < local.tierListData.entries.length; i++) {
      if (local.tierListData.entries[i].species === speciesName) {
        entry = local.tierListData.entries[i];
        break;
      }
    }
    if (!entry) return;
    var presetLevel = local.tierListData.level || 100;
    hub.switchTab("hunts");
    var spEl = document.getElementById("hunts-species");
    var lvEl = document.getElementById("hunts-level");
    var natEl = document.getElementById("hunts-nature");
    var picker = document.getElementById("hunts-owned-picker");
    if (picker) picker.value = "";
    if (spEl) spEl.value = entry.species;
    if (lvEl) lvEl.value = String(presetLevel);
    if (natEl && entry.recommended_nature) natEl.value = entry.recommended_nature;
    local.huntsMoves = [];
    hub.sendAction("hunts_perfect_moveset", { species: entry.species, level: presetLevel });
  }

  function renderTierDetail(entry, state, presetLevel) {
    var wrap = document.getElementById("tier-detail-wrap");
    if (!wrap) return;
    if (!entry) {
      wrap.classList.add("is-hidden");
      wrap.innerHTML = "";
      return;
    }
    wrap.classList.remove("is-hidden");
    var typesHtml = (entry.types || [])
      .map(function (t) { return renderTypePill(t, colorForPtType(state, t)); })
      .join(" ");
    var movesHtml = (entry.recommended_moves || [])
      .map(function (m) { return '<span class="badge badge-accent">' + escapeHtml(m) + "</span>"; })
      .join(" ");
    var st = entry.stats || { hp: 0, atk: 0, def: 0, spa: 0, spd: 0, spe: 0, total: entry.stats_total };

    wrap.innerHTML =
      '<div class="tier-detail-card">' +
      '  <div class="card-header">' +
      '    <div class="poke-inline">' +
      pokemonSpriteHtml(entry.species, { size: 56, dexId: entry.dex_id, framed: true }) +
      '    <div>' +
      '      <div class="row-inline">' +
      '        <strong class="tier-detail-name">#' + entry.rank + " " + escapeHtml(entry.species) + "</strong>" +
      '        <span class="badge badge-accent">Tier ' + escapeHtml(entry.tier) + "</span>" +
      (entry.is_legendary ? '<span class="badge badge-shiny">' + svgIcon("star", "icon-sm") + " Lendário</span>" : "") +
      typesHtml +
      "      </div>" +
      '      <p class="card-subtitle">#' + entry.dex_id + " · " + escapeHtml(entry.region) + " · Nv. " + presetLevel + " · Natureza ideal: <strong>" + escapeHtml(entry.recommended_nature || "Modest") + "</strong> · Melhor hunt: <strong>" + escapeHtml(entry.best_hunt_name) + "</strong> (" + escapeHtml(formatXpHour(entry.best_xp_per_hour)) + " · " + escapeHtml(entry.risk_label) + ")</p>" +
      "    </div></div>" +
      '    <div class="toolbar-group">' +
      '      <button type="button" class="btn btn-primary btn-sm" data-tier-open-hunts="' + escapeHtml(entry.species) + '">Abrir no Simulador de Hunts</button>' +
      '      <button type="button" class="btn btn-ghost btn-sm" data-tier-detail-close="1">Fechar</button>' +
      "    </div>" +
      "  </div>" +
      '  <div class="toolbar-group"><span class="muted-label-strong">Moveset recomendado:</span>' + (movesHtml || '<span class="muted-label">—</span>') + "</div>" +
      '  <div class="tier-stats-row">' +
      '    <div class="tier-stat-chip"><span>HP</span><strong>' + st.hp + "</strong></div>" +
      '    <div class="tier-stat-chip"><span>Atk</span><strong>' + st.atk + "</strong></div>" +
      '    <div class="tier-stat-chip"><span>Def</span><strong>' + st.def + "</strong></div>" +
      '    <div class="tier-stat-chip"><span>SpA</span><strong>' + st.spa + "</strong></div>" +
      '    <div class="tier-stat-chip"><span>SpD</span><strong>' + st.spd + "</strong></div>" +
      '    <div class="tier-stat-chip"><span>Spe</span><strong>' + st.spe + "</strong></div>" +
      '    <div class="tier-stat-chip"><span>Total</span><strong>' + st.total + "</strong></div>" +
      '    <div class="tier-stat-chip"><span>Bulk</span><strong>' + Number(entry.bulk_index).toFixed(0) + "</strong></div>" +
      "  </div>" +
      "</div>";
  }

  function renderTierListBands(state) {
    var typeSel = document.getElementById("tier-filter-type");
    if (typeSel && typeSel.options.length <= 1 && state && state.catalog_meta && state.catalog_meta.types) {
      var opts = '<option value="">Todos os tipos</option>';
      state.catalog_meta.types.forEach(function (t) {
        opts += '<option value="' + escapeHtml(t.pt_name) + '">' + escapeHtml(t.pt_name) + "</option>";
      });
      typeSel.innerHTML = opts;
    }

    var container = document.getElementById("tier-bands-container");
    var countEl = document.getElementById("tier-count");
    if (!container || !local.tierListData) return;

    var q = (document.getElementById("tier-search").value || "").trim().toLowerCase();
    var typeF = document.getElementById("tier-filter-type").value || "";
    var isStrength = local.tierListData.mode === "general_strength";

    var entries = (local.tierListData.entries || []).filter(function (e) {
      if (typeF && e.types.indexOf(typeF) === -1) return false;
      if (q && e.species.toLowerCase().indexOf(q) === -1 && e.region.toLowerCase().indexOf(q) === -1) {
        return false;
      }
      return true;
    });

    if (countEl) {
      countEl.textContent = entries.length + " de " + (local.tierListData.total || 0) + " Pokémon (Nv. " + local.tierListData.level + ")";
    }

    var selectedEntry = null;
    if (local.tierSelectedSpecies) {
      for (var s = 0; s < entries.length; s++) {
        if (entries[s].species === local.tierSelectedSpecies) {
          selectedEntry = entries[s];
          break;
        }
      }
    }
    renderTierDetail(selectedEntry, state, local.tierListData.level || 100);

    var byTier = { S: [], A: [], B: [], C: [], D: [] };
    for (var i = 0; i < entries.length; i++) {
      var t = entries[i].tier;
      if (!byTier[t]) byTier[t] = [];
      byTier[t].push(entries[i]);
    }

    container.innerHTML = TIER_BANDS.map(function (band) {
      var items = byTier[band.id] || [];
      if (!items.length) return "";
      var cardsHtml = items
        .map(function (e) {
          var typesHtml = (e.types || [])
            .map(function (tp) { return renderTypePill(tp, colorForPtType(state, tp)); })
            .join(" ");
          var metricLine = isStrength
            ? "Força " + Number(e.score).toFixed(0) + " · Bulk " + Number(e.bulk_index).toFixed(0)
            : formatXpHour(e.best_xp_per_hour) + " · " + e.best_hunt_name;
          var isSel = local.tierSelectedSpecies === e.species;
          return (
            '<button type="button" class="tier-poke-card' + (isSel ? " is-selected" : "") + '" data-tier-species="' + escapeHtml(e.species) + '">' +
            '  <div class="tier-poke-head"><span class="poke-inline-sm">' + pokemonSpriteHtml(e.species, { size: 32, dexId: e.dex_id }) + '<span><span class="tier-poke-rank">#' + e.rank + "</span> " + (e.is_legendary ? svgIcon("star", "icon-sm icon-gold") + " " : "") + escapeHtml(e.species) + "</span></span></div>" +
            '  <div class="chip-group">' + typesHtml + "</div>" +
            '  <div class="tier-poke-metric" title="' + escapeHtml(metricLine) + '">' + escapeHtml(metricLine) + "</div>" +
            "</button>"
          );
        })
        .join("");

      return (
        '<div class="tier-band ' + band.cls + '">' +
        '  <div class="tier-band-label">' +
        '    <span class="tier-band-letter">' + band.id + "</span>" +
        '    <span class="tier-band-sub">' + band.sub + "</span>" +
        '    <span class="muted-label">' + items.length + "</span>" +
        "  </div>" +
        '  <div class="tier-band-cards">' + cardsHtml + "</div>" +
        "</div>"
      );
    }).join("") || '<div class="empty-state">Nenhum Pokémon encontrado para o filtro atual.</div>';
  }

  function renderNaturesPanel(state) {
    var panel = document.getElementById("guide-panel-natures");
    if (!panel) return;
    if (panel.dataset.built !== "1") {
      panel.dataset.built = "1";
      panel.innerHTML =
        '<div class="card">' +
        '  <div class="card-header"><div><h2>Tabela Completa das 25 Naturezas</h2><p class="card-subtitle">Naturezas ativas concedem +10% em um atributo e −10% em outro; neutras não alteram atributos.</p></div>' +
        '  <div class="toolbar-group"><select id="natures-stat-filter"><option value="">Todos os bônus</option><option value="Ataque">+10% Ataque</option><option value="Defesa">+10% Defesa</option><option value="Atq. Esp.">+10% Atq. Esp.</option><option value="Def. Esp.">+10% Def. Esp.</option><option value="Velocidade">+10% Velocidade</option><option value="neutra">Neutras</option></select></div></div>' +
        '  <div class="table-wrap"><table class="data-table"><thead><tr><th>Natureza (pt-BR / EN)</th><th>+10% Atributo</th><th>−10% Atributo</th><th>Tipo</th></tr></thead><tbody id="natures-table-body"></tbody></table></div>' +
        "</div>";
      document.getElementById("natures-stat-filter").addEventListener("change", function () {
        renderNaturesRows(hub.getState());
      });
    }
    renderNaturesRows(state);
  }

  function renderNaturesRows(state) {
    var tbody = document.getElementById("natures-table-body");
    if (!tbody) return;
    var filter = document.getElementById("natures-stat-filter")
      ? document.getElementById("natures-stat-filter").value
      : "";
    var natures = (state && state.catalog_meta && state.catalog_meta.natures) || [];
    var filtered = natures.filter(function (n) {
      if (!filter) return true;
      if (filter === "neutra") return n.is_neutral;
      return n.increased === filter;
    });
    tbody.innerHTML = filtered
      .map(function (n) {
        return (
          "<tr>" +
          "<td><strong>" + escapeHtml(n.name_pt) + "</strong></td>" +
          "<td>" + (n.increased ? '<span class="badge badge-capture">+10% ' + escapeHtml(n.increased) + "</span>" : '<span class="muted-label">—</span>') + "</td>" +
          "<td>" + (n.decreased ? '<span class="badge badge-flee">−10% ' + escapeHtml(n.decreased) + "</span>" : '<span class="muted-label">—</span>') + "</td>" +
          "<td>" + (n.is_neutral ? '<span class="badge badge-neutral">Neutra</span>' : '<span class="badge badge-accent">Modificadora</span>') + "</td>" +
          "</tr>"
        );
      })
      .join("");
  }

  function renderTypesPanel(state) {
    var panel = document.getElementById("guide-panel-types");
    if (!panel) return;
    if (panel.dataset.built !== "1") {
      panel.dataset.built = "1";
      panel.innerHTML =
        '<div class="card">' +
        '  <div class="card-header"><div><h2>Calculadora de Tipos do pokeAFK (19 Tipos · Inclui Cristal)</h2><p class="card-subtitle">Matriz oficial do cliente pokeAFK (Elétrico dá 0× em Cristal; Fogo/Planta/Lutador/Venenoso/Terra/Aço dão 2×). Calcule defesas (4×, 2×, 1×, ½×, ¼×, Imune 0×) e cobertura ofensiva.</p></div></div>' +
        '  <div class="form-grid-3" style="margin-bottom:12px;">' +
        '    <label class="field"><span>Defesa: Tipo Primário</span><select id="type-calc-primary"></select></label>' +
        '    <label class="field"><span>Defesa: Tipo Secundário (opcional)</span><select id="type-calc-secondary"></select></label>' +
        '    <label class="field"><span>Ataque: Tipo do Golpe</span><select id="type-calc-attack"></select></label>' +
        "  </div>" +
        '  <div id="type-calc-results" class="split-grid"></div>' +
        "</div>" +
        '<div class="card">' +
        '  <div class="card-header"><div><h2>Matriz Completa 19 × 19</h2><p class="card-subtitle">Linhas = Tipo do Golpe (Ataque) · Colunas = Tipo do Alvo (Defesa).</p></div></div>' +
        '  <div id="type-matrix-container" class="type-matrix-wrap"></div>' +
        "</div>";

      document.getElementById("type-calc-primary").addEventListener("change", requestTypeCalc);
      document.getElementById("type-calc-secondary").addEventListener("change", requestTypeCalc);
      document.getElementById("type-calc-attack").addEventListener("change", requestTypeCalc);
    }

    var types = (state && state.catalog_meta && state.catalog_meta.types) || [];
    var pSel = document.getElementById("type-calc-primary");
    var sSel = document.getElementById("type-calc-secondary");
    var aSel = document.getElementById("type-calc-attack");
    if (pSel && pSel.options.length === 0 && types.length) {
      var opts = types
        .map(function (t) { return '<option value="' + escapeHtml(t.id) + '">' + escapeHtml(t.pt_name) + "</option>"; })
        .join("");
      pSel.innerHTML = opts;
      pSel.value = "fire";
      sSel.innerHTML = '<option value="">Nenhum (Tipo simples)</option>' + opts;
      sSel.value = "rock";
      aSel.innerHTML = opts;
      aSel.value = "water";
    }
    renderTypeMatrix(state);
  }

  function requestTypeCalc() {
    var pSel = document.getElementById("type-calc-primary");
    if (!pSel) return;
    hub.sendAction("guide_type_calc", {
      primary: pSel.value || "fire",
      secondary: document.getElementById("type-calc-secondary").value || "",
      attack: document.getElementById("type-calc-attack").value || "water"
    });
  }

  function renderTypeCalcResults(data) {
    var out = document.getElementById("type-calc-results");
    if (!out || !data || !data.defense || !data.offense) return;
    var def = data.defense;
    var off = data.offense;

    function groupHtml(title, items) {
      var body = items && items.length
        ? items.map(function (t) { return renderTypePill(t.pt_name, t.color); }).join(" ")
        : '<span class="muted-label">Nenhum</span>';
      return (
        '<div class="matchup-group">' +
        '<span class="matchup-group-title">' + escapeHtml(title) + " (" + (items ? items.length : 0) + ")</span>" +
        '<div class="chip-group">' + body + "</div>" +
        "</div>"
      );
    }

    out.innerHTML =
      '<div class="stack-list">' +
      '  <div class="item-title">Defesa: ' +
      renderTypePill(def.primary.pt_name, def.primary.color) +
      (def.secondary ? " " + renderTypePill(def.secondary.pt_name, def.secondary.color) : "") +
      "  </div>" +
      groupHtml("Super fraco — 4×", def.quad_weak) +
      groupHtml("Fraco — 2×", def.double_weak) +
      groupHtml("Resistente — ½×", def.half_resist) +
      groupHtml("Muito resistente — ¼×", def.quarter_resist) +
      groupHtml("Imune — 0×", def.immune) +
      groupHtml("Neutro — 1×", def.neutral) +
      "</div>" +
      '<div class="stack-list">' +
      '  <div class="item-title">Ataque (Golpe): ' +
      renderTypePill(off.attack_type.pt_name, off.attack_type.color) +
      "  </div>" +
      groupHtml("Super efetivo — 2×", off.super_effective) +
      groupHtml("Pouco efetivo — ½×", off.not_very_effective) +
      groupHtml("Sem efeito — 0×", off.no_effect) +
      groupHtml("Neutro — 1×", off.neutral) +
      "</div>";
  }

  function renderTypeMatrix(state) {
    var wrap = document.getElementById("type-matrix-container");
    if (!wrap || wrap.dataset.built === "1") return;
    var tm = state && state.catalog_meta && state.catalog_meta.type_matrix;
    if (!tm || !tm.types || !tm.matrix) return;
    wrap.dataset.built = "1";

    var headers = tm.types
      .map(function (t) {
        return '<th title="' + escapeHtml(t.pt_name) + '">' + escapeHtml(t.pt_name.slice(0, 3)) + "</th>";
      })
      .join("");
    var rowsHtml = tm.types
      .map(function (atkType, i) {
        var cells = tm.matrix[i]
          .map(function (mult) {
            var cls = mult === 2 ? "tm-cell-2" : mult === 0.5 ? "tm-cell-half" : mult === 0 ? "tm-cell-zero" : "tm-cell-1";
            var txt = mult === 2 ? "2×" : mult === 0.5 ? "½" : mult === 0 ? "0" : "·";
            return '<td class="' + cls + '">' + txt + "</td>";
          })
          .join("");
        return "<tr><th>" + escapeHtml(atkType.pt_name.slice(0, 4)) + "</th>" + cells + "</tr>";
      })
      .join("");

    wrap.innerHTML =
      '<table class="type-matrix-table"><thead><tr><th>Atq\\Def</th>' +
      headers +
      "</tr></thead><tbody>" +
      rowsHtml +
      "</tbody></table>";
  }

  hub.registerTab("guide", function (container, state) {
    if (container.dataset.initialized !== "1") {
      initGuideTab(container);
    }
    if (local.guideSubtab === "natures") {
      renderNaturesPanel(state);
    } else if (local.guideSubtab === "types") {
      renderTypesPanel(state);
    } else if (local.guideSubtab === "tier_list" && local.tierListData) {
      renderTierListBands(state);
    }
  });

  hub.onActionResult("guide_tier_list", function (data) {
    local.tierListData = data;
    renderTierListBands(hub.getState());
  });

  hub.onActionResult("guide_type_calc", function (data) {
    local.typeCalcResult = data;
    renderTypeCalcResults(data);
  });
})();
