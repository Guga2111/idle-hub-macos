#!/usr/bin/env python3
"""Validação ponta a ponta do catálogo no app (#267, parte 2/2, #268 e painel web do TopIdle).

Executa o binário real `idle-hub` (AppKit + WebKit + SQLite) contra um serviço
de catálogo local controlado em `http://127.0.0.1:<porta>/api/v1/catalog`, com
o mesmo formato, `ETag` e `304` do servidor (`server/src/web/api.rs`), e comprova:

1. O app busca o catálogo ao abrir, guarda a versão no SQLite e revalida com
   `If-None-Match` (o serviço responde `304`).
2. **Adicionar conta** pelo catálogo abre o formulário normal de nova aba com a
   URL oficial; a 5ª sessão simultânea do mesmo jogo é bloqueada com a mesma
   mensagem do fluxo manual, e outro jogo do catálogo continua liberado.
3. Com o serviço respondendo `503` ou fora do ar, inclusive após reabrir o app,
   a última lista continua consultável e marcada como possivelmente desatualizada.
4. **Votar no TopIdle** e o **Ranking mensal** abrem no painel lateral, ao lado
   do jogo, só com o link oficial do jogo correto
   (`https://topidle.com/jogo/<id>?votar=1`, sem dado de conta), sem recarregar a
   sessão do jogo; a ficha sem vínculo não oferece a ação. A página carrega de
   verdade no painel (GET público do TopIdle, sem login nem voto).
   O serviço local publica `server/assets/catalog.json` sem alterações, então o
   vínculo verificado é o do catálogo de produção (Foliary).
5. A ação secundária (⌘+clique, `in_browser`, e **Abrir no navegador** do painel)
   entrega o mesmo link validado ao navegador padrão. O app roda com
   `--capture-browser-url-for-testing`: registra o link em vez de abrir o
   navegador (a abertura real está no roteiro manual).
6. O perfil WebKit do painel é distinto dos perfis de jogo (UUID e cookies) e
   persiste entre reinícios do app: um cookie de teste gravado nele continua lá
   depois de reabrir. Esc com o foco no painel fecha o painel e libera a WebView.

Isola o estado em um diretório temporário e usa um serviço de Chaves próprio
(`--keychain-service`) para nunca tocar no vínculo real do Mac. O UUID do perfil
do painel nasce no estado temporário, então o perfil real do painel nunca é
lido; no fim, os perfis WebKit criados pela validação são apagados. A janela
fica oculta (`--window-state hidden`), exceto no passo do Esc; a conferência
visual está no roteiro manual.

Uso: python3 scripts/validate_catalog.py --bin target/release/idle-hub --out <relatorio.json>
"""

from __future__ import annotations

import argparse
import hashlib
import json
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any
from urllib.parse import parse_qsl, urlsplit

# O serviço local publica o próprio catálogo versionado do servidor: a
# validação exercita os vínculos TopIdle que vão para produção.
CATALOG_PATH = Path(__file__).resolve().parents[2] / "server" / "assets" / "catalog.json"
CATALOG = json.loads(CATALOG_PATH.read_text(encoding="utf-8"))
CATALOG_IDS = [game["id"] for game in CATALOG["games"]]
LINKED_GAME_ID = "foliary"
LINKED_GAME_URL = "https://foliary.com.br/"
LINKED_VOTE_URL = "https://topidle.com/jogo/foliary-a-colonia-ganha-vida-ba190b?votar=1"
TOPIDLE_RANKING_URL = "https://topidle.com/jogos-idle-lancados"
PANEL_COOKIE = "idle_hub_painel_e2e"
WEBKIT_STORES = Path.home() / "Library" / "WebKit" / "com.idlehub.macos" / "WebsiteDataStore"
LIMIT_MESSAGE = (
    'Limite de 4 sessões simultâneas atingido para "Evolve Idle" (4/4 ativas). '
    "Encerre uma sessão deste jogo antes de abrir outra."
)


