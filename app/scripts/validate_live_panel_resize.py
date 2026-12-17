#!/usr/bin/env python3
"""Validação ponta a ponta do painel lateral redimensionável (lives e TopIdle).

Executa o binário real `idle-hub` (AppKit + WebKit + SQLite), com um jogo aberto (Evolve Idle),
e comprova:

1. **Largura padrão**: num estado novo, a preferência é 920 pt (onde a página do canal da
   Twitch mostra vídeo e chat lado a lado). Na janela padrão (1240 × 780, barra lateral
   expandida) o painel cede e a área do jogo fica com o mínimo de 360 pt; com a janela larga e
   a barra compacta, o painel tem 920 pt.
2. **Página do canal na largura padrão**: a página da Twitch (twitch.tv/alanzoka, GET público)
   tem viewport de 920 px e o vídeo fica à vista (amostras de `elementFromPoint` no vídeo caem
   no player, não no chat) com o chat ao lado. Em 640 pt (largura abaixo do limite) o chat
   cobre parte do vídeo, como medido.
3. **Limites**: soltar a divisória abaixo do mínimo dá 340 pt; acima do máximo, 960 pt (ou
   menos, se a área do jogo ficaria abaixo de 360 pt).
4. **Sem recarregar**: a cada mudança de largura, o jogo mantém a mesma WebView, o mesmo PID de
   WebContent e o mesmo `performance.timeOrigin`; a página do painel também (mesmo PID e
   `timeOrigin`, sem nova navegação).
5. **Teclado e VoiceOver**: a divisória entra na ordem do Tab do painel, aceita o foco, ←/→
   mudam a largura em 16 pt (Option: 64 pt), Esc fecha o painel; o elemento de acessibilidade
   é `AXSplitter` com rótulo e valor ("N pontos").
6. **Persistência**: a largura escolhida fica em `app_state.live_panel_width` (SQLite, sem
   migração) e volta após reiniciar o app.

O redimensionamento é provado pelo socket de controle (`set_live_panel_width` é a mesma rotina
que o fim do arraste chama) e pelas setas na fila de eventos do app: nada usa o mouse nem o
teclado reais, e o app roda com `--no-activate-for-testing`. O arraste com o mouse real e o
cursor ↔ ficam no roteiro manual.

Não faz login nem toca dados reais: `--state-dir` temporário, serviço de Chaves próprio e, no
fim, apaga os perfis WebKit criados (UUIDs do estado temporário).

Uso: python3 scripts/validate_live_panel_resize.py --bin target/release/idle-hub --out <relatorio.json>
"""

from __future__ import annotations

import argparse
import json
import sqlite3
import sys
import tempfile
import time
from pathlib import Path
from typing import Any, Callable

sys.path.insert(0, str(Path(__file__).resolve().parent))
from validate_catalog import remove_validation_stores  # noqa: E402
from validate_focus_grid_frames import wait_ready  # noqa: E402
from validate_sidebar_redesign import EVOLVE, WIDE, IdleHub  # noqa: E402

KEYCHAIN = "com.idlehub.macos.panel-resize-test"
TWITCH = "https://www.twitch.tv/alanzoka"
DEFAULT_WIDTH = 920
MIN_WIDTH = 340
MAX_WIDTH = 960
MIN_GAME_WIDTH = 360
WIDE_PANEL_WINDOW = (1440, 860)

# Fração do vídeo à vista: amostras em grade sobre o maior <video>; conta as que caem no player.
VIDEO_PROBE = r"""(() => {
  const player = document.querySelector('[data-a-target="video-player"], .video-player');
  const video = [...document.querySelectorAll('video')]
    .sort((a, b) => b.clientWidth * b.clientHeight - a.clientWidth * a.clientHeight)[0];
  const chat = document.querySelector('[data-a-target="chat-scroller"], .chat-shell, section[data-test-selector="chat-room-component-layout"]');
  const rect = (el) => { if (!el) return null; const r = el.getBoundingClientRect();
    return {x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.width), h: Math.round(r.height)}; };
  let shown = 0, total = 0;
  if (video && player) {
    const r = video.getBoundingClientRect();
    for (let i = 1; i < 10; i++) for (let j = 1; j < 10; j++) {
      const x = r.x + r.width * i / 10, y = r.y + r.height * j / 10;
      total++;
      if (x < 0 || y < 0 || x >= innerWidth || y >= innerHeight) continue;
      const top = document.elementFromPoint(x, y);
      if (top && player.contains(top)) shown++;
    }
  }
  return JSON.stringify({viewport: innerWidth, video: rect(video), chat: rect(chat),
    video_visible_fraction: total ? shown / total : 0, time_origin: performance.timeOrigin,
    url: location.href});
})()"""


