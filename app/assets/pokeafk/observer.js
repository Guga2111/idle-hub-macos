(function () {
  "use strict";
  // Nunca executa em páginas de login OAuth (Google, Discord, etc.) — apenas em pokeafk.io.
  try {
    var host = (window.location && window.location.hostname || "").toLowerCase();
    if (host !== "pokeafk.io" && !/\.pokeafk\.io$/.test(host)) {
      return;
    }
  } catch (_hostErr) {
    return;
  }
  if (window.__idleHubPokeAfkInstalled) {
    return;
  }
  window.__idleHubPokeAfkInstalled = true;

  var HANDLER_NAME = "idleHubPokeAfk";
  var diagnosticEnabled = false;
  var lastStateDigest = "";
  var lastMarketDigest = "";

  // IMPORTANTÍSSIMO: 100% leitura passiva do DOM visível.
  // Não altera NENHUM protótipo nativo (WebSocket, Worker, fetch, XHR, EventTarget, click)
  // para respeitar integralmente as checagens de integridade do pokeafk.io.

  function postToNative(envelope) {
    try {
      var handlers = window.webkit && window.webkit.messageHandlers;
      if (!handlers || !handlers[HANDLER_NAME]) {
        return;
      }
      handlers[HANDLER_NAME].postMessage(JSON.stringify(envelope));
    } catch (_err) {
      // Estritamente passivo: nunca interfere no jogo.
    }
  }

  // Unidades do formatador do jogo ("6,2 mi", "850 mil", "1,5B"). As mais longas vêm antes, e a
  // unidade não pode ser só a primeira letra da palavra seguinte ("₽500.000 Menor").
  var NUM_UNIT = "(?:milh(?:ão|ões|ao|oes)|mil|mi|bi|tri|k|m|b|t)(?![a-zà-ÿ])";
  var NUM_RE = new RegExp("(\\d[\\d.,]*)\\s*(" + NUM_UNIT + ")?", "i");
  var UNIT_FACTOR = { k: 1e3, mil: 1e3, m: 1e6, mi: 1e6, b: 1e9, bi: 1e9, t: 1e12, tri: 1e12 };

  function parsePtNumber(raw) {
    if (!raw) return null;
    var m = String(raw).toLowerCase().match(NUM_RE);
    if (!m) return null;
    var numStr = m[1].replace(/[.,]+$/, "");
    // Formato pt-BR: "6,2 mi" ou "1.250.000" ou "21"
    if (numStr.indexOf(",") !== -1 && numStr.indexOf(".") !== -1) {
      numStr = numStr.replace(/\./g, "").replace(",", ".");
    } else if (numStr.indexOf(",") !== -1) {
      numStr = numStr.replace(",", ".");
    } else if (/^\d{1,3}(\.\d{3})+$/.test(numStr)) {
      numStr = numStr.replace(/\./g, "");
    }
    var val = parseFloat(numStr);
    if (!isFinite(val)) return null;
    var unit = m[2] || "";
    if (unit) val *= unit.indexOf("milh") === 0 ? 1e6 : UNIT_FACTOR[unit];
    return val;
  }

  function textOf(root, selector) {
    var el = root && root.querySelector(selector);
    return el ? (el.textContent || "").trim() : "";
  }

  // Número da Pokédex pelo sprite (.../assets/mon/front/65s.png): é o único dado que
  // identifica a espécie quando o Pokémon tem apelido.
  function readSpriteDex(root) {
    if (!root) return null;
    var els = root.querySelectorAll("img[src*='/mon/'], [style*='/mon/']");
    for (var i = 0; i < els.length; i++) {
      var ref = (els[i].getAttribute("src") || "") + " " + (els[i].getAttribute("style") || "");
      var m = ref.match(/\/mon\/(?:front|icon)\/(\d{1,4})(?!\d)/);
      if (m) return parseInt(m[1], 10);
    }
    return null;
  }

  function cleanSpeciesText(raw) {
    if (!raw) return "";
    return String(raw)
      .replace(/[★☆]/g, " ")
      .replace(/\b(?:TIER\s*\d|SHINY|MEGA|NV\.?\s*\d+|LV\.?\s*\d+)\b/gi, " ")
      .replace(/\s+/g, " ")
      .trim();
  }

  function parseExactOrCompactInt(raw) {
    if (!raw) return null;
    var s = String(raw).trim();
    // Se tiver padrão "×1.075" ou "208.115.224" ou "Gemas: 21"
    var val = parsePtNumber(s);
    if (val === null) return null;
    return Math.max(0, Math.round(val));
  }

  function categorizeBagItem(itemId, name) {
    var combined = (String(itemId || "") + " " + String(name || "")).toLowerCase();
    if (
      combined.indexOf("smoke-ball") !== -1 ||
      combined.indexOf("smoke ball") !== -1 ||
      combined.indexOf("iron-ball") !== -1 ||
      combined.indexOf("iron ball") !== -1 ||
      combined.indexOf("light-ball") !== -1 ||
      combined.indexOf("light ball") !== -1 ||
      combined.indexOf("snowball") !== -1
    ) {
      return "other";
    }
    if (
      combined.indexOf("ball") !== -1 ||
      combined.indexOf("pokébola") !== -1 ||
      combined.indexOf("pokebola") !== -1 ||
      combined.indexOf("bola") !== -1
    ) {
      return "pokeballs";
    }
    if (
      combined.indexOf("potion") !== -1 ||
      combined.indexOf("poção") !== -1 ||
      combined.indexOf("pocao") !== -1 ||
      combined.indexOf("superpo") !== -1 ||
      combined.indexOf("hiperpo") !== -1 ||
      combined.indexOf("revive") !== -1 ||
      combined.indexOf("reviver") !== -1 ||
      combined.indexOf("full-restore") !== -1 ||
      combined.indexOf("full restore") !== -1 ||
      combined.indexOf("elixir") !== -1 ||
      combined.indexOf("ether") !== -1 ||
      combined.indexOf("antidote") !== -1 ||
      combined.indexOf("heal") !== -1 ||
      combined.indexOf("cura") !== -1
    ) {
      return "healing";
    }
    if (
      combined.indexOf("berry") !== -1 ||
      combined.indexOf("fruta") !== -1 ||
      combined.indexOf("baga") !== -1
    ) {
      return "berries";
    }
    return "other";
  }

  // O title traz o valor exato ("Dinheiro: ₽1.234.567"); o texto visível é compactado.
  function readCurrency(el) {
    if (!el) return null;
    var exact = parseExactOrCompactInt(el.getAttribute("title") || "");
    return exact !== null ? exact : parseExactOrCompactInt(textOf(el, ".hud-amt"));
  }

  function readHudCurrencies(headSample) {
    var moneyPokedollars = null;
    var gems = null;
    var diamonds = null;

    // O botão de diamantes também tem a classe .hud-gems: só data-act distingue os dois.
    var purse = document.querySelector(".hud-purse");
    if (purse) {
      moneyPokedollars = readCurrency(purse.querySelector(".hud-wallet"));
      diamonds = readCurrency(purse.querySelector("[data-act='diamonds']"));
      var gemsEl = purse.querySelector("[data-act='gemas']");
      // Com saldo zero o jogo não desenha o botão de gemas.
      gems = gemsEl ? readCurrency(gemsEl) : (diamonds !== null ? 0 : null);
    } else if (headSample) {
      var pdMatch = headSample.match(new RegExp("₽\\s*(\\d[\\d.,]*\\s*(?:" + NUM_UNIT + ")?)", "i"));
      if (pdMatch && !document.querySelector(".mk-offer, .mk-lp, .ha-pane:not([hidden])")) {
        moneyPokedollars = parseExactOrCompactInt(pdMatch[1]);
      }
    }

    return {
      moneyPokedollars: moneyPokedollars,
      gems: gems,
      diamonds: diamonds
    };
  }

  function readVisibleBagItems() {
    var byId = {};
    var items = [];

    function upsertItem(itemId, name, qty) {
      if (!itemId) return;
      var cleanId = String(itemId).trim();
      var cleanName = String(name || cleanId).trim();
      var cleanQty = typeof qty === "number" && isFinite(qty) ? Math.max(0, Math.round(qty)) : 0;
      if (Object.prototype.hasOwnProperty.call(byId, cleanId)) {
        var existing = byId[cleanId];
        if (cleanQty > existing.quantity) existing.quantity = cleanQty;
        if (!existing.name && cleanName) existing.name = cleanName;
        return;
      }
      var entry = {
        itemId: cleanId,
        name: cleanName,
        category: categorizeBagItem(cleanId, cleanName),
        quantity: cleanQty
      };
      byId[cleanId] = entry;
      items.push(entry);
    }

    // 1. Janela da Bolsa (button.bag-card[data-card])
    var cards = document.querySelectorAll("button.bag-card[data-card]");
    for (var i = 0; i < cards.length; i++) {
      var el = cards[i];
      var itemId = (el.getAttribute("data-card") || "").trim();
      if (!itemId || itemId.indexOf("rod:") === 0) continue;
      var nmEl = el.querySelector(".bag-nm");
      var name = nmEl ? (nmEl.textContent || "").trim() : "";
      if (!name) {
        name = (el.getAttribute("aria-label") || itemId).trim();
      }
      var qtyEl = el.querySelector(".bag-n");
      var qtyRaw = qtyEl ? (qtyEl.textContent || "").replace(/[×xX]/g, "").trim() : "";
      var qty = parseExactOrCompactInt(qtyRaw);
      if (qty === null) qty = 0;
      upsertItem(itemId, name, qty);
    }

    // 2. Painel de Auto-Caça / Captura (.ax-pick[data-ball], [data-heal], [data-item])
    var picks = document.querySelectorAll(
      "button.ax-pick[data-ball], button.ax-pick[data-heal], button.ax-pick[data-item], .capture-dock button[data-ball]"
    );
    for (var j = 0; j < picks.length; j++) {
      var pEl = picks[j];
      var pId = (
        pEl.getAttribute("data-ball") ||
        pEl.getAttribute("data-heal") ||
        pEl.getAttribute("data-item") ||
        ""
      ).trim();
      if (!pId) continue;
      var pNmEl = pEl.querySelector(".ax-pick-n");
      var pName = pNmEl ? (pNmEl.textContent || "").trim() : pId;
      // Último span / texto numérico do botão traz o estoque atual
      var pSpans = pEl.querySelectorAll("span");
      var pQty = null;
      for (var sIdx = pSpans.length - 1; sIdx >= 0; sIdx--) {
        if (pSpans[sIdx] === pNmEl) continue;
        var sTxt = (pSpans[sIdx].textContent || "").trim();
        if (/^[\d.,\s×xXkKmMi]+$/.test(sTxt) && /\d/.test(sTxt)) {
          pQty = parseExactOrCompactInt(sTxt.replace(/[×xX]/g, ""));
          if (pQty !== null) break;
        }
      }
      if (pQty === null) {
        var tailM = (pEl.textContent || "").match(/(\d[\d.,]*\s*(?:k|m|mi)?)\s*$/i);
        if (tailM) pQty = parseExactOrCompactInt(tailM[1]);
      }
      if (pQty !== null) {
        upsertItem(pId, pName, pQty);
      }
    }

    return items;
  }

  function cleanMoveNameFromDom(raw) {
    if (!raw) return "";
    return String(raw)
      .replace(/,\s*golpe\s*\d+.*$/i, "")
      .replace(/\s*\(tecla[^)]*\)\s*$/i, "")
      .replace(/\s*·.*$/, "")
      .replace(/^[↻★☆]\s*/, "")
      .replace(/\s+/g, " ")
      .trim();
  }

  function readActiveHudMoves() {
    var bySlot = {};
    var slots = document.querySelectorAll(".mb-slot[data-move], .tp-btn[data-move]");
    for (var i = 0; i < slots.length; i++) {
      var el = slots[i];
      var slotIdx = parseInt(el.getAttribute("data-slot") || String(i), 10);
      if (isNaN(slotIdx) || slotIdx < 0 || slotIdx > 5) slotIdx = i;
      if (bySlot[slotIdx]) continue;
      var moveId = (el.getAttribute("data-move") || "").trim();
      var moveType = (el.getAttribute("data-type") || "").trim().toLowerCase() || null;
      var aria = el.getAttribute("aria-label") || "";
      var title = el.getAttribute("title") || "";
      // Golpe copiado (Mimic/Sketch/Transform) vale só para a batalha atual: sem o golpe
      // original à vista, mantém o último moveset lido.
      if (/·\s*C[ÓO]PIA/i.test(title)) return [];
      var tpName = el.querySelector(".tp-name");
      var rawName = aria || title || (tpName ? tpName.textContent : "") || moveId;
      var name = cleanMoveNameFromDom(rawName);
      if (!name && moveId) {
        name = moveId.replace(/[-_]+/g, " ");
      }
      if (name) {
        bySlot[slotIdx] = {
          name: name,
          moveType: moveType
        };
      }
    }
    var out = [];
    for (var k = 0; k < 6; k++) {
      if (bySlot[k]) out.push(bySlot[k]);
    }
    if (out.length > 0) {
      return out.slice(0, 4);
    }

    // Sem barra de golpes não há leitura: o Resumo (.mv-sec) também mostra Pokémon do PC e a
    // lista de golpes para relembrar, sem nada que diga de quem são.
    return out;
  }

  function readHudTrainerAndActive() {
    var trainer = {};
    var activeMon = null;

    var bodyText = (document.body && document.body.innerText) ? document.body.innerText : "";
    var headSample = bodyText.length > 6000 ? bodyText.slice(0, 6000) : bodyText;

    // 1. Card do treinador no HUD
    var hudTrainer = document.querySelector(".hud-trainer");
    if (hudTrainer) {
      var hudName = textOf(hudTrainer, ".hud-trainer-name");
      if (hudName) trainer.trainerName = hudName;
      var hudLv = textOf(hudTrainer, ".hud-trainer-level").match(/(\d{1,4})/);
      if (hudLv) trainer.trainerLevel = parseInt(hudLv[1], 10);
      var vipEl = hudTrainer.querySelector(".hud-vip-status");
      if (vipEl) trainer.vip = Boolean(vipEl.querySelector(".vip-seal"));
      var xpEl = hudTrainer.querySelector(".hud-trainer-xp");
      var xpTotal = xpEl && (xpEl.getAttribute("title") || "").match(/XP total:\s*(\d[\d.]*)/i);
      if (xpTotal) trainer.trainerXp = parseExactOrCompactInt(xpTotal[1]);
    } else {
      // Fallback por texto ("Treinador · Nv. 159"), sem deduzir VIP nem XP.
      var trMatch = headSample.match(/Treinador\s*[·•:\-]\s*(?:Nv\.?|Lv\.?)\s*(\d{1,4})/i);
      if (trMatch) trainer.trainerLevel = parseInt(trMatch[1], 10);
    }

    // 4. Pokémon Principal no HUD (.hud-active-button / .hud-mon-name)
    var activeBtn = document.querySelector(".hud-active-button");
    // Na guerra de guildas o HUD mostra a equipe da guerra, não o time da conta.
    if (activeBtn && activeBtn.getAttribute("data-act") !== "guildWar") {
      var nameRow = activeBtn.querySelector(".hud-mon-name");
      var aria = activeBtn.getAttribute("aria-label") || "";
      var species = "";
      var level = null;
      var isShiny = Boolean(
        nameRow && nameRow.querySelector(":scope > span:first-child > span.red")
      );

      if (nameRow) {
        var spans = nameRow.querySelectorAll(":scope > span");
        if (spans.length >= 1) {
          species = cleanSpeciesText(spans[0].textContent || "");
        }
        if (spans.length >= 2) {
          var lvM = (spans[1].textContent || "").match(/(\d{1,4})/);
          if (lvM) level = parseInt(lvM[1], 10);
        }
      }
      if ((!species || !level) && aria) {
        var ariaM = aria.match(/de\s+([^,]+),\s*n[ií]vel\s+(\d{1,4})/i);
        if (ariaM) {
          if (!species) species = cleanSpeciesText(ariaM[1]);
          if (!level) level = parseInt(ariaM[2], 10);
        }
      }
      if (species && level) {
        var activeMoves = readActiveHudMoves();
        activeMon = {
          species: species,
          dex: readSpriteDex(activeBtn),
          level: level,
          isShiny: isShiny,
          moves: activeMoves,
          slot: 1,
          storage: "party"
        };
      }
    }

    return { trainer: trainer, activeMon: activeMon, headSample: headSample };
  }

  // Demais Pokémon do time, sempre visíveis no HUD (button.hud-party-slot[data-uid]).
  function readHudBench() {
    var slots = document.querySelectorAll(".hud-party-slot[data-uid]");
    var bench = [];
    for (var i = 0; i < slots.length; i++) {
      var el = slots[i];
      var species = cleanSpeciesText(textOf(el, ".hud-party-name"));
      // Desmaiado não mostra .lv; o title sempre traz "NOME · Nv. 52 · HP".
      var lvM = textOf(el, ".lv").match(/(\d{1,4})/) || (el.getAttribute("title") || "").match(/Nv\.?\s*(\d{1,4})/i);
      // Leitura incompleta: quem chama não pode tratar como o time todo.
      if (!species || !lvM) return null;
      bench.push({
        uid: el.getAttribute("data-uid"),
        species: species,
        dex: readSpriteDex(el),
        level: parseInt(lvM[1], 10),
        isShiny: Boolean(el.querySelector(".hud-slot-shiny:not(.hud-slot-crystal)")),
        storage: "party",
        slot: i + 2
      });
    }
    return bench;
  }

  function readVisiblePcAndPartyCards() {
    // data-pc só existe nos Pokémon da conta; telas de troca usam o mesmo card para os de terceiros.
    var cards = document.querySelectorAll("button.t5-mon.pcx[data-pc]");
    if (!cards || !cards.length) {
      return null;
    }
    var party = [];
    var pc = [];

    for (var i = 0; i < cards.length; i++) {
      var el = cards[i];
      var text = el.innerText || el.textContent || "";
      var aria = el.getAttribute("aria-label") || "";
      var full = (aria + " " + text).replace(/\s+/g, " ").trim();

      // A caixa marca data-box="1". A .t5-tag não serve: é "Líder", "Repetido" ou "Desmaiado".
      var isTeam = !el.hasAttribute("data-box");
      // No pokeAFK, cards .t5-mon.pcx aplicam a classe CSS "shiny" apenas para shinies reais;
      // o caractere "★" também aparece em Favorito (.fav) e Star Sign (.star-sign-mark),
      // portanto NÃO deve ser usado como heurística de shiny.
      var isShiny = el.classList.contains("shiny");

      // Nível
      var lvM = full.match(/(?:Nv\.?|Lv\.?|N[ií]vel)\s*(\d{1,4})/i);
      var level = lvM ? parseInt(lvM[1], 10) : null;

      // Nome da espécie (primeiro texto forte/título dentro do card ou início do aria-label)
      var nameEl = el.querySelector(".pcx-name, .t5-name, strong, b");
      var species = nameEl ? cleanSpeciesText(nameEl.textContent || "") : "";
      if (!species && aria) {
        var spAria = aria.split(/[,·\-]/)[0];
        species = cleanSpeciesText(spAria);
      }
      if (!species) {
        var firstLine = (text.split(/\n/)[0] || "").trim();
        species = cleanSpeciesText(firstLine);
      }
      if (!species || !level) continue;

      // IV% (.pcx-iv b)
      var ivPct = null;
      var ivBold = el.querySelector(".pcx-iv b");
      if (ivBold) {
        var ivM = (ivBold.textContent || "").match(/([\d.,]+)\s*%/);
        if (ivM) ivPct = parseFloat(ivM[1].replace(",", "."));
      }

      // 6 IVs individuais (.pcx-ivs .pcx-ivc b)
      var ivCells = el.querySelectorAll(".pcx-ivs .pcx-ivc b");
      var ivs = null;
      if (ivCells && ivCells.length >= 6) {
        ivs = [];
        for (var j = 0; j < 6; j++) {
          var v = parseInt((ivCells[j].textContent || "").trim(), 10);
          ivs.push(isNaN(v) ? 15 : v);
        }
      }

      // Natureza (.pcx-nat)
      var natEl = el.querySelector(".pcx-nat");
      var nature = natEl ? (natEl.textContent || "").trim() : null;
      if (nature === "") nature = null;

      var mon = {
        uid: el.getAttribute("data-pc") || null,
        species: species,
        dex: readSpriteDex(el),
        level: level,
        ivPct: ivPct,
        ivs: ivs,
        nature: nature,
        isShiny: isShiny,
        storage: isTeam ? "party" : "pc"
      };
      if (isTeam) {
        mon.slot = party.length + 1;
        party.push(mon);
      } else {
        mon.slot = pc.length + 1;
        pc.push(mon);
      }
    }

    if (!party.length && !pc.length) return null;
    // Só é a caixa inteira quando os cards visíveis batem com o total (sem filtro nem página).
    var total = parseExactOrCompactInt(textOf(document, "[data-pc-zone='box'] .t5-count"));
    return { party: party, pc: pc, pcComplete: total !== null && total === pc.length };
  }

  // O resumo "Enquanto você estava fora" (.aw-pane) usa a mesma classe do Analisador.
  var ANALYZER_PANE = ".ha-pane:not(.aw-pane)";

  function titleOf(root, selector) {
    var el = root.querySelector(selector);
    return el ? el.getAttribute("title") || "" : "";
  }

  function signedNumber(text) {
    var value = parsePtNumber(text);
    return value !== null && /[-\u2212]/.test(text) ? -value : value;
  }

  function readAnalyzerSession() {
    var pane = document.querySelector(ANALYZER_PANE);
    if (!pane || pane.hidden || !pane.querySelector(".ha-overview")) return null;
    var shiny = titleOf(pane, ".ha-shiny").match(/([\d.]+)\s+vistos?\s*·\s*([\d.]+)?/);
    return {
      elapsed: textOf(pane, "[data-ha-clock]") || null,
      net: signedNumber(titleOf(pane, ".ha-profit-main strong")),
      netPerHour: signedNumber(titleOf(pane, ".ha-profit-rate")),
      trainerXp: parsePtNumber(titleOf(pane, "[data-ha-xp='trainer'] .ha-xp-main strong")),
      trainerXpPerHour: parsePtNumber(textOf(pane, "[data-ha-xp='trainer'] .ha-xp-rate b")),
      monXp: parsePtNumber(titleOf(pane, "[data-ha-xp='mon'] .ha-xp-main strong")),
      monXpPerHour: parsePtNumber(textOf(pane, "[data-ha-xp='mon'] .ha-xp-rate b")),
      kills: parsePtNumber(titleOf(pane, ".ha-kills")),
      catches: parsePtNumber(titleOf(pane, ".ha-catches")),
      shiniesSeen: shiny ? parsePtNumber(shiny[1]) : null,
      shiniesCaught: shiny && shiny[2] ? parsePtNumber(shiny[2]) : null
    };
  }

  // Leitura do Monitor de caçadas: só o que está na tela, sem tocar no jogo.
  function readMonitor() {
    var hud = document.querySelector(".hud.world-hud");
    var lost = document.querySelector(".sess-win[data-kind]");
    var hunt = document.querySelector(".hud-quick .hud-act.hunt");
    if (hunt && hunt.hidden) hunt = null;
    var canReturn = Boolean(hunt && hunt.classList.contains("back"));
    var session = readAnalyzerSession();
    var place = session ? textOf(document.querySelector(ANALYZER_PANE), ".ha-where") : "";
    if (canReturn) place = (hunt.title || "").replace(/^Voltar para\s+/i, "") || place;

    var lead = null;
    var active = document.querySelector(".hud-active-button");
    if (active && active.getAttribute("data-act") !== "guildWar") {
      var spans = active.querySelectorAll(".hud-mon-name > span");
      var name = spans.length ? (spans[0].textContent || "").replace(/[★☆]/g, "").trim() : "";
      var level = spans.length > 1 ? (spans[1].textContent || "").match(/\d{1,4}/) : null;
      var xp = active.querySelector(".hud-xp-line");
      var max = xp ? Number(xp.getAttribute("aria-valuemax")) : 0;
      if (name) {
        lead = {
          name: name,
          level: level ? parseInt(level[0], 10) : null,
          shiny: Boolean(active.querySelector(".hud-mon-name > span:first-child > span.red")),
          xpPercent: max > 0 ? (Number(xp.getAttribute("aria-valuenow")) / max) * 100 : null
        };
      }
    }
    return {
      inGame: Boolean(hud),
      disconnected: lost ? lost.getAttribute("data-kind") : null,
      hunting: hunt ? hunt.classList.contains("on") : null,
      canReturn: canReturn,
      place: place || null,
      fainted: document.querySelectorAll(".hud-party-slot.fainted[data-uid]").length,
      lead: lead,
      session: session
    };
  }

  var lastMonitorDigest = "";
  var lastMonitorAt = 0;
  // Roda também com a aba oculta: o monitor existe para as contas que não estão à vista. Repete a
  // leitura igual a cada 30 s para o app saber que a conta continua respondendo.
  function reportMonitor() {
    try {
      var digest = JSON.stringify(readMonitor());
      var now = Date.now();
      if (digest === lastMonitorDigest && now - lastMonitorAt < 30000) return;
      lastMonitorDigest = digest;
      lastMonitorAt = now;
      postToNative({
        transport: "dom",
        url: window.location.href,
        event: "monitor",
        payload: digest,
        capturedAt: Math.floor(now / 1000)
      });
    } catch (_err) {}
  }

  function readAnalyzerPane() {
    var pane = document.querySelector(ANALYZER_PANE);
    // Fechado, o painel continua no DOM com os números da última abertura.
    if (!pane || pane.hidden) return null;
    if (!pane.querySelector(".ha-state.on")) return null;
    var huntName = textOf(pane, ".ha-where");
    if (!huntName) return null;

    var hunt = { huntName: huntName };
    var xph = parsePtNumber(textOf(pane, "[data-ha-xp='trainer'] .ha-xp-rate b"));
    if (xph !== null) hunt.xpPerHour = xph;
    var kph = parsePtNumber(textOf(pane, ".ha-kills small"));
    if (kph !== null) hunt.killsPerHour = kph;
    return hunt;
  }

  function readVisibleMarketOffers() {
    // Só cards de anúncio: .mk-lp-cmp é a caixa de média da espécie, não uma oferta.
    var offers = document.querySelectorAll("article.mk-offer.mk-oc[data-lid]");
    var listings = [];
    for (var i = 0; i < offers.length; i++) {
      var el = offers[i];
      var species = cleanSpeciesText(textOf(el, ".mk-oc-name .lab-mon-name > span") || textOf(el, ".mk-oc-name"));
      if (!species) continue;

      var prices = el.querySelector(".mk-offer-prices");
      var coin = prices && prices.querySelector(".mk-coin-n");
      var gem = prices && prices.querySelector(".mk-gem-n");
      var pricePd = coin ? parseExactOrCompactInt(coin.getAttribute("title") || coin.textContent) : null;
      var priceGems = gem ? parseExactOrCompactInt(gem.getAttribute("title") || gem.textContent) : null;
      if (!pricePd && !priceGems) continue;

      var lvM = textOf(el, ".mk-lv").match(/(\d{1,4})/);
      var ivM = textOf(el, ".mk-oc-iv small").match(/(\d{1,3}(?:[.,]\d+)?)/);

      listings.push({
        id: el.getAttribute("data-lid"),
        species: species,
        dex: readSpriteDex(el),
        level: lvM ? parseInt(lvM[1], 10) : null,
        ivPct: ivM ? parseFloat(ivM[1].replace(",", ".")) : null,
        isShiny: el.classList.contains("shiny"),
        pricePokedollars: pricePd,
        priceGems: priceGems,
        seller: textOf(el, ".mk-seller") || null
      });
    }
    return listings;
  }

  function inspectDomPassively(forceSend) {
    try {
      var hud = readHudTrainerAndActive();
      var currencies = readHudCurrencies(hud.headSample || "");
      var bagItems = readVisibleBagItems();
      var pcParty = readVisiblePcAndPartyCards();
      var analyzer = readAnalyzerPane();

      var payload = {
        url: window.location ? window.location.href : "",
        title: document.title || ""
      };

      if (hud.trainer.trainerName) payload.trainerName = hud.trainer.trainerName;
      if (hud.trainer.trainerLevel) payload.trainerLevel = hud.trainer.trainerLevel;
      if (hud.trainer.trainerXp) payload.trainerXp = hud.trainer.trainerXp;
      if (typeof hud.trainer.vip === "boolean") payload.vip = hud.trainer.vip;

      if (
        currencies.moneyPokedollars !== null ||
        currencies.gems !== null ||
        currencies.diamonds !== null ||
        bagItems.length > 0
      ) {
        var bagPayload = {};
        if (currencies.moneyPokedollars !== null) bagPayload.moneyPokedollars = currencies.moneyPokedollars;
        if (currencies.gems !== null) bagPayload.gems = currencies.gems;
        if (currencies.diamonds !== null) bagPayload.diamonds = currencies.diamonds;
        if (bagItems.length > 0) bagPayload.items = bagItems;
        payload.bag = bagPayload;
      }

      if (pcParty && pcParty.party.length) {
        payload.party = pcParty.party;
        payload.partyComplete = true;
        // Os cards não trazem golpes; o HUD traz os do Pokémon principal, que é o líder.
        var lead = pcParty.party[0];
        if (hud.activeMon && hud.activeMon.species === lead.species && hud.activeMon.level === lead.level) {
          lead.moves = hud.activeMon.moves;
        }
      } else if (hud.activeMon) {
        var bench = readHudBench();
        payload.party = [hud.activeMon].concat(bench || []);
        payload.partyComplete = bench !== null && Boolean(document.querySelector(".hud-party"));
      }
      if (pcParty && (pcParty.pc.length || pcParty.pcComplete)) {
        payload.pc = pcParty.pc;
        payload.pcComplete = pcParty.pcComplete;
      }
      if (analyzer) {
        payload.currentHunt = analyzer;
      }

      var hasData =
        Boolean(payload.trainerName) ||
        Boolean(payload.trainerLevel) ||
        Boolean(payload.bag) ||
        Boolean(payload.party) ||
        Boolean(payload.pc) ||
        Boolean(payload.currentHunt);

      if (hasData || forceSend || diagnosticEnabled) {
        var serialized = JSON.stringify(payload);
        if (forceSend || serialized !== lastStateDigest) {
          lastStateDigest = serialized;
          postToNative({
            transport: "dom",
            url: payload.url,
            event: "dom_inspect",
            payload: serialized,
            capturedAt: Math.floor(Date.now() / 1000)
          });
        }
      }

      var listings = readVisibleMarketOffers();
      if (listings.length) {
        var marketJson = JSON.stringify({ listings: listings });
        if (forceSend || marketJson !== lastMarketDigest) {
          lastMarketDigest = marketJson;
          postToNative({
            transport: "dom",
            url: payload.url,
            event: "market_dom",
            payload: marketJson,
            capturedAt: Math.floor(Date.now() / 1000)
          });
        }
      }
    } catch (_domErr) {}
  }

  // Observador passivo de DOM (API padrão read-only, debounce de 250ms) para capturar
  // instantaneamente assim que o jogador abre Bolsa, PC/Equipe, Auto-caça, Analisador ou Mercado.
  var mutationTimer = null;
  function schedulePassiveScan() {
    if (mutationTimer !== null) return;
    mutationTimer = setTimeout(function () {
      mutationTimer = null;
      inspectDomPassively(false);
    }, 250);
  }

  function startDomObserver() {
    try {
      if (typeof MutationObserver !== "function" || !document.body) return;
      var mo = new MutationObserver(function (mutations) {
        for (var i = 0; i < mutations.length; i++) {
          var m = mutations[i];
          if (m.addedNodes && m.addedNodes.length > 0) {
            schedulePassiveScan();
            return;
          }
        }
      });
      mo.observe(document.body, { childList: true, subtree: true });
    } catch (_moErr) {}
  }

  // Varredura passiva leve a cada 4 segundos enquanto a aba estiver visível (só envia se mudar).
  setInterval(function () {
    if (document.visibilityState === "hidden") return;
    inspectDomPassively(false);
  }, 4000);

  setInterval(reportMonitor, 5000);

  if (document.readyState === "complete") {
    startDomObserver();
    setTimeout(function () { inspectDomPassively(true); }, 1200);
  } else {
    window.addEventListener("load", function () {
      startDomObserver();
      setTimeout(function () { inspectDomPassively(true); }, 1500);
    });
  }

  window.__idleHubPokeAfkSetDiagnostic = function (enabled) {
    diagnosticEnabled = Boolean(enabled);
    if (diagnosticEnabled) {
      inspectDomPassively(true);
    }
  };

  window.__idleHubPokeAfkInspectNow = function () {
    inspectDomPassively(true);
  };
})();