class CatalogService:
    """Serviço de catálogo local com `ETag` forte e modo de falha (`503`)."""

    def __init__(self) -> None:
        self.body = json.dumps(CATALOG, ensure_ascii=False).encode("utf-8")
        self.etag = '"' + hashlib.sha256(self.body).hexdigest() + '"'
        self.fail_with_503 = False
        self.requests: list[dict[str, Any]] = []
        service = self

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self) -> None:  # noqa: N802
                inm = self.headers.get("If-None-Match")
                service.requests.append({"path": self.path, "if_none_match": inm})
                if self.path != "/api/v1/catalog":
                    self.send_response(404)
                    self.end_headers()
                    return
                if service.fail_with_503:
                    self.send_response(503)
                    self.send_header("Content-Type", "text/html")
                    self.end_headers()
                    self.wfile.write(b"<html>503 Service Unavailable</html>")
                    return
                if inm is not None and any(
                    tag.strip().removeprefix("W/") == service.etag for tag in inm.split(",")
                ):
                    self.send_response(304)
                    self.send_header("ETag", service.etag)
                    self.end_headers()
                    return
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("ETag", service.etag)
                self.send_header("Cache-Control", "public, max-age=300")
                self.send_header("Content-Length", str(len(service.body)))
                self.end_headers()
                self.wfile.write(service.body)

            def log_message(self, *_args: Any) -> None:
                pass

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.port = self.server.server_address[1]
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()

    @property
    def url(self) -> str:
        return f"http://127.0.0.1:{self.port}"

    def stop(self) -> None:
        self.server.shutdown()
        self.server.server_close()


def send_control(sock_path: Path, payload: dict[str, Any], timeout: float = 20.0) -> dict[str, Any]:
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
        s.settimeout(timeout)
        s.connect(str(sock_path))
        s.sendall((json.dumps(payload) + "\n").encode("utf-8"))
        chunks: list[bytes] = []
        while True:
            data = s.recv(65536)
            if not data:
                break
            chunks.append(data)
            if b"\n" in data:
                break
    return json.loads(b"".join(chunks).decode("utf-8").strip())


class IdleHub:
    def __init__(self, binary: Path, state_dir: Path, hub_url: str, keychain_service: str):
        self.sock = state_dir / "control.sock"
        self.cmd_line = [
            str(binary),
            "--state-dir", str(state_dir),
            "--control-socket", str(self.sock),
            "--hub-url", hub_url,
            "--keychain-service", keychain_service,
            "--skip-activation-for-testing",
            # A janela aparece (passo do Esc) sem ativar o app nem tirar o foco de quem usa o Mac.
            "--no-activate-for-testing",
            "--scheduling-policy", "none",
            "--window-state", "hidden",
            "--capture-browser-url-for-testing",
        ]
        self.proc: subprocess.Popen[str] | None = None

    def __enter__(self) -> "IdleHub":
        if self.sock.exists():
            self.sock.unlink()
        self.proc = subprocess.Popen(
            self.cmd_line, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True
        )
        deadline = time.monotonic() + 25
        while time.monotonic() < deadline:
            if self.sock.exists():
                try:
                    if send_control(self.sock, {"cmd": "status"}, timeout=3)["ok"]:
                        return self
                except OSError:
                    pass
            time.sleep(0.25)
        raise RuntimeError("socket de controle não respondeu")

    def raw(self, payload: dict[str, Any]) -> dict[str, Any]:
        return send_control(self.sock, payload)

    def cmd(self, payload: dict[str, Any]) -> dict[str, Any]:
        resp = self.raw(payload)
        if not resp.get("ok"):
            raise AssertionError(f"{payload} falhou: {resp}")
        return resp["data"]

    def catalog(self) -> dict[str, Any]:
        return self.cmd({"cmd": "status"})["catalog"]

    def wait_catalog(self, freshness: str, timeout: float = 15.0) -> dict[str, Any]:
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            cat = self.catalog()
            if not cat["refreshing"] and cat["freshness"] == freshness:
                return cat
            time.sleep(0.2)
        raise AssertionError(f"catálogo não chegou a '{freshness}': {self.catalog()}")

    def __exit__(self, *_exc: Any) -> None:
        if self.proc and self.proc.poll() is None:
            try:
                send_control(self.sock, {"cmd": "quit"}, timeout=4)
                self.proc.wait(timeout=10)
            except Exception:
                self.proc.kill()
        time.sleep(1.0)


def check(cond: bool, message: str, report: list[str]) -> None:
    if not cond:
        raise AssertionError(message)
    report.append(message)
    print(f"  ✓ {message}")