class Failure(AssertionError):
    pass


def check(cond: bool, message: str, report: list[str]) -> None:
    if not cond:
        raise Failure(message)
    report.append(message)
    print(f"  ✓ {message}")


def wait_for(fetch: Callable[[], Any], ready: Callable[[Any], bool], what: str, timeout: float = 45.0) -> Any:
    deadline = time.monotonic() + timeout
    value = fetch()
    while time.monotonic() < deadline:
        if ready(value):
            return value
        time.sleep(0.4)
        value = fetch()
    raise Failure(f"tempo esgotado esperando {what}: {value}")


def js(app: IdleHub, target: str, script: str) -> Any:
    """Avalia na WebView; uma avaliação que falha (página ocupada) é repetida, não comparada."""
    for _ in range(5):
        res = app.raw({"cmd": "eval_js", "account_id": target, "script": script})
        if res.get("ok") and res["data"]["result"] is not None:
            value = res["data"]["result"]
            return json.loads(value) if isinstance(value, str) else value
        time.sleep(0.5)
    return None


def run(binary: Path) -> dict[str, Any]:
    checks: list[str] = []
    evidence: dict[str, Any] = {}
    stores: set[str] = set()
    try:
        with tempfile.TemporaryDirectory(prefix="ih-panel-") as tmp:
            state = Path(tmp)
            with IdleHub(binary, state, KEYCHAIN) as app:
                first_run(app, checks, evidence, stores)
            with IdleHub(binary, state, KEYCHAIN) as app:
                after_restart(app, state, checks, evidence)
    finally:
        evidence["removed_webkit_stores"] = remove_validation_stores(stores)
    return {"binary": str(binary), "checks": checks, "evidence": evidence}


