// Proposta visual #272 — monta cada estado a partir do fragmento da URL.
// Ex.: mockup.html#s=foco&sb=expandida&t=escuro&w=1240&h=780&anno=1
// s: vazio | foco | grade | antes-depois | anatomia | estados
// sb: expandida | compacta | recolhida     t: claro | escuro
// n: 2 | 4 (grade)   sel: conta selecionada   banner: reconectando | login   hover: conta no trilho
"use strict";

const P = Object.fromEntries(new URLSearchParams(location.hash.slice(1)));
const S = P.s || "foco";
const SB = P.sb || "expandida";
const THEME = P.t === "claro" ? "light" : "dark";
const W = +(P.w || 1240);
const H = +(P.h || 780);
const NARROW = W < 1000;
const ANNO = P.anno === "1";

const ICON = {
  sidebar: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3"><rect x="1.5" y="2.5" width="13" height="11" rx="2.5"/><path d="M6 2.5v11"/><path d="M3 5h1.5M3 7h1.5" stroke-linecap="round"/></svg>',
  rail: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3"><rect x="1.5" y="2.5" width="13" height="11" rx="2.5"/><path d="M5 2.5v11"/><path d="M8.5 6.2 10.3 8l-1.8 1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>',
  compact: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3"><rect x="1.5" y="2.5" width="13" height="11" rx="2.5"/><path d="M5 2.5v11"/><path d="M10.3 6.2 8.5 8l1.8 1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>',
  focus: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3"><rect x="2" y="3" width="12" height="10" rx="2"/></svg>',
  grid: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3"><rect x="2" y="2.5" width="5" height="5" rx="1.3"/><rect x="9" y="2.5" width="5" height="5" rx="1.3"/><rect x="2" y="8.5" width="5" height="5" rx="1.3"/><rect x="9" y="8.5" width="5" height="5" rx="1.3"/></svg>',
  book: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round"><path d="M8 4.2C6.6 3.2 4.6 3 2.5 3.3v9c2.1-.3 4.1-.1 5.5.9 1.4-1 3.4-1.2 5.5-.9v-9C11.4 3 9.4 3.2 8 4.2Zm0 0v9"/></svg>',
  clock: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"><circle cx="8" cy="8" r="5.8"/><path d="M8 4.8V8l2.2 1.4"/></svg>',
  live: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"><circle cx="8" cy="8" r="1.4" fill="currentColor"/><path d="M5.2 5.2a4 4 0 0 0 0 5.6M10.8 5.2a4 4 0 0 1 0 5.6M3.3 3.3a6.6 6.6 0 0 0 0 9.4M12.7 3.3a6.6 6.6 0 0 1 0 9.4"/></svg>',
  plus: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><path d="M8 3v10M3 8h10"/></svg>',
  x: '<svg viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><path d="M2 2l6 6M8 2 2 8"/></svg>',
  check: '<svg viewBox="0 0 8 8" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="m1 4 2 2L7 2"/></svg>',
  chevDown: '<svg viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="m2 3.5 3 3 3-3"/></svg>',
  expand: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"><path d="M9.5 2.5h4v4M6.5 13.5h-4v-4M13.5 2.5 9 7M2.5 13.5 7 9"/></svg>',
  key: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"><circle cx="5.5" cy="8" r="3"/><path d="M8.5 8h6M12.5 8v2.2"/></svg>',
  emptyGrid: '<svg viewBox="0 0 44 44" fill="none" stroke="currentColor" stroke-width="1.6"><rect x="4" y="6" width="16" height="14" rx="3"/><rect x="24" y="6" width="16" height="14" rx="3" stroke-dasharray="3 3"/><rect x="4" y="24" width="16" height="14" rx="3" stroke-dasharray="3 3"/><rect x="24" y="24" width="16" height="14" rx="3" stroke-dasharray="3 3"/></svg>',
};

// ---------- Dados de teste (mesmos perfis das capturas do app atual) ----------
const EV_NAME = "Evolve Idle — Universo de teste com nome longo";
const GROUPS = [
  {
    id: "ev", name: EV_NAME, mono: "EV", color: "#a65f14", host: "pmotschmann.github.io",
    accounts: [
      { id: "ev1", name: "Conta principal com nome bem longo para truncar", st: "ok", ram: "318 MB", age: "2 h 14 min" },
      { id: "ev2", name: "Farm 2", st: "ok", ram: "212 MB", age: "2 h 13 min" },
      { id: "ev3", name: "Farm 3 — reserva", st: "warn", tag: "2/3", ram: "—", age: "reconectando" },
      { id: "ev4", name: "Farm 4", st: "bad", tag: "Login", ram: "164 MB", age: "precisa de login" },
    ],
  },
  {
    id: "tr", name: "Trimps", mono: "TR", color: "#1d7a6e", host: "trimps.github.io",
    accounts: [
      { id: "tr1", name: "Principal", st: "ok", ram: "146 MB", age: "48 min" },
      { id: "tr2", name: "Alt com nome longo de teste", st: S === "grade" && P.n === "2" ? "ok" : "idle", ram: "131 MB", age: "encerrada" },
    ],
  },
];
const EMPTY = S === "vazio";
const SEL_ID = P.sel || (S === "grade" && P.n === "2" ? "tr1" : "ev2");
const SEL_GROUP = GROUPS.find((g) => g.accounts.some((a) => a.id === SEL_ID));
const SEL = SEL_GROUP.accounts.find((a) => a.id === SEL_ID);
const STATE_LABEL = { ok: "Ativa", warn: "Reconectando", bad: "Precisa de login", idle: "Encerrada" };