def no_account_data(url: str, expected_query: list[tuple[str, str]]) -> bool:
    parts = urlsplit(url)
    return (
        parts.scheme == "https"
        and parts.netloc == "topidle.com"
        and parse_qsl(parts.query) == expected_query
        and not parts.fragment
        and "playerIdentifier" not in url
    )


def all_accounts(status: dict[str, Any]) -> list[dict[str, Any]]:
    return [acc for group in status["sidebar_groups"] for acc in group["accounts"]]


def wait_panel_loaded(app: "IdleHub", panel_url: str, timeout: float = 45.0) -> dict[str, Any]:
    """Espera a página do TopIdle terminar de carregar no painel."""
    deadline = time.monotonic() + timeout
    panel: dict[str, Any] = {}
    while time.monotonic() < deadline:
        panel = app.cmd({"cmd": "status"})["live_panel"]
        current = panel.get("current_url") or ""
        if (
            panel["panel_url"] == panel_url
            and panel["loading"] is False
            and urlsplit(current).netloc == "topidle.com"
        ):
            return panel
        time.sleep(0.3)
    raise AssertionError(f"painel não carregou {panel_url}: {panel}")


def captured(app: "IdleHub") -> list[str]:
    return app.cmd({"cmd": "status"})["captured_browser_urls"]


