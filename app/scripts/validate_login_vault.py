#!/usr/bin/env python3
"""Validação ponta a ponta do cofre local de logins (#269).

Executa o binário real `idle-hub` (AppKit + WebKit + SQLite + Chaves do macOS) e,
pelo socket de controle, percorre o mesmo caminho do formulário do cofre:

1. Salvar usuário, senha e nota de uma conta de jogo: o item aparece nas Chaves
   do macOS (serviço de teste isolado, conta = id persistente da conta de jogo).
2. Editar sem digitar senha mantém a senha; login novo sem senha é recusado.
3. Reabrir o app: o índice do cofre vem do Keychain (nada no SQLite).
4. Excluir a conta de jogo remove o login associado; excluir só o login mantém a conta.
5. Varredura dos segredos de teste no diretório de estado (SQLite, WAL, socket),
   na saída padrão/erro do processo, em todas as requisições recebidas pelo
   serviço do hub local e no log unificado do macOS (`log show`).

Revelar ou copiar a senha exige autenticação local (Touch ID ou senha do Mac) e
fica no roteiro manual `docs/validation/2026-12-15-cofre-logins.md`.

Uso: python3 scripts/validate_login_vault.py --bin target/release/idle-hub --out <relatorio.json>
"""

from __future__ import annotations

import argparse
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

RUN_ID = uuid.uuid4().hex[:10]
SECRET_USERNAME = f"cofre.usuario.{RUN_ID}@example.com"
SECRET_PASSWORD = f"S3nh@-Cofre-{RUN_ID}"
SECRET_NOTE = f"nota-secreta-{RUN_ID}"
EDITED_USERNAME = f"cofre.editado.{RUN_ID}"
SECRETS = [SECRET_USERNAME, SECRET_PASSWORD, SECRET_NOTE, EDITED_USERNAME]