// ---------- Anotações ----------
const NOTES = {
  toggle: "Mostrar/ocultar barra lateral — ⌃⌘S. Mesmo ponto em todos os estados, ao lado dos semáforos.",
  compact: "Compactar barra lateral — ⌥⌘S (expandida ↔ trilho de ícones).",
  "rail-expand": "Expandir barra lateral — ⌥⌘S.",
  section: "Seção Jogos com total de sessões ativas.",
  group: "Grupo de jogo selecionável (30 pt): clique seleciona o jogo e ⌘1–⌘4 passam a apontar para as contas dele. 4/4 em âmbar = limite do jogo.",
  groupadd: "+ Adicionar conta neste jogo (hover; some em 4/4).",
  row: "Linha da conta (28 pt): clique foca a conta; a placa elevada marca a seleção.",
  dot: "Ponto de estado: ativa, reconectando, login, encerrada (legenda abaixo).",
  keycap: "Atalho da conta ⌘1–⌘4 = posição no grupo selecionado.",
  close: "× Encerrar sessão — ⌘⇧W. Ícone de 18 pt com alvo de 22 × 28 pt, na linha selecionada e no hover.",
  footer: "Conta selecionada: estado, tempo ativo e leitura de RAM (#279).",
  title: "Conta em foco, jogo e origem.",
  popup: "Seletor de conta (só com a barra oculta): troca de conta e mostra ⌘N.",
  seg: "Foco ⌘⌥1 · Grade ⌘⌥2 (⌘G alterna). Rótulos viram ícones abaixo de 720 pt.",
  catalog: "Catálogo — ⌘K.",
  history: "Histórico — ⌘Y. Selo = sessões pedindo atenção.",
  lives: "Painel de lives — ⌘⌥L.",
  newtab: "Nova aba de jogo — ⌘T.",
  game: "Área do jogo (WKWebView): todo o espaço restante, sem moldura em Foco.",
  banner: "Faixa de estado sobre o jogo, só quando a sessão pede ação.",
  tile: "Quadro selecionado: anel de 2 pt. Clique no cabeçalho seleciona; duplo clique ou ⤢ foca.",
  focusbtn: "⤢ Focar este quadro (vai para Foco).",
  tileram: "RAM da conta no cabeçalho, quando o quadro tem ≥ 300 pt (#279).",
  tilestate: "Estado da sessão dentro do quadro, com a ação direta.",
  vault: "Abrir cofre: só abre o cofre de login já salvo desta conta. Revelar ou copiar a senha continua pedindo autenticação local; o preenchimento no jogo é manual.",
  "rail-group": "Jogo no trilho: monograma + contador; clique seleciona o grupo.",
  "rail-acc": "Conta no trilho (30 pt): número = ⌘N, ponto = estado; a dica mostra nome e RAM.",
  "rail-add": "+ no trilho: nova aba de jogo — ⌘T (o mesmo destino do + da barra de ferramentas).",
  emptycta: "Abrir jogo… ⌘T ou Catálogo ⌘K: as duas entradas do primeiro uso.",
  emptyrow: "Atalho de primeiro uso na própria barra lateral.",
};
if (EMPTY) {
  NOTES.title = "Título da janela: sem sessão ativa.";
  NOTES.footer = "Rodapé: sem conta selecionada, mostra o modo do Mac.";
  NOTES.section = "Seção Jogos (vazia).";
}
const ORDER = [
  "toggle", "popup", "title", "seg", "catalog", "history", "lives", "newtab", "section", "group", "groupadd", "row", "dot",
  "keycap", "close", "footer", "compact", "rail-group", "rail-acc", "rail-add", "rail-expand", "banner", "game", "tile",
  "tileram", "focusbtn", "tilestate", "vault", "emptycta", "emptyrow",
];

// ---------- Utilidades de DOM ----------
function h(tag, cls, html) {
  const el = document.createElement(tag);
  if (cls) el.className = cls;
  if (html != null) el.innerHTML = html;
  return el;
}
function mark(el, key) {
  if (!el.dataset.key) el.dataset.key = key;
  return el;
}
function keycap(i, accent) {
  return h("div", "keycap" + (accent ? " accent" : ""), "⌘" + (i + 1));
}
function dot(st) {
  return h("span", "dot " + st);
}
function selectionMark(selected) {
  return h("span", "selection-mark" + (selected ? "" : " placeholder"), ICON.check);
}
function gameArea(label) {
  const g = h("div", "game");
  g.dataset.game = "1";
  g.innerHTML = `<div><div class="gl">${label || "Jogo · WKWebView"}</div><div class="gd"></div></div>`;
  return g;
}
function esc(s) {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;");
}

// ---------- Barra lateral ----------
function sidebarWidth() {
  if (SB === "recolhida") return 0;
  if (SB === "compacta") return 56;
  return NARROW ? 220 : 244;
}