def first_run(app: IdleHub, checks: list[str], evidence: dict[str, Any], stores: set[str]) -> None:
    def size() -> dict[str, Any]:
        return app.status()["live_panel"]["size"]

    print("1. Jogo aberto e largura padrão")
    app.cmd({"cmd": "set_sidebar_mode", "mode": "expanded"})
    app.resize(WIDE)
    game_id = app.open(EVOLVE, "Evolve Idle", "Painel")
    wait_ready(app, game_id, EVOLVE)

    def game() -> dict[str, Any]:
        return next(a for g in app.status()["sidebar_groups"] for a in g["accounts"] if a["id"] == game_id)

    before = wait_for(game, lambda g: bool(g.get("web_content_pid")), "WebContent do jogo")
    stores.add(before["data_store_uuid"])
    game_origin = js(app, game_id, "performance.timeOrigin")
    evidence["game"] = {k: before[k] for k in ("webview_instance_id", "web_content_pid")} | {"time_origin": game_origin}

    def same_game(context: str) -> None:
        now = game()
        check(
            now["webview_instance_id"] == before["webview_instance_id"]
            and now["web_content_pid"] == before["web_content_pid"]
            and js(app, game_id, "performance.timeOrigin") == game_origin,
            f"{context}: o jogo não recarregou (mesma WebView, PID {before['web_content_pid']} e timeOrigin)",
            checks,
        )

    app.cmd({"cmd": "open_live_panel"})
    s = size()
    evidence["default_window"] = s
    check(s["preferred_width"] == DEFAULT_WIDTH, f"estado novo: largura preferida padrão de {DEFAULT_WIDTH} pt", checks)
    check(
        s["width"] == s["available_width"] - MIN_GAME_WIDTH == s["max_width"],
        f"janela padrão 1240 pt: o painel cede ({s['width']:.0f} pt) e o jogo fica com {MIN_GAME_WIDTH} pt",
        checks,
    )
    divider = s["divider"]
    check(
        divider["ax_role"] == "AXSplitter"
        and divider["ax_label"] == "Largura do painel lateral"
        and divider["ax_value"] == f"{s['width']:.0f} pontos"
        and not divider["hidden"],
        f"divisória acessível: {divider['ax_role']} “{divider['ax_label']}”, valor “{divider['ax_value']}”",
        checks,
    )
    same_game("ao abrir o painel")

    app.cmd({"cmd": "set_sidebar_mode", "mode": "compact"})
    app.resize(WIDE_PANEL_WINDOW)
    s = size()
    check(s["width"] == DEFAULT_WIDTH, f"janela {WIDE_PANEL_WINDOW[0]} pt com a barra compacta: painel na largura padrão ({s['width']:.0f} pt)", checks)

    print("2. Página do canal da Twitch na largura padrão")
    reply = app.cmd({"cmd": "open_live_channel_page", "url": TWITCH})
    stores.add(reply["status"]["live_panel"]["data_store_uuid"])
    panel = wait_for(
        lambda: app.status()["live_panel"],
        lambda p: p["loading"] is False and p["web_pid"] and "twitch.tv" in (p["current_url"] or ""),
        "página da Twitch",
    )
    panel_pid = panel["web_pid"]
    probe = wait_for(
        lambda: js(app, "panel", VIDEO_PROBE),
        lambda p: isinstance(p, dict) and p["video"] and p["chat"] and p["video_visible_fraction"] >= 0.95,
        "vídeo e chat da Twitch",
        timeout=40,
    )
    evidence["twitch_default"] = probe
    check(probe["viewport"] == DEFAULT_WIDTH, f"viewport da página = {probe['viewport']} px", checks)
    check(
        probe["video_visible_fraction"] >= 0.95 and probe["video"]["x"] + probe["video"]["w"] <= probe["chat"]["x"] + 1,
        f"largura padrão: vídeo à vista ({probe['video']['w']}×{probe['video']['h']}, {probe['video_visible_fraction']:.0%} das amostras no player) com o chat ao lado (x={probe['chat']['x']}, {probe['chat']['w']} pt)",
        checks,
    )
    panel_origin = probe["time_origin"]

    def same_panel(context: str) -> None:
        now = app.status()["live_panel"]
        origin = js(app, "panel", "performance.timeOrigin")
        check(
            now["web_pid"] == panel_pid and origin == panel_origin and now["panel_url"] == "https://www.twitch.tv/alanzoka",
            f"{context}: a página do painel não recarregou (mesmo PID {panel_pid} e timeOrigin)"
            + ("" if now["web_pid"] == panel_pid and origin == panel_origin else f" — agora PID {now['web_pid']}, timeOrigin {origin} (antes {panel_origin}), {now['panel_url']}"),
            checks,
        )

    print("3. Limites, sem recarregar nada")
    for requested, expected, label in [
        (100, MIN_WIDTH, "abaixo do mínimo"),
        (5000, MAX_WIDTH, "acima do máximo"),
        (640, 640, "640 pt"),
    ]:
        status = app.cmd({"cmd": "set_live_panel_width", "width": requested})
        got = status["live_panel"]["size"]
        check(
            got["width"] == expected and got["preferred_width"] == expected,
            f"divisória solta em {requested} pt ({label}) → {got['width']:.0f} pt",
            checks,
        )
        time.sleep(1.5)
        same_game(f"largura {expected:.0f} pt")
        same_panel(f"largura {expected:.0f} pt")
    probe = js(app, "panel", VIDEO_PROBE)
    evidence["twitch_640"] = probe
    check(
        probe["viewport"] == 640 and probe["video_visible_fraction"] < 0.95,
        f"640 pt (abaixo de 920): o chat cobre parte do vídeo ({probe['video_visible_fraction']:.0%} à vista), como medido",
        checks,
    )
    # Janela que não comporta o máximo: o painel para antes de o jogo ficar abaixo de 360 pt.
    app.resize((1100, 800))
    status = app.cmd({"cmd": "set_live_panel_width", "width": 5000})
    got = status["live_panel"]["size"]
    check(
        got["width"] == got["available_width"] - MIN_GAME_WIDTH < MAX_WIDTH,
        f"janela 1100 pt: máximo {got['width']:.0f} pt, o jogo mantém {MIN_GAME_WIDTH} pt",
        checks,
    )
    app.resize(WIDE_PANEL_WINDOW)
    app.cmd({"cmd": "set_live_panel_width", "width": 640})
    same_game("após mudar a janela")
    same_panel("após mudar a janela")

    print("4. Teclado e Esc na divisória")
    chain = app.status()["live_panel"]["key_view_chain"]
    check(chain[-2:] == ["close_button", "divider"], f"Tab: … → Fechar → divisória → campo ({chain})", checks)
    focus = app.cmd({"cmd": "focus_control", "control": "panel.divider"})
    check(focus["first_responder"] == "panel_divider", "a divisória aceita o foco do teclado", checks)
    app.cmd({"cmd": "post_key", "key": "\uf702"})
    w = wait_for(size, lambda s: s["width"] == 656, "← alarga 16 pt", timeout=5)["width"]
    check(w == 656, "← alarga o painel em 16 pt (640 → 656)", checks)
    app.cmd({"cmd": "post_key", "key": "\uf703", "modifiers": ["option"]})
    w = wait_for(size, lambda s: s["width"] == 592, "Option+→ estreita 64 pt", timeout=5)["width"]
    check(w == 592, "Option+→ estreita em 64 pt (656 → 592)", checks)
    check(size()["divider"]["ax_value"] == "592 pontos", "o valor do VoiceOver acompanha a largura (“592 pontos”)", checks)
    same_game("após o teclado")
    same_panel("após o teclado")
    app.cmd({"cmd": "focus_control", "control": "panel.divider"})
    app.cmd({"cmd": "post_key", "key": "\u001b"})
    closed = wait_for(lambda: app.status()["live_panel"], lambda p: not p["open"], "Esc fecha o painel", timeout=5)
    check(not closed["open"] and closed["web_pid"] is None, "Esc com o foco na divisória fecha o painel e solta a página", checks)
    same_game("após fechar o painel")
    evidence["chosen_width"] = 592


