#!/usr/bin/env python3
"""Validação ponta a ponta da página do canal ao vivo no painel lateral.

Executa o binário real `idle-hub` (AppKit + WebKit + SQLite), com um jogo aberto
(Evolve Idle), e comprova:

1. **Abrir canal** carrega no painel a página oficial completa do canal da Twitch
   e da Kick (com chat), construída do canal validado (o link colado tem caixa
   alta, query e fragmento, que não passam para a página), no perfil persistente
   do painel, separado do perfil do jogo. O jogo não recarrega: mesmo
   `webview_instance_id` e mesmo PID de WebContent antes e depois.
2. **Assistir** continua carregando só o player oficial.
3. A ação secundária usa o navegador padrão: ⌘+clique em **Abrir canal** e em
   **Assistir** (`in_browser`) e o botão **Abrir no navegador**, inclusive como
   recurso depois de a página interna falhar (o WebContent do painel encerrado
   com `kill -9`). O app roda com `--capture-browser-url-for-testing`: registra
   o link em vez de abrir o navegador.
4. Teclado: Tab vai do campo para **Abrir canal**; Return no campo aciona
   **Abrir canal**; Esc com o foco em **Abrir canal** fecha o painel.
5. Fechar o painel libera a WebView e o processo WebContent dela (o PID deixa de
   existir), e o jogo continua o mesmo.

Não faz login nem toca dados reais: `--state-dir` temporário, serviço de Chaves
próprio e, no fim, apaga os perfis WebKit criados pela validação (painel e jogo,
identificados pelos UUIDs do estado temporário). As páginas dos canais são GET
públicos. A janela fica oculta, exceto no passo do teclado.

Uso: python3 scripts/validate_live_channel_page.py --bin target/release/idle-hub --out <relatorio.json>
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import tempfile
import time
import uuid
from pathlib import Path
from typing import Any, Callable
from urllib.parse import urlsplit

sys.path.insert(0, str(Path(__file__).resolve().parent))
from validate_catalog import IdleHub, all_accounts, check, remove_validation_stores  # noqa: E402

GAME_URL = "https://pmotschmann.github.io/Evolve/"
# Hub inexistente: o catálogo falha em silêncio; nada aqui depende dele.
UNUSED_HUB_URL = "http://127.0.0.1:9"

CHANNELS = [
    {
        "service": "Twitch",
        "pasted": "https://WWW.Twitch.tv/Alanzoka?referrer=raid#chat",
        "page_url": "https://www.twitch.tv/alanzoka",
        "player_url": "https://player.twitch.tv/?channel=alanzoka&parent=twitch.tv&player=popout",
        "label": "Twitch · alanzoka",
        "domain": "twitch.tv",
    },
    {
        "service": "Kick",
        "pasted": "kick.com/GMHikaru/?utm_source=x",
        "page_url": "https://kick.com/gmhikaru",
        "player_url": "https://player.kick.com/gmhikaru?autoplay=true",
        "label": "Kick · gmhikaru",
        "domain": "kick.com",
    },
]


def on_domain(url: str | None, domain: str) -> bool:
    host = (urlsplit(url or "").hostname or "").lower()
    return urlsplit(url or "").scheme == "https" and (host == domain or host.endswith("." + domain))


def pid_alive(pid: int) -> bool:
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    return True


def wait_for(fetch: Callable[[], dict[str, Any]], ready: Callable[[dict[str, Any]], bool], what: str, timeout: float = 45.0) -> dict[str, Any]:
    deadline = time.monotonic() + timeout
    value = fetch()
    while time.monotonic() < deadline:
        if ready(value):
            return value
        time.sleep(0.3)
        value = fetch()
    raise AssertionError(f"tempo esgotado esperando {what}: {value}")


def run(binary: Path) -> dict[str, Any]:
    checks: list[str] = []
    evidence: dict[str, Any] = {}
    created_stores: set[str] = set()
    keychain_service = f"com.idlehub.validate-live-page.{uuid.uuid4().hex[:8]}"
    try:
        with tempfile.TemporaryDirectory(prefix="idle-hub-live-page-") as tmp:
            with IdleHub(binary, Path(tmp), UNUSED_HUB_URL, keychain_service) as app:
                run_steps(app, checks, evidence, created_stores)
    finally:
        evidence["removed_webkit_stores"] = remove_validation_stores(created_stores)
    return {"binary": str(binary), "checks": checks, "evidence": evidence}


def run_steps(app: IdleHub, checks: list[str], evidence: dict[str, Any], created_stores: set[str]) -> None:
    def status() -> dict[str, Any]:
        return app.cmd({"cmd": "status"})

    def panel() -> dict[str, Any]:
        return status()["live_panel"]

    def captured() -> list[str]:
        return status()["captured_browser_urls"]

    print("1. Jogo aberto antes do painel")
    add = app.cmd({"cmd": "submit_new_tab", "url": GAME_URL, "game_name": "Evolve Idle", "account_name": "Live page"})
    game_id = add["account"]["id"]

    def game() -> dict[str, Any]:
        return next(a for a in all_accounts(status()) if a["id"] == game_id)

    before = wait_for(game, lambda g: bool(g.get("web_content_pid")), "WebContent do jogo")
    created_stores.add(before["data_store_uuid"])
    evidence["game_before"] = {k: before[k] for k in ("webview_instance_id", "web_content_pid", "data_store_uuid")}
    check(before["web_content_pid"] > 0, f"jogo aberto (WebContent PID {before['web_content_pid']})", checks)

    def same_game(context: str) -> None:
        now = game()
        check(
            now["webview_instance_id"] == before["webview_instance_id"]
            and now["web_content_pid"] == before["web_content_pid"]
            and pid_alive(before["web_content_pid"]),
            f"{context}: o jogo não recarregou (mesma WebView e mesmo PID {before['web_content_pid']})",
            checks,
        )

    panel_pids: list[int] = []
    for channel in CHANNELS:
        name = channel["service"]
        print(f"2. {name}: Abrir canal no painel")
        reply = app.cmd({"cmd": "open_live_channel_page", "url": channel["pasted"]})
        check(reply["status"]["live_panel"]["open"], f"{name}: Abrir canal abre o painel lateral", checks)
        loaded = wait_for(
            panel,
            lambda p: p["panel_url"] == channel["page_url"] and p["loading"] is False and on_domain(p["current_url"], channel["domain"]),
            f"página do canal da {name}",
        )
        evidence[f"{name.lower()}_page"] = loaded
        check(
            loaded["page_kind"] == "live_page" and loaded["channel"] == channel["label"],
            f"{name}: o painel mostra a página do canal ({channel['label']})",
            checks,
        )
        check(
            loaded["panel_url"] == channel["page_url"],
            f"{name}: URL construída do canal validado ({channel['page_url']}), sem a query/fragmento colados",
            checks,
        )
        check(
            on_domain(loaded["current_url"], channel["domain"]) and loaded["playback_failed"] is False,
            f"{name}: página carregada no domínio oficial ({loaded['current_url']})",
            checks,
        )
        check(
            bool(loaded["web_pid"]) and loaded["web_pid"] != before["web_content_pid"],
            f"{name}: WebContent próprio do painel (PID {loaded['web_pid']})",
            checks,
        )
        check(
            loaded["data_store_uuid"] and loaded["data_store_uuid"] != before["data_store_uuid"],
            f"{name}: perfil persistente do painel, separado do perfil do jogo",
            checks,
        )
        created_stores.add(loaded["data_store_uuid"])
        panel_pids.append(loaded["web_pid"])
        same_game(f"{name} no painel")

        print(f"3. {name}: ação secundária no navegador padrão")
        app.cmd({"cmd": "open_live_channel_page", "url": channel["pasted"], "in_browser": True})
        check(
            captured()[-1] == channel["page_url"] and panel()["panel_url"] == channel["page_url"],
            f"{name}: ⌘+clique em Abrir canal entrega {channel['page_url']} ao navegador e mantém o painel",
            checks,
        )
        app.cmd({"cmd": "open_live_in_browser", "url": channel["pasted"]})
        check(
            captured()[-1] == channel["page_url"],
            f"{name}: Abrir no navegador entrega a página oficial do canal ao navegador padrão",
            checks,
        )

        print(f"4. {name}: Assistir (só o player)")
        app.cmd({"cmd": "play_live_channel", "url": channel["pasted"]})
        player = wait_for(
            panel,
            lambda p: p["panel_url"] == channel["player_url"] and p["loading"] is False and p["web_pid"],
            f"player da {name}",
        )
        check(
            player["page_kind"] == "live_player" and player["playback_failed"] is False,
            f"{name}: Assistir continua carregando só o player ({channel['player_url']})",
            checks,
        )
        before_capture = len(captured())
        app.cmd({"cmd": "play_live_channel", "url": channel["pasted"], "in_browser": True})
        urls = captured()
        check(
            len(urls) == before_capture + 1 and urls[-1] == channel["page_url"],
            f"{name}: ⌘+clique em Assistir também abre o canal no navegador padrão",
            checks,
        )
        same_game(f"{name} no player")

    print("5. Recurso do navegador quando a página interna falha")
    kick = CHANNELS[1]
    app.cmd({"cmd": "open_live_channel_page", "url": kick["page_url"]})
    loaded = wait_for(panel, lambda p: p["panel_url"] == kick["page_url"] and p["loading"] is False and p["web_pid"], "página da Kick")
    os.kill(loaded["web_pid"], 9)  # só o WebContent do painel desta instância de teste
    failed = wait_for(panel, lambda p: p["playback_failed"] is True, "falha da página interna", timeout=10)
    evidence["failure_status"] = failed["status_text"]
    check(
        "Abrir no navegador" in (failed["status_text"] or ""),
        f"falha da página interna oferece Abrir no navegador (“{failed['status_text']}”)",
        checks,
    )
    app.cmd({"cmd": "open_web_panel_in_browser"})
    check(captured()[-1] == kick["page_url"], "Abrir no navegador após a falha entrega o canal ao navegador padrão", checks)
    same_game("após a falha do painel")

    print("6. Teclado: Tab, Return e Esc")
    app.cmd({"cmd": "trigger_dock_reopen"})
    time.sleep(0.5)
    twitch = CHANNELS[0]
    app.cmd({"cmd": "open_live_channel_page", "url": twitch["pasted"]})
    focus = app.cmd({"cmd": "focus_control", "control": "panel.url"})
    check(focus["first_responder"] == "panel_url_field", "foco chega ao campo do canal", checks)
    # Com o Acesso Total pelo Teclado do macOS desligado (padrão), o Tab pula botões:
    # a ordem é conferida na cadeia de nextKeyView, que vale quando ele está ligado.
    chain = panel()["key_view_chain"]
    evidence["key_view_chain"] = chain
    check(
        chain == ["url_field", "channel_button", "play_button", "browser_button", "close_button", "divider"],
        f"ordem do Tab: campo → Abrir canal → Assistir → Abrir no navegador → Fechar → divisória ({chain})",
        checks,
    )
    app.cmd({"cmd": "play_live_channel", "url": twitch["pasted"]})
    wait_for(panel, lambda p: p["page_kind"] == "live_player", "player antes do Return")
    app.cmd({"cmd": "focus_control", "control": "panel.url"})
    app.cmd({"cmd": "post_key", "key": "\r"})
    entered = wait_for(panel, lambda p: p["page_kind"] == "live_page" and p["panel_url"] == twitch["page_url"], "Return no campo")
    check(entered["page_kind"] == "live_page", "Return no campo aciona Abrir canal (página com chat)", checks)
    loaded = wait_for(panel, lambda p: p["loading"] is False and p["web_pid"], "página da Twitch")
    closing_pid = loaded["web_pid"]
    focus = app.cmd({"cmd": "focus_control", "control": "panel.channel"})
    check(focus["first_responder"] == "panel_channel_button", "foco em Abrir canal", checks)

    print("7. Esc fecha o painel e libera o WebContent")
    app.cmd({"cmd": "post_key", "key": "\u001b"})
    closed = wait_for(panel, lambda p: not p["open"], "painel fechado", timeout=5)
    check(
        not closed["open"] and not closed["webview_loaded"] and closed["web_pid"] is None,
        "Esc com o foco em Abrir canal fecha o painel e solta a WebView",
        checks,
    )
    deadline = time.monotonic() + 10
    while pid_alive(closing_pid) and time.monotonic() < deadline:
        time.sleep(0.2)
    check(not pid_alive(closing_pid), f"WebContent do painel (PID {closing_pid}) encerrado ao fechar", checks)
    evidence["released_panel_pids"] = [pid for pid in [*panel_pids, closing_pid] if not pid_alive(pid)]
    same_game("após fechar o painel")
    app.cmd({"cmd": "trigger_window_close_button"})
    evidence["captured_browser_urls"] = captured()


def main() -> int:
    parser = argparse.ArgumentParser(description="Validação da página do canal ao vivo no painel lateral")
    parser.add_argument("--bin", required=True, type=Path)
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()
    if not args.bin.exists():
        print(f"Binário não encontrado: {args.bin}", file=sys.stderr)
        return 2
    result = run(args.bin)
    if args.out:
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(json.dumps(result, indent=2, ensure_ascii=False))
    print(f"\nValidação da página do canal concluída: {len(result['checks'])} verificações.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