function expandedSidebar(width) {
  const sb = h("div", "sidebar full-height");
  sb.style.width = (width || sidebarWidth()) + "px";
  const top = h("div", "sidebar-top");
  top.append(h("div", "lights", "<span></span><span></span><span></span>"));
  top.append(mark(h("div", "tb-btn", ICON.sidebar), "toggle"));
  sb.append(top);

  const active = GROUPS.flatMap((g) => g.accounts).filter((a) => a.st !== "idle").length;
  const sec = mark(h("div", "sb-section", `<span>Jogos</span><span class="count">${EMPTY ? "" : active + " ativas"}</span>`), "section");
  sb.append(sec);
  const list = h("div", "sb-list");
  sb.append(list);

  if (EMPTY) {
    list.append(mark(h("div", "empty-row", `${ICON.plus.replace("<svg", '<svg width="12" height="12"')} Abrir jogo… <span class="keycap">⌘T</span>`), "emptyrow"));
  }

  for (const g of EMPTY ? [] : GROUPS) {
    const selected = g === SEL_GROUP;
    const running = g.accounts.filter((a) => a.st !== "idle").length;
    const full = running >= 4;
    const gh = mark(h("div", "group" + (selected ? " selected" : "")), "group");
    gh.title = g.host;
    gh.append(h("div", "chev", ICON.chevDown));
    const mono = h("div", "mono", g.mono);
    mono.style.background = g.color;
    gh.append(mono);
    gh.append(h("div", "name", esc(g.name)));
    gh.append(h("div", "counter" + (full ? " full" : ""), `${running}/4`));
    if (selected) gh.append(selectionMark(true));
    // "+" só aparece no hover e quando o jogo ainda não chegou a 4/4.
    const add = h("div", "icon-btn " + (!full && g.id === "tr" ? "shown" : "ghost"), ICON.plus);
    if (add.classList.contains("shown")) mark(add, "groupadd");
    gh.append(add);
    list.append(gh);

    g.accounts.forEach((a, i) => {
      const isSel = a.id === SEL_ID;
      const hover = !isSel && P.rowhover === a.id;
      const row = h("div", "account" + (isSel ? " selected" : "") + (hover ? " hover" : "") + (a.st === "idle" ? " closed" : ""));
      mark(row, "row");
      row.append(mark(dot(a.st), "dot"));
      if (isSel) row.append(selectionMark(true));
      row.append(h("div", "name", esc(a.name)));
      if (a.tag) row.append(h("div", "tag " + a.st, a.tag));
      if (selected) row.append(mark(keycap(i, isSel), "keycap"));
      const canClose = a.st !== "idle" && (isSel || hover);
      const x = h("div", "close-x" + (canClose ? "" : " ghost"), ICON.x);
      if (canClose) mark(x, "close");
      row.append(x);
      list.append(row);
    });
  }

  const foot = mark(h("div", "sb-footer"), "footer");
  const info = h("div", "info");
  if (EMPTY) {
    info.innerHTML = `<div class="t1">Nenhuma sessão</div><div class="t2">Modo local de teste</div>`;
  } else {
    info.innerHTML = `<div class="t1">${esc(SEL.name)}</div><div class="t2">${STATE_LABEL[SEL.st]} · <span class="ram">RAM ${SEL.ram}</span><span class="age"> · ${SEL.st === "warn" ? SEL.tag : SEL.age}</span></div>`;
  }
  foot.append(info);
  foot.append(mark(h("div", "tb-btn", ICON.compact), "compact"));
  sb.append(foot);
  return sb;
}

function railSidebar() {
  const sb = h("div", "sidebar rail");
  sb.style.width = "56px";
  const list = h("div", "r-list");
  sb.append(list);
  for (const g of EMPTY ? [] : GROUPS) {
    const selected = g === SEL_GROUP;
    const box = mark(h("div", "r-group" + (selected ? " selected" : "")), "rail-group");
    const mono = h("div", "mono", g.mono);
    mono.style.background = g.color;
    box.append(mono);
    const running = g.accounts.filter((a) => a.st !== "idle").length;
    box.append(h("div", "r-count" + (running >= 4 ? " full" : ""), `${running}/4`));
    if (selected) box.append(selectionMark(true));
    g.accounts.forEach((a, i) => {
      const isSel = a.id === SEL_ID;
      const b = h("div", "r-acc" + (isSel ? " selected" : "") + (P.hover === a.id ? " hover" : ""), String(i + 1));
      b.dataset.acc = a.id;
      b.append(dot(a.st));
      if (isSel) b.append(selectionMark(true));
      mark(b, "rail-acc");
      box.append(b);
    });
    list.append(box);
  }
  const bottom = h("div", "r-bottom");
  bottom.append(mark(h("div", "tb-btn", ICON.plus), "rail-add"));
  bottom.append(mark(h("div", "tb-btn", ICON.rail), "rail-expand"));
  sb.append(bottom);
  return sb;
}