def check_topidle(app: "IdleHub", checks: list[str], evidence: dict[str, Any]) -> None:
    cat = app.catalog()
    games = {g["id"]: g for g in cat["snapshot"]["games"]}
    check(games[LINKED_GAME_ID]["topidle_vote_url"] == LINKED_VOTE_URL, "ficha do Foliary expõe o link de votação do próprio jogo", checks)
    check(
        all(games[gid]["topidle_vote_url"] is None for gid in ("evolve-idle", "trimps")),
        "fichas sem vínculo (Evolve Idle, Trimps) não oferecem Votar no TopIdle",
        checks,
    )
    check(cat["topidle_ranking_url"] == TOPIDLE_RANKING_URL, "catálogo expõe o ranking mensal oficial", checks)

    # Sessão de jogo aberta antes do painel: precisa continuar a mesma depois dele.
    form = app.cmd({"cmd": "add_account_from_catalog", "game_id": LINKED_GAME_ID})
    check(form["main_view_mode"] == "new_tab", "Adicionar conta do Foliary abre o formulário de nova aba", checks)
    add = app.cmd({"cmd": "add_account_from_catalog", "game_id": LINKED_GAME_ID, "submit": True})
    check(
        add["prefill"] == {"url": LINKED_GAME_URL, "game_name": "Foliary"}
        and add["account"]["url"] == LINKED_GAME_URL
        and add["group"]["name"] == "Foliary",
        "Adicionar conta do Foliary abre a URL oficial no grupo Foliary",
        checks,
    )
    game_id = add["account"]["id"]

    def game_session() -> dict[str, Any]:
        return next(a for a in all_accounts(app.cmd({"cmd": "status"})) if a["id"] == game_id)

    deadline = time.monotonic() + 20
    while not game_session().get("web_content_pid") and time.monotonic() < deadline:
        time.sleep(0.3)
    before = game_session()

    app.cmd({"cmd": "open_catalog_panel"})
    vote = app.cmd({"cmd": "vote_on_topidle", "game_id": LINKED_GAME_ID})
    check(
        vote["opened_in"] == "panel" and vote["opened_url"] == LINKED_VOTE_URL,
        "Votar no TopIdle abre no painel lateral o link do jogo correto",
        checks,
    )
    check(
        no_account_data(vote["opened_url"], [("votar", "1")]),
        "link de votação no painel sem dados de conta, perfil, dispositivo ou usuário",
        checks,
    )
    panel = wait_panel_loaded(app, LINKED_VOTE_URL)
    check(
        panel["open"] and panel["page_kind"] == "topidle" and panel["title"] == "TopIdle · Votação de Foliary",
        f"página de votação carregada no painel ({panel['current_url']})",
        checks,
    )
    after = game_session()
    check(
        after["has_webview"]
        and after["webview_instance_id"] == before["webview_instance_id"]
        and after["web_content_pid"] == before["web_content_pid"],
        "abrir o painel não recarrega nem troca a sessão do jogo (mesma WebView e mesmo WebContent)",
        checks,
    )
    panel_uuid = panel["data_store_uuid"]
    game_uuids = {a["data_store_uuid"] for a in all_accounts(app.cmd({"cmd": "status"}))}
    check(
        bool(panel_uuid) and panel_uuid not in game_uuids and panel["web_pid"] not in (None, 0, before["web_content_pid"]),
        "painel usa perfil WebKit e processo próprios, distintos dos perfis de jogo",
        checks,
    )
    evidence["panel_data_store_uuid"] = panel_uuid
    evidence.setdefault("game_stores_seen", set()).update(game_uuids)
    evidence["game_data_store_uuids"] = sorted(game_uuids)
    evidence["panel_after_vote"] = panel

    browser_vote = app.cmd({"cmd": "vote_on_topidle", "game_id": LINKED_GAME_ID, "in_browser": True})
    check(
        browser_vote["opened_in"] == "browser"
        and browser_vote["opened_url"] == LINKED_VOTE_URL
        and captured(app)[-1] == LINKED_VOTE_URL,
        "⌘+clique em Votar no TopIdle entrega o mesmo link validado ao navegador padrão",
        checks,
    )
    check(
        app.cmd({"cmd": "status"})["live_panel"]["panel_url"] == LINKED_VOTE_URL,
        "a ação secundária não troca a página do painel",
        checks,
    )
    button = app.cmd({"cmd": "open_web_panel_in_browser"})
    check(
        captured(app)[-1] == LINKED_VOTE_URL and "navegador padrão" in button["live_status"],
        "Abrir no navegador do painel entrega o link validado da votação ao navegador padrão",
        checks,
    )

    no_link = app.raw({"cmd": "vote_on_topidle", "game_id": "evolve-idle"})
    check(not no_link["ok"] and "TopIdle" in no_link.get("error", ""), "votar em jogo sem vínculo é recusado", checks)

    app.cmd({"cmd": "open_catalog_panel"})
    ranking = app.cmd({"cmd": "open_topidle_ranking"})
    check(
        ranking["opened_in"] == "panel" and ranking["opened_url"] == TOPIDLE_RANKING_URL,
        "Ranking mensal abre no painel lateral o link oficial do TopIdle",
        checks,
    )
    panel = wait_panel_loaded(app, TOPIDLE_RANKING_URL)
    check(
        panel["title"] == "TopIdle · Ranking mensal" and no_account_data(panel["panel_url"], []),
        f"ranking mensal carregado no painel ({panel['current_url']})",
        checks,
    )
    check(panel["data_store_uuid"] == panel_uuid, "votação e ranking usam o mesmo perfil do painel", checks)
    browser_ranking = app.cmd({"cmd": "open_topidle_ranking", "in_browser": True})
    check(
        browser_ranking["opened_in"] == "browser" and captured(app)[-1] == TOPIDLE_RANKING_URL,
        "⌘+clique no Ranking mensal entrega o link oficial ao navegador padrão",
        checks,
    )

    probe = app.cmd({"cmd": "web_panel_cookie_for_testing", "name": PANEL_COOKIE, "value": "persistente"})
    by_kind = {p["kind"]: p for p in probe["profiles"] if p["kind"] == "web_panel"}
    games_probe = [p for p in probe["profiles"] if p["kind"] == "game"]
    check(
        by_kind["web_panel"]["has_cookie"]
        and by_kind["web_panel"]["session_only"] is False
        and by_kind["web_panel"]["data_store_uuid"] == panel_uuid,
        "cookie de teste persistente (não de sessão) gravado no perfil do painel",
        checks,
    )
    check(
        len(games_probe) >= 1 and not any(p["has_cookie"] for p in games_probe),
        f"cookie do painel ausente nos {len(games_probe)} perfis de jogo abertos",
        checks,
    )
    evidence["cookie_probe_first_run"] = probe


def check_escape_closes_panel(app: "IdleHub", checks: list[str]) -> None:
    """Esc real (fila de eventos do app) com o foco no campo do painel fecha o painel."""
    app.cmd({"cmd": "trigger_dock_reopen"})
    time.sleep(0.5)
    focus = app.cmd({"cmd": "focus_control", "control": "panel.url"})
    check(focus["first_responder"] == "panel_url_field", "foco do teclado chega ao campo do painel", checks)
    app.cmd({"cmd": "post_key", "key": "\u001b"})
    deadline = time.monotonic() + 5
    panel = app.cmd({"cmd": "status"})["live_panel"]
    while panel["open"] and time.monotonic() < deadline:
        time.sleep(0.2)
        panel = app.cmd({"cmd": "status"})["live_panel"]
    check(
        not panel["open"] and not panel["webview_loaded"] and panel["web_pid"] is None,
        "Esc com o foco no painel fecha o painel e libera a WebView",
        checks,
    )
    app.cmd({"cmd": "trigger_window_close_button"})


