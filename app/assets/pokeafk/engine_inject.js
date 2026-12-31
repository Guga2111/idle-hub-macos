(function () {
  "use strict";

  var ENGINE_HANDLER = "idleHubPokeAfkEngine";
  var running = false;
  // Um patch completo por página basta: load, timers e o didFinish nativo chamam todos.
  var delivered = false;

  function postResult(payload) {
    try {
      var handlers = window.webkit && window.webkit.messageHandlers;
      if (handlers && handlers[ENGINE_HANDLER]) {
        handlers[ENGINE_HANDLER].postMessage(JSON.stringify(payload));
      }
    } catch (_err) {}
  }

  function detectEntryScriptUrl() {
    try {
      var scripts = document.querySelectorAll("script[src], link[rel='modulepreload'][href]");
      for (var i = 0; i < scripts.length; i++) {
        var raw = scripts[i].getAttribute("src") || scripts[i].getAttribute("href") || "";
        if (/\/assets\/main[.-][a-zA-Z0-9_-]{6,}\.js/.test(raw)) {
          return new URL(raw, window.location.origin).href;
        }
      }
    } catch (_err) {}
    return null;
  }

  function extractVersionTag(url) {
    if (!url) return null;
    var m = String(url).match(/main[.-]([a-zA-Z0-9_-]{6,})\.js/);
    return m && m[1] ? "pokeafk-" + m[1].slice(0, 12) : null;
  }

  function findImportByPrefix(source, prefix, baseUrl) {
    var re = new RegExp('["\'](\\.\\/' + prefix + '[.-][A-Za-z0-9_-]+\\.js)["\']');
    var m = source.match(re);
    if (!m || !m[1]) return null;
    return new URL(m[1], baseUrl).href;
  }

  function findAllMainImports(source, entryUrl) {
    var out = [];
    var re = /["'](\.\/main[.-][A-Za-z0-9_-]+\.js)["']/g;
    var m;
    while ((m = re.exec(source)) !== null) {
      var u = new URL(m[1], entryUrl).href;
      if (u !== entryUrl && out.indexOf(u) === -1) out.push(u);
    }
    return out;
  }

  function findExport(mod, predicate) {
    if (!mod || typeof mod !== "object") return null;
    var keys = Object.keys(mod);
    for (var i = 0; i < keys.length; i++) {
      var val = mod[keys[i]];
      try {
        if (predicate(val, keys[i])) return val;
      } catch (_err) {}
    }
    return null;
  }

  function inferMoveCategory(move) {
    if (!move) return "physical";
    var split = String(move.split || move.category || "").toLowerCase();
    if (split === "special" || split === "sp") return "special";
    if (split === "physical" || split === "ph") return "physical";
    // Gen 1-3 fallback by type if split absent
    var t = String(move.type || "").toLowerCase();
    var specialTypes = {
      fire: 1, water: 1, grass: 1, electric: 1, psychic: 1,
      ice: 1, dragon: 1, dark: 1, fairy: 1, crystal: 1
    };
    return specialTypes[t] ? "special" : "physical";
  }

  function runLiveSimulation(api, spec, hunt) {
    var AREA_SHAPES = { cone: 1, circle: 1, area: 1, beam: 1 };
    var BLOWS = {
      EFFECT_MULTI_HIT: 3,
      EFFECT_DOUBLE_HIT: 2,
      EFFECT_TWINEEDLE: 2,
      EFFECT_TRIPLE_KICK: 3
    };
    var B0 = {
      setupS: 1.4,
      perTtk: 1.2,
      floorS: 1.8,
      floorPackS: 2.6,
      areaTargets: 0.65,
      mob: [1, 1, 1.35, 3, 4.4, 5.6, 5.2]
    };

    function moveShape(moveId) {
      if (api.combatMovesMap && api.combatMovesMap[String(moveId)]) {
        return api.combatMovesMap[String(moveId)];
      }
      if (api.moveShapeFn) {
        try { return api.moveShapeFn(moveId); } catch (_e) {}
      }
      return null;
    }

    function dps(att, def, moveIds, opt) {
      var gcd = api.gcdFn(att.stats.spe, att.lv);
      var list = [];
      for (var i = 0; i < moveIds.length; i++) {
        var m = api.movesMap[String(moveIds[i])];
        if (!m || !(m.power > 0)) continue;
        var sh = moveShape(m.id);
        if (opt.area && !(sh && AREA_SHAPES[sh.shape])) continue;
        var rawDmg = api.calcDamageFn(m, att, def, {
          rand: 92.5,
          pack: opt.pack,
          targets: opt.area ? 2 : 1
        });
        var acc = api.accFn ? api.accFn(m, sh) : 1;
        var crit = api.critFn ? api.critFn(m) : 0.0625;
        var blows = opt.blows ? (BLOWS[m.effect] || 1) : 1;
        var cd = api.cdFn(m.id, gcd);
        list.push({ d: rawDmg * acc * (1 + crit) * blows, cd: cd });
      }
      list.sort(function (a, b) { return b.d - a.d; });
      var rem = 1 / gcd;
      var total = 0;
      for (var j = 0; j < list.length; j++) {
        var use = Math.min(rem, 1 / list[j].cd);
        total += use * list[j].d;
        rem -= use;
        if (rem <= 0) break;
      }
      return total * 1000;
    }

    var sp = api.speciesMap[String(spec.dex)];
    if (!sp) return null;
    var pStats = api.calcStatsFn(sp, spec.lv, spec.ivs, spec.nature || 0, !!spec.shiny);
    var player = { lv: spec.lv, types: sp.types, stats: pStats };
    var n = api.packSizeFn ? api.packSizeFn(hunt.recLv) : Math.max(1, Math.min(6, Math.ceil((hunt.recLv - 5) / 10)));
    var c = 1 + B0.areaTargets * (Math.min(n, 6) - 1);
    var esp = api.speciesMap[String(hunt.enemyDex)];
    if (!esp) return null;
    var elv = api.regionScaleFn ? api.regionScaleFn(hunt.region, hunt.enemyLv) : hunt.enemyLv;
    var estats = api.calcStatsFn(esp, elv, [15, 15, 15, 15, 15, 15], 0, false);
    if (hunt.bulk && hunt.bulk !== 1) {
      estats.hp = Math.max(1, Math.round(estats.hp * hunt.bulk));
      estats.def = Math.max(1, Math.round(estats.def * hunt.bulk));
      estats.spd = Math.max(1, Math.round(estats.spd * hunt.bulk));
    }
    var enemy = { lv: elv, types: esp.types, stats: estats };
    var R = dps(player, enemy, spec.moves, { blows: true });
    var E = n > 1 ? dps(player, enemy, spec.moves, { blows: true, area: true }) * c : 0;
    var O = Math.max(R, E);
    var h = O > 0 ? enemy.stats.hp / O : Infinity;
    var eMoves = [];
    if (Array.isArray(esp.learnset)) {
      for (var k = 0; k < esp.learnset.length; k++) {
        if (esp.learnset[k][0] <= elv) eMoves.push(esp.learnset[k][1]);
      }
      eMoves = eMoves.slice(-4);
    }
    var packMult = api.packDmgFn ? api.packDmgFn(n) : 1 / Math.max(1, n);
    var u = dps(enemy, player, eMoves, { pack: packMult });
    var packFrom = (api.combatConfig && api.combatConfig.combat && api.combatConfig.combat.packSpawn && api.combatConfig.combat.packSpawn.from) || 4;
    var floorS = n >= packFrom ? B0.floorPackS : B0.floorS;
    var p = isFinite(h) ? Math.max(floorS, B0.setupS + B0.perTtk * h) : Infinity;
    var killsHour = isFinite(p) && p > 0 ? 3600 / p : 0;
    var hurtPct = isFinite(p) && pStats.hp > 0 ? (B0.mob[Math.min(n, 6)] * u * p / pStats.hp) * 100 : 100;
    var xpKill = api.koExpFn
      ? Math.max(1, Math.round(api.koExpFn(esp, hunt.enemyLv, hunt.region) * (hunt.xpMult || 1)))
      : 0;
    return {
      stats: [pStats.hp, pStats.atk, pStats.def, pStats.spa, pStats.spd, pStats.spe],
      killsHour: Math.round(killsHour * 10) / 10,
      hurtPct: Math.round(hurtPct * 10) / 10,
      xpKill: xpKill
    };
  }

  var LIVE_AREA_SHAPES = { cone: 1, circle: 1, area: 1, beam: 1 };
  var LIVE_BLOWS = {
    EFFECT_MULTI_HIT: 3,
    EFFECT_DOUBLE_HIT: 2,
    EFFECT_TWINEEDLE: 2,
    EFFECT_TRIPLE_KICK: 3
  };
  var LIVE_HIGH_CRIT = {
    EFFECT_HIGH_CRITICAL: 1,
    EFFECT_RAZOR_WIND: 1,
    EFFECT_SKY_ATTACK: 1,
    EFFECT_BLAZE_KICK: 1,
    EFFECT_POISON_TAIL: 1
  };

  function extractLiveMovesPatch(movesMap, combatMovesMap) {
    var out = [];
    if (!movesMap) return out;
    var keys = Object.keys(movesMap);
    for (var i = 0; i < keys.length; i++) {
      var mid = keys[i];
      var mv = movesMap[mid];
      if (!mv || (!mv.name && !mv.key)) continue;
      var cm = combatMovesMap && combatMovesMap[String(mid)];
      var cd = cm && typeof cm.cd === "number" ? cm.cd : 1.5;
      var isAoe = !!(cm && LIVE_AREA_SHAPES[cm.shape]);
      var dodge = !!(cm && cm.dodge);
      out.push({
        name: String(mv.name || mv.key),
        move_type: String(mv.type || "normal").toLowerCase(),
        power: Math.round(mv.power || 0),
        category: inferMoveCategory(mv),
        cooldown_secs: Math.round(cd * 100) / 100,
        is_aoe: isAoe,
        accuracy: typeof mv.accuracy === "number" ? mv.accuracy : 100,
        dodge: dodge,
        high_crit: !!LIVE_HIGH_CRIT[mv.effect],
        multi_hit: LIVE_BLOWS[mv.effect] || 1
      });
    }
    return out;
  }

  function extractLiveSpeciesPatch(speciesMap, movesMap, combatMovesMap) {
    var out = [];
    var keys = Object.keys(speciesMap);
    for (var i = 0; i < keys.length; i++) {
      var sp = speciesMap[keys[i]];
      if (!sp || !sp.id || !sp.name || !sp.base) continue;
      if (sp.id < 1 || sp.id > 493) continue;
      var types = Array.isArray(sp.types) ? sp.types : ["normal"];
      var earliestLv = {};
      var learn = Array.isArray(sp.learnset) ? sp.learnset : [];
      for (var j = 0; j < learn.length; j++) {
        var mlv = Array.isArray(learn[j]) ? (learn[j][0] || 1) : 1;
        var mid = Array.isArray(learn[j]) ? learn[j][1] : learn[j];
        var mv = movesMap && movesMap[String(mid)];
        if (!mv || !(mv.power > 1)) continue;
        if (earliestLv[mid] === undefined || mlv < earliestLv[mid]) {
          earliestLv[mid] = mlv;
        }
      }
      var collected = [];
      var moveIds = Object.keys(earliestLv);
      for (var k = 0; k < moveIds.length; k++) {
        var idStr = moveIds[k];
        var mvDef = movesMap && movesMap[idStr];
        if (!mvDef || !(mvDef.power > 1)) continue;
        var cm = combatMovesMap && combatMovesMap[idStr];
        var cd = cm && typeof cm.cd === "number" ? cm.cd : 1.5;
        var isAoe = !!(cm && LIVE_AREA_SHAPES[cm.shape]);
        var dodge = !!(cm && cm.dodge);
        collected.push({
          name: String(mvDef.name || mvDef.key || "Move"),
          move_type: String(mvDef.type || types[0] || "normal").toLowerCase(),
          power: Math.round(mvDef.power),
          category: inferMoveCategory(mvDef),
          cooldown_secs: Math.round(cd * 100) / 100,
          is_aoe: isAoe,
          accuracy: typeof mvDef.accuracy === "number" ? mvDef.accuracy : 100,
          dodge: dodge,
          high_crit: !!LIVE_HIGH_CRIT[mvDef.effect],
          multi_hit: LIVE_BLOWS[mvDef.effect] || 1,
          learn_level: earliestLv[idStr]
        });
      }
      collected.sort(function (a, b) {
        var sa = a.power * (a.is_aoe ? 1.35 : 1) / Math.max(0.7, a.cooldown_secs);
        var sb = b.power * (b.is_aoe ? 1.35 : 1) / Math.max(0.7, b.cooldown_secs);
        return sb - sa;
      });
      var isFinal = !Array.isArray(sp.evolutions) || sp.evolutions.length === 0;
      out.push({
        dex_id: sp.id,
        name: String(sp.name),
        primary: String(types[0] || "normal").toLowerCase(),
        secondary: types[1] ? String(types[1]).toLowerCase() : null,
        hp: sp.base.hp || 50,
        atk: sp.base.atk || 50,
        def: sp.base.def || 50,
        spa: sp.base.spa || 50,
        spd: sp.base.spd || 50,
        spe: sp.base.spe || 50,
        exp_yield: sp.expYield || 64,
        growth_rate: sp.growthRate || "medium_fast",
        is_fully_evolved: isFinal,
        moves: collected
      });
    }
    return out;
  }

  function extractLiveHuntsPatch(atlasObj, speciesMap, combatConfig, styleMod) {
    if (!atlasObj || !Array.isArray(atlasObj.hunts)) return { regions: [], hunts: [] };
    var regionNames = {};
    var regionsOut = [];
    if (Array.isArray(atlasObj.regions)) {
      for (var ri = 0; ri < atlasObj.regions.length; ri++) {
        var reg = atlasObj.regions[ri];
        if (!reg || !reg.id || reg.id === "castelo") continue;
        regionNames[reg.id] = reg.name || reg.id;
        regionsOut.push({ id: String(reg.id), name: String(reg.name || reg.id) });
      }
    }
    var outlandTune = (combatConfig && combatConfig.outland && combatConfig.outland.tune) || {};
    var johtoOverrides = findExport(styleMod, function (v) {
      return v && typeof v === "object" && !Array.isArray(v) && v["johto-magcargo"] && typeof v["johto-magcargo"].bulk === "number";
    }) || {};
    var bulkOverrides = findExport(styleMod, function (v) {
      return v && typeof v === "object" && !Array.isArray(v) && typeof v["kanto-gengar"] === "number";
    }) || {};

    var huntsOut = [];
    for (var i = 0; i < atlasObj.hunts.length; i++) {
      var h = atlasObj.hunts[i];
      if (!h || !h.id || !h.name || !Array.isArray(h.slots) || h.slots.length === 0) continue;
      var regionId = String(h.region || "kanto");
      if (regionId === "castelo") continue;
      var regionName = regionNames[regionId] || regionId;
      var mainDex = h.main || (h.slots[0] && h.slots[0].dex) || 1;
      var mainSp = speciesMap && speciesMap[String(mainDex)];
      var mainTypes = (mainSp && Array.isArray(mainSp.types) && mainSp.types.length > 0)
        ? mainSp.types
        : (Array.isArray(h.types) && h.types.length > 0 ? h.types : ["normal"]);
      var minLv = Array.isArray(h.levels) && h.levels[0] ? h.levels[0] : (h.recLv || 1);
      var maxLv = Array.isArray(h.levels) && h.levels[1] ? h.levels[1] : minLv;
      var tableKey = h.table || "land";
      var filteredSlots = h.slots.filter(function (s) { return !s.on || s.on === tableKey; });
      if (filteredSlots.length === 0) filteredSlots = h.slots;
      var slotsOut = [];
      for (var j = 0; j < filteredSlots.length; j++) {
        var sl = filteredSlots[j];
        if (!sl || !sl.dex) continue;
        var sp = speciesMap && speciesMap[String(sl.dex)];
        var spTypes = (sp && Array.isArray(sp.types) && sp.types.length > 0) ? sp.types : mainTypes;
        var sMin = Array.isArray(sl.lv) && sl.lv[0] ? sl.lv[0] : minLv;
        var sMax = Array.isArray(sl.lv) && sl.lv[1] ? sl.lv[1] : maxLv;
        slotsOut.push({
          dex: sl.dex,
          min_lv: sMin,
          max_lv: sMax,
          w: typeof sl.w === "number" && sl.w > 0 ? sl.w : 100,
          exp_yield: (sp && sp.expYield) || 64,
          hp: (sp && sp.base && sp.base.hp) || 50,
          atk: (sp && sp.base && sp.base.atk) || 50,
          def: (sp && sp.base && sp.base.def) || 50,
          spa: (sp && sp.base && sp.base.spa) || 50,
          spd: (sp && sp.base && sp.base.spd) || 50,
          spe: (sp && sp.base && sp.base.spe) || 50,
          primary: String(spTypes[0] || "normal").toLowerCase(),
          secondary: spTypes[1] ? String(spTypes[1]).toLowerCase() : null
        });
      }
      if (slotsOut.length === 0) continue;
      var jOv = johtoOverrides[h.id];
      var oTune = outlandTune[h.id];
      var bulkMult = (jOv && typeof jOv.bulk === "number")
        ? jOv.bulk
        : (typeof bulkOverrides[h.id] === "number"
          ? bulkOverrides[h.id]
          : (oTune && typeof oTune.bulk === "number" ? oTune.bulk : 1.0));
      var xpMult = (jOv && typeof jOv.xp === "number") ? jOv.xp : 1.0;
      var dmgMult = (oTune && typeof oTune.dmg === "number") ? oTune.dmg : 1.0;
      var badgesReq = typeof h.badge === "number" ? h.badge : (typeof h.badges === "number" ? h.badges : 0);
      var trainerReq = (h.req && typeof h.req.level === "number")
        ? h.req.level
        : (typeof h.trainerLv === "number" ? h.trainerLv : 0);
      huntsOut.push({
        id: String(h.id),
        name: String(h.name),
        region_id: regionId,
        region: String(regionName),
        main_dex: mainDex,
        enemy_species: String((mainSp && mainSp.name) || h.name.split(" · ")[0] || "Pokémon"),
        enemy_primary: String(mainTypes[0] || "normal").toLowerCase(),
        enemy_secondary: mainTypes[1] ? String(mainTypes[1]).toLowerCase() : null,
        min_lv: minLv,
        max_lv: maxLv,
        rec_lv: h.recLv || Math.round((minLv + maxLv) / 2),
        trainer_level_req: trainerReq,
        badges_req: badgesReq,
        mode: h.fish ? "fish" : (h.mode ? String(h.mode) : null),
        rod: h.rod ? String(h.rod) : null,
        bulk_mult: bulkMult,
        xp_mult: xpMult,
        dmg_mult: dmgMult,
        slots: slotsOut
      });
    }
    return { regions: regionsOut, hunts: huntsOut };
  }

  async function runLiveProbe() {
    if (running || delivered) return;
    running = true;

    var entryUrl = detectEntryScriptUrl();
    var version = extractVersionTag(entryUrl);
    var hooksFound = [];
    var payload = {
      event: "engine_probe_result",
      online: true,
      url: String(window.location && window.location.href ? window.location.href : ""),
      title: String(document.title || ""),
      game_version: version,
      hooks_found: hooksFound,
      reported_kills_per_hour: null,
      checked_at: Math.floor(Date.now() / 1000)
    };

    try {
      if (!entryUrl) {
        postResult(payload);
        running = false;
        return;
      }
      hooksFound.push("pokeafk_entry_bundle");

      var entrySrc = await (await fetch(entryUrl, { credentials: "omit" })).text();
      var mainUrl = entryUrl;
      var mainSrc = entrySrc;
      var rosterUrl = findImportByPrefix(mainSrc, "roster", mainUrl);
      var styleUrl = findImportByPrefix(mainSrc, "selectStyle", mainUrl);
      var socialUrl = findImportByPrefix(mainSrc, "socialLinks", mainUrl);

      if (!rosterUrl || !styleUrl) {
        var extraMains = findAllMainImports(entrySrc, entryUrl);
        for (var mi = 0; mi < extraMains.length; mi++) {
          var candUrl = extraMains[mi];
          var candSrc = await (await fetch(candUrl, { credentials: "omit" })).text();
          var rU = findImportByPrefix(candSrc, "roster", candUrl);
          var sU = findImportByPrefix(candSrc, "selectStyle", candUrl);
          if (rU || sU) {
            mainUrl = candUrl;
            mainSrc = candSrc;
            version = extractVersionTag(mainUrl) || version;
            payload.game_version = version;
            rosterUrl = rU || rosterUrl;
            styleUrl = sU || styleUrl;
            socialUrl = findImportByPrefix(candSrc, "socialLinks", candUrl) || socialUrl;
            break;
          }
        }
      }

      var mods = await Promise.all([
        rosterUrl ? import(rosterUrl).catch(function () { return null; }) : Promise.resolve(null),
        styleUrl ? import(styleUrl).catch(function () { return null; }) : Promise.resolve(null),
        socialUrl ? import(socialUrl).catch(function () { return null; }) : Promise.resolve(null)
      ]);
      var rosterMod = mods[0];
      var styleMod = mods[1];
      var socialMod = mods[2];

      var speciesMap = findExport(rosterMod, function (v) {
        return v && typeof v === "object" && !Array.isArray(v) && Object.keys(v).length >= 400 &&
          v["1"] && v["1"].name === "Bulbasaur" && v["9"] && v["9"].base && v["9"].base.hp > 0;
      });
      var movesMap = findExport(rosterMod, function (v) {
        return v && typeof v === "object" && !Array.isArray(v) && Object.keys(v).length >= 400 &&
          v["1"] && v["1"].key === "POUND" && v["57"] && v["57"].key === "SURF";
      });
      var combatMovesMap = findExport(rosterMod, function (v) {
        return v && typeof v === "object" && !Array.isArray(v) && Object.keys(v).length >= 400 &&
          v["1"] && typeof v["1"].cd === "number" && typeof v["1"].shape === "string";
      });
      var combatConfig = findExport(socialMod, function (v) {
        return v && typeof v === "object" && v.combat && typeof v.combat.dmgScale === "number" &&
          typeof v.koExpMult === "number";
      });
      var atlasObj = findExport(socialMod, function (v) {
        return v && typeof v === "object" && !Array.isArray(v) && Array.isArray(v.hunts) &&
          v.hunts.length >= 100 && Array.isArray(v.regions);
      });

      if (speciesMap) hooksFound.push("live_species_map");
      if (movesMap) hooksFound.push("live_moves_map");
      if (combatMovesMap) hooksFound.push("live_combat_shapes");
      if (combatConfig) hooksFound.push("live_combat_config");
      if (atlasObj) hooksFound.push("live_hunts_atlas");

      var calcStatsFn = findExport(styleMod, function (v) {
        if (typeof v !== "function" || !speciesMap) return false;
        var s = v.toString();
        if (s.indexOf("shinyStats") === -1 && s.indexOf("292") === -1) return false;
        var r = v(speciesMap["9"], 133, [15, 15, 15, 15, 15, 15], 0, false);
        return r && typeof r.hp === "number" && r.hp > 300 && typeof r.spa === "number";
      });
      var calcDamageFn = findExport(styleMod, function (v) {
        if (typeof v !== "function") return false;
        var s = v.toString();
        return s.indexOf("dmgScale") !== -1 && s.indexOf("areaFactor") !== -1;
      });
      var gcdFn = findExport(styleMod, function (v) {
        if (typeof v !== "function") return false;
        var s = v.toString();
        return s.indexOf(".gcd") !== -1 && s.indexOf("Math.sqrt") !== -1;
      });
      var cdFn = findExport(styleMod, function (v) {
        if (typeof v !== "function") return false;
        var s = v.toString();
        return s.indexOf("battleCd") !== -1 && s.indexOf("1e3") !== -1;
      });
      var packSizeFn = findExport(styleMod, function (v) {
        if (typeof v !== "function") return false;
        var s = v.toString();
        return s.indexOf("Math.ceil") !== -1 && v(45) === 4 && v(60) === 6;
      });
      var regionScaleFn = findExport(styleMod, function (v) {
        if (typeof v !== "function") return false;
        var s = v.toString();
        return s.indexOf('"hoenn"') !== -1 && s.indexOf("Math.round") !== -1;
      });
      var packDmgFn = findExport(styleMod, function (v) {
        if (typeof v !== "function") return false;
        return v.toString().indexOf("packDamage") !== -1;
      });
      var accFn = findExport(styleMod, function (v) {
        if (typeof v !== "function") return false;
        return v.toString().indexOf("dodgeSoften") !== -1;
      });
      var critFn = findExport(styleMod, function (v) {
        if (typeof v !== "function") return false;
        return v.toString().indexOf("[16,8,4,3,2]") !== -1;
      });
      var koExpFn = findExport(styleMod, function (v) {
        if (typeof v !== "function") return false;
        var s = v.toString();
        return s.indexOf("koExpMult") !== -1 && s.indexOf("koExpFloor") !== -1;
      });
      var moveShapeFn = findExport(styleMod, function (v) {
        if (typeof v !== "function" || !movesMap) return false;
        var r = v(57);
        return r && typeof r === "object" && typeof r.cd === "number" && typeof r.shape === "string";
      });

      if (calcStatsFn && calcDamageFn && gcdFn && cdFn && speciesMap && movesMap) {
        hooksFound.push("live_combat_formulas");
        var api = {
          speciesMap: speciesMap,
          movesMap: movesMap,
          combatMovesMap: combatMovesMap,
          combatConfig: combatConfig,
          calcStatsFn: calcStatsFn,
          calcDamageFn: calcDamageFn,
          gcdFn: gcdFn,
          cdFn: cdFn,
          packSizeFn: packSizeFn,
          regionScaleFn: regionScaleFn,
          packDmgFn: packDmgFn,
          accFn: accFn,
          critFn: critFn,
          koExpFn: koExpFn,
          moveShapeFn: moveShapeFn
        };

        var refRes = runLiveSimulation(
          api,
          { dex: 9, lv: 133, ivs: [15, 15, 15, 15, 15, 15], nature: 0, shiny: false, moves: [57, 56, 58, 44] },
          { enemyDex: 219, enemyLv: 105, recLv: 105, region: "johto", bulk: 0.72, xpMult: 1.49 }
        );
        if (refRes && refRes.killsHour > 0) {
          payload.reported_kills_per_hour = refRes.killsHour;
          payload.live_blastoise_133_stats = refRes.stats;
          hooksFound.push("live_reference_verified");
        }

        var alaRes = runLiveSimulation(
          api,
          { dex: 65, lv: 150, ivs: [20, 20, 20, 25, 20, 25], nature: 0, shiny: false, moves: [94, 60, 351, 105] },
          { enemyDex: 68, enemyLv: 45, recLv: 45, region: "kanto", bulk: 1.0, xpMult: 1.0 }
        );
        if (alaRes && alaRes.killsHour > 0) {
          payload.live_alakazam_150_machamp = alaRes;
        }
      }

      if (combatConfig || speciesMap || atlasObj) {
        var extractedHunts = atlasObj
          ? extractLiveHuntsPatch(atlasObj, speciesMap, combatConfig, styleMod)
          : { regions: [], hunts: [] };
        var livePatch = {
          game_version: version,
          combat: combatConfig ? {
            dmg_scale: combatConfig.combat.dmgScale,
            area_factor: combatConfig.combat.areaFactor,
            gcd_base_ms: combatConfig.combat.gcd && combatConfig.combat.gcd.base ? combatConfig.combat.gcd.base : 1200,
            gcd_min_ms: combatConfig.combat.gcd && combatConfig.combat.gcd.min ? combatConfig.combat.gcd.min : 700,
            gcd_max_ms: combatConfig.combat.gcd && combatConfig.combat.gcd.max ? combatConfig.combat.gcd.max : 2000,
            pack_spawn_from: (combatConfig.combat.packSpawn && combatConfig.combat.packSpawn.from) || 4,
            ko_exp_mult: combatConfig.koExpMult,
            ko_exp_cut: combatConfig.koExpCut || {},
            ko_exp_floor: combatConfig.koExpFloor || {}
          } : null,
          species: speciesMap ? extractLiveSpeciesPatch(speciesMap, movesMap, combatMovesMap) : [],
          moves: movesMap ? extractLiveMovesPatch(movesMap, combatMovesMap) : [],
          regions: extractedHunts.regions,
          hunts: extractedHunts.hunts
        };
        payload.live_species_count = livePatch.species.length;
        payload.live_moves_count = movesMap ? Object.keys(movesMap).length : 0;
        payload.live_hunts_count = livePatch.hunts.length;
        payload.live_patch = livePatch;
      }
    } catch (err) {
      payload.probe_error = String(err && err.message ? err.message : err);
    }

    var patch = payload.live_patch;
    delivered = Boolean(patch && patch.combat && patch.species.length && patch.moves.length && patch.hunts.length);
    postResult(payload);
    running = false;
  }

  window.__idleHubRunPokeAfkEngineProbe = runLiveProbe;

  if (document.readyState === "complete") {
    setTimeout(runLiveProbe, 350);
  } else {
    window.addEventListener("load", function () {
      setTimeout(runLiveProbe, 450);
    });
    setTimeout(runLiveProbe, 2200);
  }
})();