// ---------- Barra de ferramentas ----------
function toolbar(contentWidth) {
  const tb = h("div", "toolbar");
  if (SB !== "expandida") {
    tb.style.paddingLeft = "20px";
    tb.append(h("div", "lights", "<span></span><span></span><span></span>"));
    const t = mark(h("div", "tb-btn", ICON.sidebar), "toggle");
    t.style.marginLeft = "6px";
    tb.append(t);
  }
  const title = h("div", "title");
  if (EMPTY) {
    title.innerHTML = `<div class="t1">Idle Hub</div><div class="t2">Nenhuma sessão ativa</div>`;
  } else if (SB === "recolhida") {
    title.className = "title popup";
    const idx = SEL_GROUP.accounts.indexOf(SEL);
    title.innerHTML = `<div class="popup-btn"><div class="t1"><span class="dot ${SEL.st}"></span><span class="name">${esc(SEL.name)}</span><span class="keycap accent">⌘${idx + 1}</span>${ICON.chevDown}</div><div class="t2">${esc(SEL_GROUP.name)} · ${SEL_GROUP.host}</div></div>`;
    mark(title.firstChild, "popup");
  } else if (S === "grade") {
    const n = +(P.n || 4);
    title.innerHTML = `<div class="t1">Grade · ${n} sessões</div><div class="t2">${esc(SEL_GROUP.name)} · ${SEL_GROUP.host}</div>`;
  } else {
    title.innerHTML = `<div class="t1"><span class="name">${esc(SEL.name)}</span></div><div class="t2">${esc(SEL_GROUP.name)} · ${SEL_GROUP.host}</div>`;
  }
  if (!title.classList.contains("popup")) mark(title, "title");
  tb.append(title);

  const icons = contentWidth < 720;
  const seg = mark(h("div", "seg" + (icons ? " icons" : "")), "seg");
  const isGrid = S === "grade";
  seg.append(h("div", isGrid ? "" : "on", ICON.focus + (icons ? "" : "Foco")));
  seg.append(h("div", isGrid ? "on" : "", ICON.grid + (icons ? "" : "Grade")));
  seg.firstChild.append(selectionMark(!isGrid));
  seg.lastChild.append(selectionMark(isGrid));
  tb.append(seg);
  tb.append(h("div", "tb-sep"));
  tb.append(mark(h("div", "tb-btn", ICON.book), "catalog"));
  const hist = mark(h("div", "tb-btn", ICON.clock), "history");
  const attentionCount = GROUPS.flatMap((g) => g.accounts).filter((a) => a.st === "bad").length;
  if (!EMPTY && attentionCount) hist.append(h("span", "badge", String(attentionCount)));
  tb.append(hist);
  tb.append(mark(h("div", "tb-btn", ICON.live), "lives"));
  tb.append(mark(h("div", "tb-btn bordered", ICON.plus), "newtab"));
  return tb;
}

// ---------- Palco: Foco, Grade, Vazio ----------
function focusStage() {
  const stage = h("div", "stage");
  const game = mark(gameArea(), "game");
  stage.append(game);
  const kind = P.banner || (SEL.st === "warn" ? "reconectando" : SEL.st === "bad" ? "login" : "");
  if (kind === "reconectando") {
    const b = mark(h("div", "banner"), "banner");
    b.innerHTML = `<span class="dot warn"></span><span class="grow">Reconectando ${esc(SEL.name)} — tentativa 2 de 3 em 5 s</span><span class="push">Tentar agora</span>`;
    stage.append(b);
  } else if (kind === "login") {
    const b = mark(h("div", "banner bad"), "banner");
    b.innerHTML = `<span class="dot bad"></span><span class="grow">${esc(SEL.name)} precisa entrar de novo</span><span class="push">${ICON.key.replace("<svg", '<svg width="12" height="12"')} Abrir cofre</span>`;
    mark(b.querySelector(".push"), "vault");
    stage.append(b);
  }
  return stage;
}

function gridStage(contentW, contentH) {
  const n = +(P.n || 4);
  const accounts = SEL_GROUP.accounts.filter((a) => a.st !== "idle").slice(0, n);
  const stage = h("div", "stage");
  const grid = h("div", "grid");
  if (n === 4) {
    grid.style.gridTemplate = "1fr 1fr / 1fr 1fr";
  } else if (contentW >= contentH * 1.1) {
    grid.style.gridTemplate = "1fr / 1fr 1fr";
  } else {
    grid.style.gridTemplate = "1fr 1fr / 1fr";
  }
  const tileW = n === 4 || contentW >= contentH * 1.1 ? (contentW - 24) / 2 : contentW - 16;
  accounts.forEach((a) => {
    const i = SEL_GROUP.accounts.indexOf(a);
    const isSel = a.id === SEL_ID;
    const tile = h("div", "tile" + (isSel ? " selected" : ""));
    if (isSel) mark(tile, "tile");
    const head = h("div", "tile-h");
    head.append(dot(a.st));
    head.append(selectionMark(isSel));
    head.append(keycap(i, isSel));
    head.append(h("div", "name", esc(a.name)));
    if (tileW >= 300) {
      const r = h("div", "ram", a.ram);
      if (isSel) mark(r, "tileram");
      head.append(r);
    }
    const fb = h("div", "tb-btn", ICON.expand);
    fb.style.height = "22px";
    fb.style.minWidth = "22px";
    fb.style.padding = "0";
    fb.querySelector("svg").style.width = "13px";
    if (isSel) mark(fb, "focusbtn");
    head.append(fb);
    tile.append(head);
    const g = gameArea();
    if (a.st === "warn" || a.st === "bad") {
      const pill = h("div", "banner" + (a.st === "bad" ? " bad" : ""));
      pill.style.height = "26px";
      pill.innerHTML =
        a.st === "warn"
          ? `<span class="grow">Reconectando — 2 de 3</span><span class="push">Tentar agora</span>`
          : `<span class="grow">Precisa de login</span><span class="push">Abrir cofre</span>`;
      mark(pill, "tilestate");
      if (a.st === "bad") mark(pill.querySelector(".push"), "vault");
      g.append(pill);
    }
    tile.append(g);
    grid.append(tile);
  });
  stage.append(grid);
  return stage;
}

function emptyStage() {
  const stage = h("div", "stage");
  const e = h("div", "empty");
  e.innerHTML = `<div class="box"><div class="ico">${ICON.emptyGrid}</div><h2>Nenhum jogo aberto</h2>
    <p>Cada conta roda em um perfil isolado, com até 4 sessões por jogo. Elas seguem ativas com a janela fechada.</p>
    <div class="btns"><span class="push primary">Abrir jogo… <span class="k">⌘T</span></span><span class="push">Catálogo <span class="k">⌘K</span></span></div></div>`;
  mark(e.querySelector(".btns"), "emptycta");
  stage.append(e);
  return stage;
}

