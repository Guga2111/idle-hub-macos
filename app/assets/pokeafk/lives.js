// Aba Lives: fila de canais parceiros, quem está ao vivo e custo dos bônus.
(function () {
  "use strict";
  var hub = window.pokeAfkHub;
  if (!hub || typeof hub.registerTab !== "function") return;
  var esc = hub.utils.escapeHtml;
  var fmt = hub.utils.formatNumber;

  function init(container) {
    container.innerHTML =
      '<div class="card">' +
      '  <div class="card-header"><div><h2>Lives parceiras</h2><p class="card-subtitle">Ordem de prioridade. Abra a live, junte os pontos do canal e resgate o bônus na loja da Twitch.</p></div>' +
      '  <button id="lives-refresh" class="btn btn-secondary btn-sm" type="button">Atualizar</button></div>' +
      '  <form id="lives-add" class="toolbar"><div class="toolbar-group" style="flex:1;">' +
      '    <input id="lives-channel" type="search" style="flex:1;" autocomplete="off" aria-label="Canal da Twitch" placeholder="Nome ou link do canal da Twitch" />' +
      '    <button class="btn btn-primary btn-sm" type="submit">Adicionar</button></div></form>' +
      '  <div id="lives-list" class="stack-list" style="margin-top:10px;"></div>' +
      '  <p id="lives-status" class="card-subtitle" aria-live="polite"></p>' +
      "</div>" +
      '<div class="card">' +
      '  <label class="checkbox-field"><input id="lives-light" type="checkbox" /><span>Modo leve: 160p e volume em 1%, sem mudo</span></label>' +
      '  <label class="checkbox-field"><input id="lives-notify" type="checkbox" /><span>Avisar quando um canal da fila entrar ao vivo</span></label>' +
      "</div>" +
      '<div class="card">' +
      '  <div class="card-header"><div><h2>Bônus e custos</h2><p class="card-subtitle">Pontos de canal da Twitch por resgate. Cada bônus guarda até 48h; vincule a Twitch no jogo antes de resgatar.</p></div></div>' +
      '  <div id="lives-rewards" class="table-wrap"></div>' +
      "</div>";
    container.dataset.initialized = "1";

    document.getElementById("lives-refresh").addEventListener("click", function () {
      hub.sendAction("live_refresh");
    });
    document.getElementById("lives-add").addEventListener("submit", function (ev) {
      ev.preventDefault();
      var input = document.getElementById("lives-channel");
      if (!input.value.trim()) return;
      hub.sendAction("live_add", { channel: input.value.trim() });
      input.value = "";
    });
    document.getElementById("lives-light").addEventListener("change", function (ev) {
      hub.sendAction("live_light_mode", { enabled: ev.target.checked });
    });
    document.getElementById("lives-notify").addEventListener("change", function (ev) {
      hub.sendAction("live_notify", { enabled: ev.target.checked });
    });
    document.getElementById("lives-list").addEventListener("click", function (ev) {
      var btn = ev.target.closest("[data-live-action]");
      if (!btn) return;
      hub.sendAction(btn.getAttribute("data-live-action"), {
        channel: btn.getAttribute("data-channel"),
        up: btn.getAttribute("data-up") === "1"
      });
    });
  }

  function button(action, channel, label, text, extra) {
    return '<button type="button" class="btn ' + (extra.cls || "btn-ghost") + ' btn-sm" data-live-action="' + action +
      '" data-channel="' + esc(channel) + '"' + (extra.up ? ' data-up="1"' : "") + (extra.disabled ? " disabled" : "") +
      ' aria-label="' + esc(label + " " + channel) + '" title="' + esc(label) + '">' + text + "</button>";
  }

  function render(lives) {
    var channels = lives.channels || [];
    document.getElementById("lives-list").innerHTML = channels.length
      ? channels.map(function (c, i) {
          var status = c.online === true ? ["badge-capture", "Ao vivo"] : c.online === false ? ["badge-neutral", "Offline"] : ["badge-neutral", "Verificando"];
          return '<div class="live-row"><span class="muted-label">#' + (i + 1) + "</span><strong>" + esc(c.name) + "</strong>" +
            '<span class="badge ' + status[0] + '">' + status[1] + "</span><span class=\"live-row-actions\">" +
            button("live_move", c.name, "Subir", "▲", { up: true, disabled: i === 0 }) +
            button("live_move", c.name, "Descer", "▼", { disabled: i === channels.length - 1 }) +
            button("live_remove", c.name, "Remover", "✕", {}) +
            button("live_open", c.name, "Abrir", "Abrir", { cls: c.online ? "btn-primary" : "btn-secondary" }) +
            "</span></div>";
        }).join("")
      : '<div class="empty-state">Adicione os streamers parceiros que você acompanha.</div>';

    var when = lives.checked_at ? new Date(lives.checked_at * 1000).toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" }) : "";
    document.getElementById("lives-status").textContent = lives.checking
      ? "Verificando quem está ao vivo…"
      : lives.failed ? "A Twitch não respondeu para todos os canais. Tente atualizar." : when && channels.length ? "Verificado às " + when + "." : "";
    document.getElementById("lives-light").checked = Boolean(lives.light_mode);
    document.getElementById("lives-notify").checked = Boolean(lives.notify_live);

    var rewards = lives.rewards || [];
    if (!rewards.length) return;
    document.getElementById("lives-rewards").innerHTML =
      '<table class="data-table"><thead><tr><th>Bônus</th>' +
      rewards[0].tiers.map(function (t) { return '<th class="num">' + t[0] + "h</th>"; }).join("") + "</tr></thead><tbody>" +
      rewards.map(function (r) {
        return "<tr><td>" + esc(r.label) + "</td>" + r.tiers.map(function (t) { return '<td class="num">' + fmt(t[1]) + "</td>"; }).join("") + "</tr>";
      }).join("") + "</tbody></table>";
  }

  hub.registerTab("lives", function (container, state) {
    if (container.dataset.initialized !== "1") init(container);
    render((state && state.lives) || {});
  });
})();
