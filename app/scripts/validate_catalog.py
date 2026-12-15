#!/usr/bin/env python3
"""Validação ponta a ponta do catálogo no app (#267, parte 2/2, e #268).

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
4. **Votar no TopIdle** (#268) entrega ao navegador padrão só o link oficial do
   jogo correto (`https://topidle.com/jogo/<id>?votar=1`, sem dado de conta);
   a ficha sem vínculo não oferece a ação; o ranking mensal abre o link oficial.
   O serviço local publica `server/assets/catalog.json` sem alterações, então o
   vínculo verificado é o do catálogo de produção (Foliary).
   O app roda com `--capture-browser-url-for-testing`: registra o link em vez de
   abrir o navegador (a abertura real está no roteiro manual).

Isola o estado em um diretório temporário e usa um serviço de Chaves próprio
(`--keychain-service`) para nunca tocar no vínculo real do Mac. A janela fica
oculta (`--window-state hidden`); a conferência visual está no roteiro manual.

Uso: python3 scripts/validate_catalog.py --bin target/release/idle-hub --out <relatorio.json>
"""

from __future__ import annotations

import argparse
import hashlib
import json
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


def check_topidle(app: "IdleHub", checks: list[str]) -> None:
    cat = app.catalog()
    games = {g["id"]: g for g in cat["snapshot"]["games"]}
    check(games[LINKED_GAME_ID]["topidle_vote_url"] == LINKED_VOTE_URL, "ficha do Foliary expõe o link de votação do próprio jogo", checks)
    check(
        all(games[gid]["topidle_vote_url"] is None for gid in ("evolve-idle", "trimps")),
        "fichas sem vínculo (Evolve Idle, Trimps) não oferecem Votar no TopIdle",
        checks,
    )
    check(cat["topidle_ranking_url"] == TOPIDLE_RANKING_URL, "catálogo expõe o ranking mensal oficial", checks)

    vote = app.cmd({"cmd": "vote_on_topidle", "game_id": LINKED_GAME_ID})
    opened = urlsplit(vote["opened_url"])
    check(vote["opened_url"] == LINKED_VOTE_URL, "Votar no TopIdle entrega ao navegador o link do jogo correto", checks)
    check(
        opened.scheme == "https"
        and opened.netloc == "topidle.com"
        and parse_qsl(opened.query) == [("votar", "1")]
        and not opened.fragment,
        "link de votação sem dados de conta, perfil, dispositivo ou usuário",
        checks,
    )
    no_link = app.raw({"cmd": "vote_on_topidle", "game_id": "evolve-idle"})
    check(not no_link["ok"] and "TopIdle" in no_link.get("error", ""), "votar em jogo sem vínculo é recusado", checks)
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
    app.cmd({"cmd": "open_catalog_panel"})
    ranking = app.cmd({"cmd": "open_topidle_ranking"})
    check(ranking["opened_url"] == TOPIDLE_RANKING_URL, "ranking mensal abre o link oficial do TopIdle", checks)


def run(binary: Path) -> dict[str, Any]:
    checks: list[str] = []
    service = CatalogService()
    keychain_service = f"com.idlehub.validate-catalog.{uuid.uuid4().hex[:8]}"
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

            print("2. Votar no TopIdle e ranking mensal (#268)")
            check_topidle(app, checks)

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
            check(vote["opened_url"] == LINKED_VOTE_URL, "Votar no TopIdle funciona offline a partir da lista salva", checks)

    return {
        "binary": str(binary),
        "catalog_requests": service.requests,
        "checks": checks,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="Validação do catálogo no app (#267, #268)")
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