// ---------- Janela ----------
function buildWindow() {
  const win = h("div", "window");
  win.style.width = W + "px";
  win.style.height = H + "px";
  const sbw = sidebarWidth();
  const contentW = W - sbw;
  const contentH = H - 52;

  if (SB === "expandida") win.append(expandedSidebar());
  const content = h("div", "content");
  content.append(toolbar(contentW));
  const body = h("div", "stage");
  body.style.flexDirection = "row";
  if (SB === "compacta") body.append(railSidebar());
  const inner = EMPTY ? emptyStage() : S === "grade" ? gridStage(contentW, contentH) : focusStage();
  body.append(inner);
  content.append(body);
  win.append(content);
  return win;
}

function legend(title, meta, keys) {
  const box = h("div", "legend");
  box.append(h("h3", null, title));
  box.append(h("div", "meta", meta));
  const ol = h("ol");
  keys.forEach((k, i) => {
    const li = h("li");
    li.append(h("span", "n", String(i + 1)));
    li.append(h("span", null, NOTES[k]));
    ol.append(li);
  });
  box.append(ol);
  const st = h("div", "states");
  st.innerHTML = `<span class="dot ok"></span><span>Ativa</span><span class="dot warn"></span><span>Reconectando (tentativa n de 3)</span>
    <span class="dot bad"></span><span>Precisa de login / atenção</span><span class="dot conn"></span><span>Conectando</span>
    <span class="dot idle"></span><span>Encerrada (perfil mantido)</span>`;
  box.append(st);
  return box;
}

function annotate(win) {
  const wr = win.getBoundingClientRect();
  const keys = ORDER.filter((k) => win.querySelector(`[data-key="${k}"]`));
  const placed = [];
  keys.forEach((k, i) => {
    const el = win.querySelector(`[data-key="${k}"]`);
    const r = el.getBoundingClientRect();
    const pad = 2;
    const box = h("div", "anno-box");
    Object.assign(box.style, {
      left: r.left - wr.left - pad + "px", top: r.top - wr.top - pad + "px",
      width: r.width + pad * 2 + "px", height: r.height + pad * 2 + "px",
    });
    win.append(box);
    const num = h("div", "anno-num", String(i + 1));
    let nx = Math.min(Math.max(r.left - wr.left - 10, 2), W - 20);
    const ny = Math.min(Math.max(r.top - wr.top - 10, 2), H - 20);
    while (placed.some(([px, py]) => Math.abs(px - nx) < 20 && Math.abs(py - ny) < 20)) nx += 22;
    placed.push([nx, ny]);
    Object.assign(num.style, { left: nx + "px", top: ny + "px" });
    win.append(num);
  });
  return keys;
}

function fillGameSizes(root) {
  root.querySelectorAll("[data-game]").forEach((g) => {
    const r = g.getBoundingClientRect();
    const d = g.querySelector(".gd");
    if (d) d.textContent = `${Math.round(r.width)} × ${Math.round(r.height)} pt · ${Math.round((r.width * r.height * 100) / (W * H))}% da janela`;
  });
}

function addTooltip(win) {
  if (!P.hover) return;
  const target = win.querySelector(`[data-acc="${P.hover}"]`);
  if (!target) return;
  const a = GROUPS.flatMap((g) => g.accounts).find((x) => x.id === P.hover);
  const g = GROUPS.find((x) => x.accounts.includes(a));
  const i = g.accounts.indexOf(a);
  const wr = win.getBoundingClientRect();
  const r = target.getBoundingClientRect();
  const tip = h("div", "tooltip", `<b>${esc(a.name)}</b> · ⌘${i + 1}<br><span class="sub">${STATE_LABEL[a.st]} · RAM ${a.ram}</span>`);
  tip.style.left = r.right - wr.left + 8 + "px";
  tip.style.top = r.top - wr.top - 2 + "px";
  win.append(tip);
}

// ---------- Antes e depois / anatomia ----------
function beforeAfter() {
  const wrap = h("div", "ba");
  const f1 = h("figure");
  // Só capturas geradas com perfis de teste (atual/), nunca a captura de referência do usuário.
  f1.innerHTML = `<figcaption>Atual — Grade, 860 × 540, 4 contas</figcaption><div class="cap" style="width:277px;height:540px;overflow:hidden;position:relative"><img src="../atual/06-grade-4-estreita.png" width="860" height="540" style="position:absolute;left:0;top:0"></div>`;
  const f2 = h("figure");
  f2.innerHTML = `<figcaption>Atual — Foco, 860 × 540, 4 contas</figcaption><div class="cap" style="width:277px;height:540px;overflow:hidden;position:relative"><img src="../atual/04-foco-4-contas-estreita.png" width="860" height="540" style="position:absolute;left:0;top:0"></div>`;
  const f3 = h("figure");
  f3.innerHTML = `<figcaption>Proposta — mesma janela, barra de 220 pt</figcaption>`;
  const win = h("div", "window");
  win.style.width = "220px";
  win.style.height = "540px";
  win.append(expandedSidebar(220));
  f3.append(win);
  const issues = h("div", "issues");
  issues.innerHTML = `<h3>O que muda na barra lateral</h3><ol>
    <li><b>Foco/Grade</b>: dois botões soltos numa caixa desalinhada viram um segmented control de 28 pt na barra de ferramentas.</li>
    <li><b>Histórico, Catálogo e Lives</b> (3 botões, ~90 pt de altura) saem para a barra de ferramentas como ícones de 28 pt com ⌘Y, ⌘K e ⌘⌥L.</li>
    <li><b>Cabeçalho do jogo</b>: domínio sai da linha (vai para a dica e o título); monograma, nome, contador 0/4 e + ficam numa linha de 30 pt alinhada à grade de 8 pt.</li>
    <li><b>Botão + do grupo</b> renderizava como quadrado vazio sobre a borda; passa a ícone de 20 pt que só aparece no hover e some em 4/4.</li>
    <li><b>Linha da conta</b>: 32 → 28 pt, texto centrado verticalmente; ponto, nome, ⌘N e × cabem em 204 pt sem o × ser cortado pela barra de rolagem.</li>
    <li><b>Chave do cofre</b> sai da linha (vira <b>Abrir cofre</b> na faixa de login e no menu da conta), liberando ~22 pt para o nome. O botão só abre o cofre existente: revelar ou copiar pede autenticação local e o preenchimento no jogo é manual.</li>
    <li><b>Seleção</b>: placa elevada dentro da margem de 8 pt em vez de faixa azul que vaza a borda direita.</li>
    <li><b>Rodapé</b>: 72 pt com uma linha → 52 pt com a conta selecionada, estado, tempo e RAM (#279), e o botão de compactar.</li>
    <li><b>Largura</b>: 276 pt fixos (32% da janela mínima) → 244 pt (220 pt abaixo de 1000 pt), trilho de 56 pt ou oculta.</li>
  </ol>`;
  wrap.append(f1, f2, f3, issues);
  document.body.append(wrap);
}