class HubCapture:
    """Serviço do hub local que registra tudo o que o app envia (qualquer rota)."""

    def __init__(self) -> None:
        self.requests: list[str] = []
        capture = self

        class Handler(BaseHTTPRequestHandler):
            def _record(self) -> None:
                length = int(self.headers.get("Content-Length") or 0)
                body = self.rfile.read(length).decode("utf-8", "replace") if length else ""
                capture.requests.append(f"{self.command} {self.path}\n{self.headers}\n{body}")
                self.send_response(503)
                self.send_header("Content-Length", "0")
                self.end_headers()

            do_GET = do_POST = do_PUT = do_DELETE = _record  # noqa: N815

            def log_message(self, *_args: Any) -> None:
                pass

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_address[1]}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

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
    def __init__(self, binary: Path, state_dir: Path, hub_url: str, services: tuple[str, str]):
        self.sock = state_dir / "control.sock"
        self.cmd_line = [
            str(binary),
            "--state-dir", str(state_dir),
            "--control-socket", str(self.sock),
            "--hub-url", hub_url,
            "--keychain-service", services[0],
            "--login-vault-service", services[1],
            "--skip-activation-for-testing",
            "--no-activate-for-testing",
            "--window-state", "hidden",
        ]
        self.proc: subprocess.Popen[str] | None = None
        self.output = ""

    def __enter__(self) -> "IdleHub":
        if self.sock.exists():
            self.sock.unlink()
        self.proc = subprocess.Popen(
            self.cmd_line, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True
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
            raise AssertionError(f"comando {payload.get('cmd')} falhou: {resp.get('error')}")
        return resp["data"]

    def vault(self) -> dict[str, Any]:
        return self.cmd({"cmd": "status"})["login_vault"]

    def __exit__(self, *_exc: Any) -> None:
        if self.proc and self.proc.poll() is None:
            try:
                send_control(self.sock, {"cmd": "quit"}, timeout=4)
                self.proc.wait(timeout=10)
            except Exception:
                self.proc.kill()
        if self.proc and self.proc.stdout:
            self.output = self.proc.stdout.read()
        time.sleep(1.0)


def keychain_item_exists(service: str, account_id: str) -> bool:
    # Sem -g/-w: consulta só atributos, não lê a senha nem abre diálogo.
    result = subprocess.run(
        ["security", "find-generic-password", "-s", service, "-a", account_id],
        capture_output=True,
        text=True,
    )
    return result.returncode == 0


def delete_keychain_item(service: str, account_id: str) -> None:
    subprocess.run(
        ["security", "delete-generic-password", "-s", service, "-a", account_id],
        capture_output=True,
    )


def files_containing_secrets(root: Path) -> list[str]:
    found = []
    for path in root.rglob("*"):
        if path.is_file():
            content = path.read_bytes()
            if any(secret.encode() in content for secret in SECRETS):
                found.append(str(path.relative_to(root)))
    return found


def unified_log_mentions_secrets(since: str) -> bool | None:
    try:
        result = subprocess.run(
            ["log", "show", "--style", "compact", "--start", since,
             "--predicate", 'process == "idle-hub"'],
            capture_output=True,
            text=True,
            timeout=120,
        )
    except (OSError, subprocess.TimeoutExpired):
        return None
    return any(secret in result.stdout for secret in SECRETS)


def check(cond: bool, message: str, report: list[str]) -> None:
    if not cond:
        raise AssertionError(message)
    report.append(message)
    print(f"  ✓ {message}")


def run(binary: Path) -> dict[str, Any]:
    checks: list[str] = []
    warnings: list[str] = []
    hub = HubCapture()
    services = (
        f"com.idlehub.validate-vault.link.{RUN_ID}",
        f"com.idlehub.validate-vault.login.{RUN_ID}",
    )
    vault_service = services[1]
    started_at = time.strftime("%Y-%m-%d %H:%M:%S")
    outputs: list[str] = []
    account_ids: list[str] = []

    with tempfile.TemporaryDirectory(prefix="idle-hub-cofre-") as tmp:
        state_dir = Path(tmp)
        try:
            print("1. Salvar e editar o login de uma conta")
            with IdleHub(binary, state_dir, hub.url, services) as app:
                main = app.cmd({"cmd": "submit_new_tab", "url": "https://example.com/cofre",
                                "game_name": "Jogo do Cofre", "account_name": "Principal"})
                farm = app.cmd({"cmd": "submit_new_tab", "url": "https://example.com/cofre",
                                "account_name": "Farm"})
                main_id, farm_id = main["account"]["id"], farm["account"]["id"]
                account_ids += [main_id, farm_id]

                opened = app.cmd({"cmd": "open_login_panel", "account_id": main_id})
                check(opened["main_view_mode"] == "login_vault", "🔑 abre o cofre da conta na área principal", checks)
                check(opened["login_vault"]["panel_account_id"] == main_id, "cofre mostra a conta escolhida", checks)

                saved = app.cmd({"cmd": "save_game_login", "account_id": main_id,
                                 "username": SECRET_USERNAME, "password": SECRET_PASSWORD,
                                 "note": SECRET_NOTE})["login_vault"]
                check(main_id in saved["accounts_with_login"] and not saved["feedback_is_error"],
                      "login salvo e conta marcada na sidebar", checks)
                check(keychain_item_exists(vault_service, main_id),
                      "item criado nas Chaves do macOS (serviço do cofre, conta = id da conta de jogo)", checks)
                check(not saved["password_revealed"], "senha continua oculta depois de salvar", checks)

                edited = app.cmd({"cmd": "save_game_login", "account_id": main_id,
                                  "username": EDITED_USERNAME, "note": ""})["login_vault"]
                check(not edited["feedback_is_error"], "editar sem digitar senha mantém a senha salva", checks)

                no_password = app.raw({"cmd": "save_game_login", "account_id": farm_id,
                                       "username": SECRET_USERNAME})
                check(not no_password["ok"] and "senha" in no_password.get("error", ""),
                      "login novo sem senha é recusado", checks)
                check(not keychain_item_exists(vault_service, farm_id), "recusa não cria item no Keychain", checks)

                app.cmd({"cmd": "save_game_login", "account_id": farm_id,
                         "username": SECRET_USERNAME, "password": SECRET_PASSWORD})
                closed = app.cmd({"cmd": "close_login_panel"})
                check(closed["main_view_mode"] != "login_vault" and closed["login_vault"]["panel_account_id"] is None,
                      "fechar o cofre esquece a conta e o formulário", checks)
            outputs.append(app.output)

            print("2. Reabrir o app, excluir conta e excluir login")
            with IdleHub(binary, state_dir, hub.url, services) as app:
                vault = app.vault()
                check(set(vault["accounts_with_login"]) == {main_id, farm_id},
                      "após reabrir, as contas com login vêm do Keychain", checks)
                app.cmd({"cmd": "close_session", "account_id": farm_id})
                deleted = app.cmd({"cmd": "delete_account", "account_id": farm_id})
                check(farm_id not in deleted["status"]["login_vault"]["accounts_with_login"],
                      "excluir a conta de jogo remove o login associado", checks)
                check(not keychain_item_exists(vault_service, farm_id), "item da conta excluída sumiu do Keychain", checks)

                removed = app.cmd({"cmd": "delete_game_login", "account_id": main_id})["login_vault"]
                check(main_id not in removed["accounts_with_login"], "excluir o login tira a marca da conta", checks)
                check(not keychain_item_exists(vault_service, main_id), "item do login excluído sumiu do Keychain", checks)
                status = app.cmd({"cmd": "status"})
                remaining = [acc["id"] for g in status["sidebar_groups"] for acc in g["accounts"]]
                check(main_id in remaining, "excluir só o login mantém a conta de jogo", checks)
            outputs.append(app.output)

            print("3. Segredos fora do SQLite, dos logs e do tráfego do hub")
            check(files_containing_secrets(state_dir) == [],
                  "nenhum segredo no diretório de estado (SQLite, WAL, socket)", checks)
            check(not any(any(s in out for s in SECRETS) for out in outputs),
                  "nenhum segredo na saída padrão/erro do app", checks)
            check(len(hub.requests) > 0, "app conversou com o serviço do hub durante o teste", checks)
            check(not any(any(s in req for s in SECRETS) for req in hub.requests),
                  f"nenhum segredo nas {len(hub.requests)} requisições ao serviço do hub", checks)
            in_log = unified_log_mentions_secrets(started_at)
            if in_log is None:
                warnings.append("log show indisponível: conferir o Console pelo roteiro manual")
            else:
                check(not in_log, "nenhum segredo no log unificado do macOS (log show)", checks)
        finally:
            for account_id in account_ids:
                delete_keychain_item(vault_service, account_id)
            hub.stop()

    return {"binary": str(binary), "checks": checks, "warnings": warnings}


def main() -> int:
    parser = argparse.ArgumentParser(description="Validação do cofre local de logins (#269)")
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
    for warning in result["warnings"]:
        print(f"  ! {warning}")
    print(f"\nValidação do cofre concluída: {len(result['checks'])} verificações.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