def remove_validation_stores(uuids: set[str]) -> list[str]:
    """Apaga só os perfis WebKit criados por esta validação (UUIDs do estado temporário)."""
    removed: list[str] = []
    if not WEBKIT_STORES.is_dir():
        return removed
    wanted = {u.lower() for u in uuids if u}
    for entry in WEBKIT_STORES.iterdir():
        if entry.is_dir() and entry.name.lower() in wanted:
            shutil.rmtree(entry, ignore_errors=True)
            removed.append(entry.name)
    return removed


def run(binary: Path) -> dict[str, Any]:
    checks: list[str] = []
    evidence: dict[str, Any] = {}
    created_stores: set[str] = set()
    service = CatalogService()
    keychain_service = f"com.idlehub.validate-catalog.{uuid.uuid4().hex[:8]}"
    try:
        run_steps(binary, service, keychain_service, checks, evidence, created_stores)
    finally:
        # Perfis WebKit desta validação (painel e jogos), mesmo se algo falhar.
        created_stores.add(evidence.get("panel_data_store_uuid", ""))
        created_stores |= evidence.pop("game_stores_seen", set())
        evidence["removed_webkit_stores"] = remove_validation_stores(created_stores)
    return {
        "binary": str(binary),
        "catalog_requests": service.requests,
        "checks": checks,
        "evidence": evidence,
    }