function measureLabel(parent, x, y, w, hgt, text, vertical, above) {
  const line = h("div");
  Object.assign(line.style, {
    position: "absolute", left: x + "px", top: y + "px", width: (vertical ? 0 : w) + "px", height: (vertical ? hgt : 0) + "px",
    borderLeft: vertical ? "1px solid var(--anno)" : "", borderTop: vertical ? "" : "1px solid var(--anno)",
  });
  const lab = h("div", null, text);
  Object.assign(lab.style, {
    position: "absolute", font: "600 10px -apple-system", color: "var(--anno)", whiteSpace: "nowrap",
    left: (vertical ? x + 4 : x + w / 2 - 12) + "px", top: (vertical ? y + hgt / 2 - 6 : above ? y - 13 : y + 2) + "px",
  });
  parent.append(line, lab);
}

function anatomy() {
  // Barra expandida estreita (220 pt) ampliada 2x, com cotas medidas do próprio DOM.
  const wrap = h("div", "ba");
  const holder = h("div");
  holder.style.position = "relative";
  holder.style.zoom = "2";
  const win = h("div", "window");
  win.style.width = "220px";
  win.style.height = "330px";
  const sb = expandedSidebar(220);
  sb.style.height = "330px";
  win.append(sb);
  holder.append(win);
  wrap.append(holder);
  const notes = h("div", "issues");
  notes.innerHTML = `<h3>Medidas da barra lateral (pt)</h3><ol>
    <li>Largura: 244 expandida · 220 em janelas &lt; 1000 · 56 trilho · 0 oculta.</li>
    <li>Topo: 52 (altura da barra de ferramentas); semáforos em x 20, botão da barra em x 86.</li>
    <li>Margem lateral da lista: 8. Recuo da conta: 26 (ponto em x 11 dentro da linha).</li>
    <li>Cabeçalho do grupo: 30, monograma 18 com raio 5, nome 13 semibold.</li>
    <li>Linha da conta: 28, raio 6, nome 13 regular (semibold na seleção).</li>
    <li>Atalho ⌘N: 26 × 18, 11 pt com algarismos tabulares. ×: ícone 18 × 18, alvo 22 × 28.</li>
    <li>Etiquetas de estado (2/3, Login): 10,5 semibold, raio 4.</li>
    <li>Rodapé: 52, nome 12 semibold + linha 11 com estado, tempo e RAM.</li>
    <li id="fit"></li>
  </ol>`;
  wrap.append(notes);
  document.body.append(wrap);
  // Cotas (coordenadas no espaço ampliado do holder).
  // setTimeout em vez de requestAnimationFrame: um WKWebView fora da tela não pinta quadros.
  setTimeout(() => {
    const base = win.getBoundingClientRect();
    const z = 2;
    const overlay = h("div");
    Object.assign(overlay.style, { position: "absolute", left: 0, top: 0 });
    holder.append(overlay);
    const rel = (el) => {
      const r = el.getBoundingClientRect();
      return { x: (r.left - base.left) / z, y: (r.top - base.top) / z, w: r.width / z, h: r.height / z };
    };
    const g = rel(sb.querySelector(".group"));
    measureLabel(overlay, 222, g.y, 0, g.h, Math.round(g.h) + "", true);
    const row = rel(sb.querySelector(".account.selected"));
    measureLabel(overlay, 222, row.y, 0, row.h, Math.round(row.h) + "", true);
    const kc = rel(sb.querySelector(".account.selected .keycap"));
    measureLabel(overlay, kc.x, row.y + row.h + 1, kc.w, 0, Math.round(kc.w) + "", false);
    const nm = rel(sb.querySelector(".account.selected .name"));
    measureLabel(overlay, nm.x, row.y + row.h + 1, nm.w, 0, Math.round(nm.w) + " nome", false);
    const xb = rel(sb.querySelector(".account.selected .close-x"));
    measureLabel(overlay, xb.x, row.y + row.h + 1, xb.w, 0, Math.round(xb.w) + "", false);
    document.getElementById("fit").textContent = `Linha selecionada a 220 pt com o nome mais longo: nome ${Math.round(nm.w)} + ⌘N ${Math.round(kc.w)} + × ${Math.round(xb.w)} cabem juntos, sem corte.`;
    const ft = rel(sb.querySelector(".sb-footer"));
    measureLabel(overlay, 222, ft.y, 0, ft.h, Math.round(ft.h) + "", true);
    holder.style.width = 260 * 1 + "px";
    window.__ready = true;
  }, 30);
}