def after_restart(app: IdleHub, state: Path, checks: list[str], evidence: dict[str, Any]) -> None:
    print("5. Largura lembrada após reiniciar")
    db = app.status()["db_path"]
    with sqlite3.connect(db) as conn:
        stored = conn.execute("SELECT value FROM app_state WHERE key = 'live_panel_width'").fetchone()
    check(stored is not None and float(stored[0]) == evidence["chosen_width"], f"app_state.live_panel_width = {stored[0] if stored else None}", checks)
    app.cmd({"cmd": "set_sidebar_mode", "mode": "compact"})
    app.resize(WIDE_PANEL_WINDOW)
    app.cmd({"cmd": "open_live_panel"})
    s = app.status()["live_panel"]["size"]
    evidence["after_restart"] = s
    check(
        s["preferred_width"] == evidence["chosen_width"] and s["width"] == evidence["chosen_width"],
        f"após reiniciar, o painel abre com {s['width']:.0f} pt (a última largura escolhida)",
        checks,
    )
    app.cmd({"cmd": "close_live_panel"})


def main() -> int:
    parser = argparse.ArgumentParser(description="Validação do painel lateral redimensionável")
    parser.add_argument("--bin", required=True, type=Path)
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()
    if not args.bin.exists():
        print(f"Binário não encontrado: {args.bin}", file=sys.stderr)
        return 2
    result = run(args.bin.resolve())
    if args.out:
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(json.dumps(result, indent=2, ensure_ascii=False))
    print(f"\nValidação do painel redimensionável concluída: {len(result['checks'])} verificações.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