def run_steps(
    binary: Path,
    service: CatalogService,
    keychain_service: str,
    checks: list[str],
    evidence: dict[str, Any],
    created_stores: set[str],
) -> None:
    with tempfile.TemporaryDirectory(prefix="idle-hub-catalog-") as tmp:
        state_dir = Path(tmp)

        print("1. Primeira abertura com o serviço disponível")
        with IdleHub(binary, state_dir, service.url, keychain_service) as app:
            cat = app.wait_catalog("current")
            snap = cat["snapshot"]
            check(snap["version"] == CATALOG["version"], "versão do catálogo gravada no SQLite", checks)
            check([g["id"] for g in snap["games"]] == CATALOG_IDS, f"lista com os {len(CATALOG_IDS)} jogos de server/assets/catalog.json", checks)
            check(snap["etag"] == service.etag, "ETag do serviço guardado com a cópia local", checks)
            check(service.requests[0]["if_none_match"] is None, "primeira consulta sem If-None-Match", checks)

            app.cmd({"cmd": "open_catalog_panel"})
            cat = app.wait_catalog("current")
            check(service.requests[-1]["if_none_match"] == service.etag, "ao abrir o painel, revalida com If-None-Match", checks)
            check(cat["snapshot"]["checked_at"] >= cat["snapshot"]["fetched_at"], "304 mantém a lista e registra a confirmação", checks)
            status = app.cmd({"cmd": "status"})
            check(status["main_view_mode"] == "catalog", "painel do catálogo visível na área principal", checks)

            print("2. Votar no TopIdle e ranking mensal no painel lateral (#268)")
            check_topidle(app, checks, evidence)
            print("2b. Esc fecha o painel")
            check_escape_closes_panel(app, checks)

            print("3. Adicionar conta pelo catálogo e limite por jogo")
            opened = app.cmd({"cmd": "add_account_from_catalog", "game_id": "evolve-idle"})
            check(opened["main_view_mode"] == "new_tab", "Adicionar conta abre o formulário normal de nova aba", checks)
            for idx in range(1, 5):
                data = app.cmd({
                    "cmd": "add_account_from_catalog",
                    "game_id": "evolve-idle",
                    "account_name": f"Catálogo {idx}",
                    "submit": True,
                })
                check(
                    data["account"]["url"] == "https://pmotschmann.github.io/Evolve/"
                    and data["group"]["name"] == "Evolve Idle",
                    f"conta {idx}/4 aberta com a URL oficial no grupo Evolve Idle",
                    checks,
                )
            fifth = app.raw({
                "cmd": "add_account_from_catalog",
                "game_id": "evolve-idle",
                "account_name": "Catálogo 5",
                "submit": True,
            })
            check(not fifth["ok"] and fifth.get("error") == LIMIT_MESSAGE, "5ª conta bloqueada com a mesma mensagem do limite", checks)
            manual = app.raw({
                "cmd": "submit_new_tab",
                "url": "https://pmotschmann.github.io/Evolve/",
                "account_name": "Manual 5",
            })
            check(not manual["ok"] and manual.get("error") == LIMIT_MESSAGE, "aba manual do mesmo jogo recebe a mesma mensagem", checks)
            trimps = app.cmd({"cmd": "add_account_from_catalog", "game_id": "trimps", "submit": True})
            check(trimps["group"]["name"] == "Trimps", "outro jogo do catálogo continua liberado", checks)

            print("4. Serviço respondendo 503")
            service.fail_with_503 = True
            app.cmd({"cmd": "refresh_catalog"})
            cat = app.wait_catalog("unavailable")
            check(cat["snapshot"]["version"] == CATALOG["version"], "com 503 a última lista continua consultável", checks)
            service.fail_with_503 = False
            created_stores |= {a["data_store_uuid"] for a in all_accounts(app.cmd({"cmd": "status"}))}

        panel_uuid = evidence["panel_data_store_uuid"]
        created_stores.add(panel_uuid)
        on_disk = WEBKIT_STORES.is_dir() and any(
            e.name.lower() == panel_uuid.lower() for e in WEBKIT_STORES.iterdir()
        )
        check(on_disk, f"perfil do painel gravado em disco ({WEBKIT_STORES}/<{panel_uuid}>)", checks)

        print("5. App reaberto com o serviço fora do ar")
        service.stop()
        with IdleHub(binary, state_dir, service.url, keychain_service) as app:
            app.cmd({"cmd": "open_catalog_panel"})
            cat = app.wait_catalog("unavailable")
            check(cat["snapshot"] is not None and len(cat["snapshot"]["games"]) == len(CATALOG_IDS), "após reabrir offline, a lista salva é exibida", checks)
            check(bool(cat["unavailable_reason"]), "motivo da indisponibilidade registrado para o aviso discreto", checks)
            data = app.cmd({"cmd": "add_account_from_catalog", "game_id": "trimps", "submit": True})
            check(data["group"]["name"] == "Trimps", "Adicionar conta funciona offline a partir da lista salva", checks)
            vote = app.cmd({"cmd": "vote_on_topidle", "game_id": LINKED_GAME_ID})
            check(
                vote["opened_in"] == "panel" and vote["opened_url"] == LINKED_VOTE_URL,
                "Votar no TopIdle funciona offline a partir da lista salva",
                checks,
            )
            wait_panel_loaded(app, LINKED_VOTE_URL)
            # O WebKit só carrega os cookies gravados de um perfil quando a sessão de
            # rede dele sobe (a primeira página): a leitura vem depois de abrir o painel,
            # como acontece com o login do usuário.
            probe = app.cmd({"cmd": "web_panel_cookie_for_testing", "name": PANEL_COOKIE})
            panel_probe = next(p for p in probe["profiles"] if p["kind"] == "web_panel")
            games_probe = [p for p in probe["profiles"] if p["kind"] == "game"]
            check(
                panel_probe["data_store_uuid"] == panel_uuid,
                "após reabrir, o painel usa o mesmo perfil (mesmo UUID)",
                checks,
            )
            check(
                panel_probe["has_cookie"] and panel_probe["value"] == "persistente",
                "cookie de teste do painel sobrevive ao reinício do app (login guardado)",
                checks,
            )
            check(
                len(games_probe) >= 1 and not any(p["has_cookie"] for p in games_probe),
                "após reabrir, o cookie do painel continua fora dos perfis de jogo",
                checks,
            )
            evidence["cookie_probe_after_restart"] = probe
            created_stores |= {a["data_store_uuid"] for a in all_accounts(app.cmd({"cmd": "status"}))}


def main() -> int:
    parser = argparse.ArgumentParser(description="Validação do catálogo e do painel do TopIdle no app")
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
    print(f"\nValidação do catálogo concluída: {len(result['checks'])} verificações.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