// ---------- Folha de estados (#273) ----------
// Matriz componente × estado e sessão × superfície, nos mesmos tokens da especificação.
function statesSheet() {
  const wrap = h("div", "sheet");
  const ev = GROUPS[0];
  const cell = (ctx, ...els) => {
    const c = h("td");
    const box = h("div", "cell " + ctx);
    els.forEach((e) => box.append(typeof e === "string" ? h("span", "na", e) : e));
    c.append(box);
    return c;
  };
  const accRow = (a, i, mods, opts = {}) => {
    const row = h("div", "account " + mods);
    row.append(dot(a.st));
    if (mods.includes("selected")) row.append(selectionMark(true));
    row.append(h("div", "name", esc(a.name)));
    if (opts.tag) row.append(h("div", "tag " + opts.tagCls, opts.tag));
    row.append(keycap(i, mods.includes("selected")));
    row.append(h("div", "close-x" + (opts.x ? "" : " ghost"), ICON.x));
    return row;
  };
  const groupHead = (mods, full, showAdd) => {
    const gh = h("div", "group " + mods);
    gh.append(h("div", "chev", ICON.chevDown));
    const mono = h("div", "mono", ev.mono);
    mono.style.background = ev.color;
    gh.append(mono);
    gh.append(h("div", "name", esc(ev.name)));
    gh.append(h("div", "counter" + (full ? " full" : ""), full ? "4/4" : "3/4"));
    gh.append(h("div", "icon-btn " + (showAdd ? "shown" : "ghost"), ICON.plus));
    if (mods.includes("selected")) gh.append(selectionMark(true));
    return gh;
  };
  const railAcc = (n, st, mods) => {
    const b = h("div", "r-acc " + mods, String(n));
    b.append(dot(st));
    if (mods.includes("selected")) b.append(selectionMark(true));
    return b;
  };
  const railGroup = (mods, full = false) => {
    const group = h("div", "r-group " + mods);
    const mono = h("div", "mono", ev.mono);
    mono.style.background = ev.color;
    group.append(mono, h("div", "r-count" + (full ? " full" : ""), full ? "4/4" : "3/4"));
    if (mods.includes("selected")) group.append(selectionMark(true));
    return group;
  };
  const tbBtn = (mods) => {
    const button = h("div", "tb-btn " + mods, ICON.book);
    if (mods === "on") button.append(selectionMark(true));
    return button;
  };
  const rowActions = (mods) => {
    const actions = h("div", "sample-actions");
    actions.append(h("div", "close-x " + mods, ICON.x), h("div", "icon-btn " + mods, ICON.plus));
    return actions;
  };
  const popup = (mods) => {
    const button = h("span", "popup-btn " + mods);
    button.append(h("span", "sample-actions", `${ICON.chevDown} Farm 2`));
    return button;
  };
  const push = (mods, label) => h("div", "push " + mods, label);
  const seg = (mods, gridMods) => {
    const sg = h("div", "seg " + mods);
    sg.append(h("div", "on", ICON.focus + "Foco"));
    sg.append(h("div", gridMods, ICON.grid + "Grade"));
    sg.firstChild.append(selectionMark(true));
    sg.lastChild.append(selectionMark(false));
    return sg;
  };
  const tileHead = (a, i, mods) => {
    const t = h("div", "tile mini " + mods);
    const head = h("div", "tile-h");
    head.append(dot(a.st));
    head.append(selectionMark(mods.includes("selected")));
    head.append(keycap(i, mods.includes("selected")));
    head.append(h("div", "name", esc(a.name)));
    t.append(head);
    return t;
  };

  const a2 = ev.accounts[1];
  const t1 = h("table", "states-table");
  t1.innerHTML = `<caption>Componentes × estados · tema ${THEME === "light" ? "claro" : "escuro"}</caption>
    <tr><th></th><th>Normal</th><th>Hover</th><th>Pressionado</th><th>Selecionado</th><th>Foco do teclado</th><th>Desabilitado / limite</th></tr>`;
  const rows = [
    ["Linha da conta", "sb", [
      accRow(a2, 1, ""), accRow(a2, 1, "hover", { x: true }), accRow(a2, 1, "pressed", { x: true }),
      accRow(a2, 1, "selected", { x: true }), accRow(a2, 1, "selected focus-ring", { x: true }), "— (encerrada é estado, ver abaixo)"]],
    ["Cabeçalho do grupo", "sb", [
      groupHead("", false, false), groupHead("hover", false, true), groupHead("pressed", false, true),
      groupHead("selected", false, false), groupHead("selected focus-ring", false, false), groupHead("", true, false)]],
    ["Conta no trilho", "rail-cell", [
      railAcc(2, "ok", ""), railAcc(2, "ok", "hover"), railAcc(2, "ok", "pressed"),
      railAcc(2, "ok", "selected"), railAcc(2, "ok", "selected focus-ring-out"), "—"]],
    ["Grupo no trilho", "rail-cell", [
      railGroup(""), railGroup("hover"), railGroup("pressed"), railGroup("selected"),
      railGroup("selected control-focus"), railGroup("", true)]],
    ["× / + na lista", "sb", [
      "Visíveis na linha em hover", rowActions("hover"), rowActions("pressed"), "—", "Via ação da linha", "+ oculto em 4/4"]],
    ["Botão sem borda (barra)", "tb", [
      tbBtn(""), tbBtn("hover"), tbBtn("pressed"), tbBtn("on"), tbBtn("control-focus"), tbBtn("disabled")]],
    ["Botão com borda", "tb", [
      push("", "Tentar agora"), push("", "Tentar agora"), push("is-pressed", "Tentar agora"), "—",
      push("control-focus", "Tentar agora"), push("disabled", "Conectando…")]],
    ["Segmented Foco/Grade", "tb", [
      seg("", ""), seg("", "hover"), seg("", "pressed"), seg("", ""), seg("control-focus", ""), seg("", "disabled")]],
    ["Seletor de conta", "tb", [
      popup(""), popup("pressed"), "Menu aberto", "—", popup("control-focus"), "—"]],
    ["Cabeçalho do quadro", "win", [
      tileHead(a2, 1, ""), tileHead(a2, 1, "hover"), tileHead(a2, 1, "pressed"), tileHead(a2, 1, "selected"),
      "— (foco vai ao jogo ou ao ⤢)", "—"]],
  ];
  for (const [label, ctx, cells] of rows) {
    const tr = h("tr");
    tr.append(h("th", null, label));
    cells.forEach((c) => tr.append(cell(ctx, c)));
    t1.append(tr);
  }
  const legend1 = h("p", "sheet-note",
    "Foco do teclado: anel de 2 pt em <code>accent</code>, por dentro da linha e pelo perímetro dos controles. " +
    "Hover não muda botões com borda nativos. Pressionado = véu <code>pressed</code>. O + do grupo some em 4/4 e o contador fica em <code>status-warn-text</code>.");

  const sessions = [
    { st: "ok", label: "Ativa", tag: null, ax: "ativa", banner: null },
    { st: "conn", label: "Conectando", tag: null, ax: "conectando", banner: null },
    { st: "warn", label: "Reconectando", tag: "2/3", tagCls: "warn", ax: "reconectando, tentativa 2 de 3", banner: ["", "Tentativa 2 de 3 em 5 s", "Tentar agora"] },
    { st: "bad", label: "Precisa de login", tag: "Login", tagCls: "bad", ax: "precisa de login", banner: ["bad", "Precisa entrar de novo", ICON.key.replace("<svg", '<svg width="12" height="12"') + " Abrir cofre"] },
    { st: "bad", label: "Atenção (reconexão esgotada)", tag: "Atenção", tagCls: "bad", ax: "atenção: não reconectou após 3 tentativas", banner: ["bad", "Falha na reconexão", "Tentar de novo"] },
    { st: "idle", label: "Encerrada", tag: null, ax: "encerrada", banner: null },
  ];
  const t2 = h("table", "states-table");
  t2.innerHTML = `<caption>Estados da sessão</caption>
    <tr><th></th><th>Linha</th><th>Linha selecionada</th><th>Trilho</th><th>Cabeçalho do quadro</th><th>Faixa sobre o jogo</th><th>Valor acessível</th></tr>`;
  for (const s of sessions) {
    const a = { name: "Farm 3 — reserva", st: s.st };
    const closed = s.st === "idle" ? " closed" : "";
    const tr = h("tr");
    tr.append(h("th", null, s.label));
    const opts = { tag: s.tag, tagCls: s.tagCls };
    tr.append(cell("sb", accRow(a, 2, closed, opts)));
    tr.append(cell("sb", accRow(a, 2, "selected" + closed, { ...opts, x: s.st !== "idle" })));
    tr.append(cell("rail-cell", railAcc(3, s.st, "")));
    tr.append(cell("win", s.st === "idle" ? "— (fora da Grade)" : tileHead(a, 2, "")));
    if (s.banner) {
      const b = h("div", "banner static " + s.banner[0]);
      b.innerHTML = `<span class="dot ${s.st}"></span><span class="grow">${s.banner[1]}</span><span class="push">${s.banner[2]}</span>`;
      tr.append(cell("win wide", b));
    } else {
      tr.append(cell("win wide", "— sem faixa"));
    }
    tr.append(cell("ax wide", h("code", null, `"Farm 3 — reserva", ${s.ax}`)));
    t2.append(tr);
  }
  const legend2 = h("p", "sheet-note",
    "Círculo cheio: ativa · losango: conectando · anel com centro: reconectando · triângulo: atenção · anel vazado: encerrada.");
  wrap.append(t1, legend1, t2, legend2);
  document.body.append(wrap);
}

// ---------- Início ----------
document.documentElement.className = THEME;
if (S === "antes-depois") {
  document.documentElement.className = "dark";
  beforeAfter();
  window.__ready = true;
} else if (S === "anatomia") {
  anatomy();
} else if (S === "estados") {
  statesSheet();
  window.__ready = true;
} else {
  const canvas = h("div", "canvas");
  const win = buildWindow();
  canvas.append(win);
  document.body.append(canvas);
  setTimeout(() => {
    const age = win.querySelector(".sb-footer .age");
    if (age && age.parentElement.scrollWidth > age.parentElement.clientWidth) age.hidden = true;
    fillGameSizes(win);
    addTooltip(win);
    if (ANNO) {
      const keys = annotate(win);
      const sbLabel = { expandida: "barra expandida", compacta: "barra compacta", recolhida: "barra oculta" }[SB];
      const what = EMPTY ? "Estado vazio" : S === "grade" ? `Grade com ${P.n || 4} sessões` : "Foco";
      canvas.append(legend(`${what} · ${sbLabel}`, `${W} × ${H} pt · tema ${THEME === "light" ? "claro" : "escuro"} · áreas clicáveis tracejadas`, keys));
    }
    window.__ready = true;
  }, 30);
}
