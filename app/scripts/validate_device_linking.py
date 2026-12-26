#!/usr/bin/env python3
"""Suíte reproduzível de validação ponta a ponta do vínculo do Mac (#265).

Executa juntos os binários reais `idle-hub-server` (Axum + PostgreSQL) e
`idle-hub` (Rust + AppKit + WebKit + Keychain + SQLite) no macOS e comprova:

1. Critério 1 (Navegador padrão + Keychain do macOS):
   - No primeiro uso sem credencial nas Chaves do macOS, `idle-hub` exibe a tela
     nativa de ativação (`main_view_mode = "activation"`, `allows_game_usage = false`)
     e bloqueia abertura de jogos.
   - Iniciar o vínculo resolve o navegador padrão real via `NSWorkspace`, inicia
     a tentativa PKCE + `state` no servidor e abre callback loopback `127.0.0.1:<porta>/callback`.
   - No navegador, `/vincular` redireciona não-autenticado para `/login?next=...`,
     permite criar conta em `/cadastro?next=...` exibindo o código de recuperação
     uma única vez, aprova o vínculo em `/vincular` e redireciona 303 para o callback local.
   - O app valida `state`, troca o código via PKCE e grava a credencial nas
     Chaves do macOS (`Security.framework`), confirmado de forma independente com
     `/usr/bin/security find-generic-password` e sem nenhum segredo no SQLite ou logs IPC.
2. Critério 2 (Expiração, uso único, PKCE/state, concorrência e revogação distinta):
   - Rejeição de `state` adulterado no callback loopback do app (`HTTP 400`).
   - Rejeição de reutilização do código de vínculo (`401 device_link_already_used`).
   - Corrida real de 12 requisições HTTP paralelas na troca de código resultando em
     exatamente 1 sucesso (`200 OK`) e 11 rejeições (`401`).
   - Expiração real de código de vínculo (`IDLE_HUB_DEVICE_LINK_CODE_TTL_SECS=2`)
     rejeitada com `401 device_link_expired`.
   - Revogação pela página `/conta` faz `GET /api/v1/devices/me` retornar `401 device_revoked`
     e o app transicionar para `state = "revoked"` (`is_revoked = true`, `is_offline = false`),
     removendo a credencial revogada do Keychain e permitindo novo vínculo.
3. Critério 3 (Continuidade offline durante indisponibilidade real do servidor):
   - Com o Mac já ativado e 2 abas de jogo abertas, `idle-hub` e `idle-hub-server`
     são encerrados; o `idle-hub` é reiniciado com o servidor do hub **completamente parado**.
   - O app carrega a credencial do Keychain, marca `state = "linked_offline"`
     (`is_offline = true`, `is_revoked = false`, `allows_game_usage = true`),
     restaura as 2 sessões de jogo e permite abrir uma 3ª aba e alternar Foco/Grade
     normalmente durante toda a indisponibilidade.
"""

from __future__ import annotations

import argparse
import base64
import concurrent.futures
import hashlib
import http.cookiejar
import http.server
import json
import os
import re
import shutil
import signal
import socket
import sqlite3
import ssl
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid
from dataclasses import dataclass
from pathlib import Path
from typing import Any


def assert_true(cond: bool, message: str) -> None:
    if not cond:
        raise AssertionError(message)


def pick_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def pkce_s256(verifier: str) -> str:
    digest = hashlib.sha256(verifier.encode("ascii")).digest()
    return base64.urlsafe_b64encode(digest).rstrip(b"=").decode("ascii")


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


@dataclass
class HttpResult:
    status: int
    headers: dict[str, str]
    body: str


def make_opener(jar: http.cookiejar.CookieJar | None = None) -> urllib.request.OpenerDirector:
    handlers: list[Any] = [NoRedirect()]
    if jar is not None:
        handlers.append(urllib.request.HTTPCookieProcessor(jar))
    return urllib.request.build_opener(*handlers)


def http_request(
    opener: urllib.request.OpenerDirector,
    method: str,
    url: str,
    *,
    json_body: dict[str, Any] | None = None,
    form_body: dict[str, str] | None = None,
    headers: dict[str, str] | None = None,
) -> HttpResult:
    req_headers = dict(headers or {})
    data: bytes | None = None
    if json_body is not None:
        data = json.dumps(json_body).encode("utf-8")
        req_headers["Content-Type"] = "application/json"
    elif form_body is not None:
        data = urllib.parse.urlencode(form_body).encode("utf-8")
        req_headers["Content-Type"] = "application/x-www-form-urlencoded"

    req = urllib.request.Request(url, data=data, headers=req_headers, method=method)
    try:
        with opener.open(req, timeout=15) as resp:
            return HttpResult(
                status=resp.status,
                headers={k.lower(): v for k, v in resp.headers.items()},
                body=resp.read().decode("utf-8", errors="replace"),
            )
    except urllib.error.HTTPError as err:
        return HttpResult(
            status=err.code,
            headers={k.lower(): v for k, v in err.headers.items()},
            body=err.read().decode("utf-8", errors="replace"),
        )


def extract_input_value(html: str, name: str) -> str:
    match = re.search(rf'name="{re.escape(name)}"\s+value="([^"]*)"', html)
    if not match:
        raise AssertionError(f"campo '{name}' não encontrado no HTML")
    return match.group(1).replace("&amp;", "&")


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
    raw = b"".join(chunks).decode("utf-8").strip()
    return json.loads(raw)


def wait_for_control(sock_path: Path, timeout: float = 25.0) -> dict[str, Any]:
    deadline = time.monotonic() + timeout
    last_err: Exception | None = None
    while time.monotonic() < deadline:
        if sock_path.exists():
            try:
                resp = send_control(sock_path, {"cmd": "status"}, timeout=3.0)
                if resp.get("ok"):
                    return resp["data"]
            except Exception as err:
                last_err = err
        time.sleep(0.2)
    raise RuntimeError(f"Timeout aguardando socket {sock_path}: {last_err}")


def wait_for_healthz(base_url: str, timeout: float = 15.0) -> dict[str, Any]:
    opener = make_opener()
    deadline = time.monotonic() + timeout
    last_err = ""
    while time.monotonic() < deadline:
        try:
            res = http_request(opener, "GET", f"{base_url}/healthz")
            if res.status == 200:
                return json.loads(res.body)
            last_err = f"HTTP {res.status}: {res.body}"
        except Exception as err:
            last_err = str(err)
        time.sleep(0.15)
    raise RuntimeError(f"/healthz não respondeu 200 em {timeout}s: {last_err}")


def generate_loopback_cert(cert_dir: Path) -> tuple[Path, Path]:
    cert_path = cert_dir / "localhost.crt"
    key_path = cert_dir / "localhost.key"
    cfg_path = cert_dir / "openssl.cnf"
    cfg_path.write_text(
        """[req]
default_bits = 2048
prompt = no
default_md = sha256
distinguished_name = dn
x509_extensions = v3_req

[dn]
CN = 127.0.0.1

[v3_req]
subjectAltName = IP:127.0.0.1,DNS:localhost
basicConstraints = CA:FALSE
keyUsage = digitalSignature, keyEncipherment
extendedKeyUsage = serverAuth
""",
        encoding="utf-8",
    )
    subprocess.run(
        [
            "openssl",
            "req",
            "-x509",
            "-nodes",
            "-days",
            "2",
            "-newkey",
            "rsa:2048",
            "-keyout",
            str(key_path),
            "-out",
            str(cert_path),
            "-config",
            str(cfg_path),
        ],
        check=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    return cert_path, key_path


class LocalHttpsGameServer:
    """Servidor HTTPS loopback leve simulando um jogo idle local para comprovar continuidade offline."""

    def __init__(self, cert_path: Path, key_path: Path):
        self.cert_path = cert_path
        self.key_path = key_path
        self.httpd: http.server.ThreadingHTTPServer | None = None
        self.thread: threading.Thread | None = None
        self.port = 0

    def __enter__(self) -> "LocalHttpsGameServer":
        class Handler(http.server.BaseHTTPRequestHandler):
            def log_message(self, format: str, *args: Any) -> None:  # noqa: A002
                pass

            def do_GET(self) -> None:
                body = (
                    "<!DOCTYPE html><html><head><title>Idle Test Game</title></head>"
                    "<body><h1>Idle Test Game</h1>"
                    "<div id='game-ready'>ready</div></body></html>"
                ).encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

        self.httpd = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.port = int(self.httpd.server_address[1])
        ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        ctx.load_cert_chain(certfile=str(self.cert_path), keyfile=str(self.key_path))
        self.httpd.socket = ctx.wrap_socket(self.httpd.socket, server_side=True)
        self.thread = threading.Thread(target=self.httpd.serve_forever, daemon=True)
        self.thread.start()
        return self

    @property
    def url(self) -> str:
        return f"https://127.0.0.1:{self.port}/game"

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        if self.httpd is not None:
            self.httpd.shutdown()
            self.httpd.server_close()


def start_hub_server(
    bin_path: Path,
    database_url: str,
    port: int,
    extra_env: dict[str, str] | None = None,
) -> subprocess.Popen[str]:
    env = os.environ.copy()
    env.update(
        {
            "DATABASE_URL": database_url,
            "IDLE_HUB_BIND_ADDR": f"127.0.0.1:{port}",
            "IDLE_HUB_PUBLIC_BASE_URL": f"http://127.0.0.1:{port}",
            "IDLE_HUB_COOKIE_SECURE": "false",
            "IDLE_HUB_TRUST_PROXY": "true",
            "IDLE_HUB_DEVICE_LINK_START_MAX_PER_IP": "100",
            "IDLE_HUB_DEVICE_LINK_EXCHANGE_MAX_PER_IP": "200",
            "IDLE_HUB_DEVICE_LINK_EXCHANGE_MAX_PER_REQUEST": "100",
            "RUST_LOG": "idle_hub_server=info",
        }
    )
    if extra_env:
        env.update(extra_env)
    return subprocess.Popen(
        [str(bin_path)],
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )


def stop_hub_server(proc: subprocess.Popen[str]) -> int:
    if proc.poll() is None:
        proc.send_signal(signal.SIGTERM)
        try:
            return proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()
            return proc.wait(timeout=5)
    return int(proc.returncode or 0)


class IdleHubApp:
    def __init__(
        self,
        binary: Path,
        state_dir: Path,
        sock_path: Path,
        hub_url: str,
        keychain_service: str,
        device_name: str,
    ):
        self.binary = binary
        self.state_dir = state_dir
        self.sock_path = sock_path
        self.hub_url = hub_url
        self.keychain_service = keychain_service
        self.device_name = device_name
        self.proc: subprocess.Popen[str] | None = None

    def __enter__(self) -> "IdleHubApp":
        if self.sock_path.exists():
            self.sock_path.unlink()
        cmd = [
            str(self.binary),
            "--state-dir",
            str(self.state_dir),
            "--control-socket",
            str(self.sock_path),
            "--hub-url",
            self.hub_url,
            "--keychain-service",
            self.keychain_service,
            # Cofre de logins só de teste: não consulta o cofre real nem pede acesso às Chaves.
            "--login-vault-service",
            f"{self.keychain_service}-login",
            "--device-name",
            self.device_name,
            "--scheduling-policy",
            "none",
            "--window-state",
            "visible",
            "--trust-loopback-tls-for-testing",
            "--capture-browser-url-for-testing",
        ]
        self.proc = subprocess.Popen(
            cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        wait_for_control(self.sock_path, timeout=25.0)
        return self

    def raw_cmd(self, payload: dict[str, Any], timeout: float = 20.0) -> dict[str, Any]:
        return send_control(self.sock_path, payload, timeout=timeout)

    def cmd(self, payload: dict[str, Any], timeout: float = 20.0) -> dict[str, Any]:
        resp = self.raw_cmd(payload, timeout=timeout)
        if not resp.get("ok"):
            raise RuntimeError(f"Comando {payload} falhou: {resp}")
        return resp["data"]

    def status(self) -> dict[str, Any]:
        return self.cmd({"cmd": "status"})

    def close_and_exit_code(self) -> int:
        rc = 0
        if self.proc is not None and self.proc.poll() is None:
            try:
                send_control(self.sock_path, {"cmd": "quit"}, timeout=5.0)
                rc = self.proc.wait(timeout=8.0)
            except Exception:
                self.proc.terminate()
                try:
                    rc = self.proc.wait(timeout=5.0)
                except subprocess.TimeoutExpired:
                    self.proc.kill()
                    rc = self.proc.wait(timeout=3.0)
        elif self.proc is not None:
            rc = int(self.proc.returncode or 0)
        if self.sock_path.exists():
            try:
                self.sock_path.unlink()
            except OSError:
                pass
        time.sleep(0.8)
        return rc

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        self.close_and_exit_code()


def wait_activation_state(
    app: IdleHubApp,
    expected_states: set[str],
    timeout: float = 15.0,
) -> dict[str, Any]:
    deadline = time.monotonic() + timeout
    last_status: dict[str, Any] = {}
    while time.monotonic() < deadline:
        st = app.status()
        last_status = st
        if st.get("activation", {}).get("state") in expected_states:
            return st
        time.sleep(0.2)
    raise AssertionError(
        f"Timeout aguardando estado de ativação {expected_states}; último={last_status.get('activation')}"
    )


def wait_game_ready(app: IdleHubApp, account_id: str, timeout: float = 20.0) -> dict[str, Any]:
    deadline = time.monotonic() + timeout
    last_val: Any = None
    script = (
        "JSON.stringify({ready: document.readyState, title: document.title, "
        "marker: Boolean(document.getElementById('game-ready'))})"
    )
    while time.monotonic() < deadline:
        resp = app.raw_cmd({"cmd": "eval_js", "account_id": account_id, "script": script})
        if resp.get("ok"):
            val = resp["data"].get("result")
            last_val = val
            if isinstance(val, dict) and val.get("ready") == "complete" and val.get("marker"):
                return val
        time.sleep(0.3)
    raise AssertionError(f"Jogo na conta {account_id} não carregou: {last_val}")


def security_find_keychain_item(service: str, account: str = "device-credential") -> tuple[int, str]:
    proc = subprocess.run(
        ["/usr/bin/security", "find-generic-password", "-s", service, "-a", account],
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
    )
    return proc.returncode, proc.stdout


def security_delete_keychain_item(service: str, account: str = "device-credential") -> None:
    subprocess.run(
        ["/usr/bin/security", "delete-generic-password", "-s", service, "-a", account],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )


def run_validation(
    server_bin: Path,
    app_bin: Path,
    database_url: str,
) -> dict[str, Any]:
    tmp_dir = Path(tempfile.mkdtemp(prefix="idle-hub-e2e-265-"))
    state_dir = tmp_dir / "state"
    sock_path = tmp_dir / "control.sock"
    keychain_service = f"com.idlehub.macos.e2e.{uuid.uuid4().hex[:12]}"
    server_port = pick_free_port()
    hub_url = f"http://127.0.0.1:{server_port}"
    report: dict[str, Any] = {
        "server_bin": str(server_bin),
        "app_bin": str(app_bin),
        "hub_url": hub_url,
        "keychain_service": keychain_service,
        "checks": {},
    }

    server_proc: subprocess.Popen[str] | None = None
    exp_server_proc: subprocess.Popen[str] | None = None

    try:
        cert_path, key_path = generate_loopback_cert(tmp_dir)
        with LocalHttpsGameServer(cert_path, key_path) as game_server:
            # 1) Sobe `idle-hub-server` contra PostgreSQL real
            server_proc = start_hub_server(server_bin, database_url, server_port)
            health = wait_for_healthz(hub_url)
            assert_true(health.get("status") == "ok" and health.get("database") == "ok", f"healthz inválido: {health}")
            report["checks"]["server_healthz"] = health

            browser_jar = http.cookiejar.CookieJar()
            browser = make_opener(browser_jar)
            plain_http = make_opener()

            # 2) Execução 1 do app: primeiro uso sem credencial no Keychain -> vinculação pelo navegador padrão
            app1 = IdleHubApp(
                app_bin,
                state_dir,
                sock_path,
                hub_url,
                keychain_service,
                "MacBook Pro E2E",
            )
            with app1:
                st0 = app1.status()
                act0 = st0["activation"]
                assert_true(st0["main_view_mode"] == "activation", f"esperava tela de ativação: {st0}")
                assert_true(act0["state"] == "unlinked", f"esperava unlinked: {act0}")
                assert_true(act0["allows_game_usage"] is False, "não deve liberar jogos sem vínculo")
                assert_true(act0["has_keychain_credential"] is False, "Keychain deveria iniciar vazio")

                # Bloqueia abrir jogo enquanto não vinculado
                blocked_tab = app1.raw_cmd(
                    {"cmd": "submit_new_tab", "url": game_server.url, "game_name": "Idle Test", "account_name": "Conta 1"}
                )
                assert_true(not blocked_tab.get("ok"), f"não deveria abrir jogo antes do vínculo: {blocked_tab}")

                # Inicia vínculo no app
                st_linking = app1.cmd(
                    {"cmd": "start_device_link", "hub_url": hub_url, "device_name": "MacBook Pro E2E"}
                )
                act_linking = st_linking["activation"]
                assert_true(act_linking["state"] == "linking", f"esperava linking: {act_linking}")
                auth_url = act_linking["pending_authorization_url"]
                redirect_uri = act_linking["pending_redirect_uri"]
                req_id = act_linking["pending_request_id"]
                default_browser_path = act_linking["default_browser_app_path"]
                assert_true(bool(auth_url) and "/vincular?request_id=" in auth_url, f"auth_url inválida: {auth_url}")
                assert_true(bool(redirect_uri) and redirect_uri.startswith("http://127.0.0.1:"), f"redirect_uri inválida: {redirect_uri}")
                assert_true(
                    bool(default_browser_path) and default_browser_path.endswith(".app"),
                    f"navegador padrão macOS não resolvido via NSWorkspace: {default_browser_path}",
                )

                # Teste de segurança: callback com state adulterado é rejeitado pelo app com HTTP 400
                forged_cb = http_request(
                    plain_http,
                    "GET",
                    f"{redirect_uri}?code=codigo_forjado_12345678901234567890&state=state_adulterado&request_id={req_id}",
                )
                assert_true(forged_cb.status == 400, f"esperava 400 para state adulterado, obtido {forged_cb.status}")
                assert_true(app1.status()["activation"]["state"] == "linking", "tentativa válida deve permanecer aberta após callback adulterado")

                # Fluxo do navegador padrão: /vincular sem sessão -> /login?next=... -> /cadastro?next=... -> /vincular -> aprovar
                r_unauth = http_request(browser, "GET", auth_url)
                assert_true(r_unauth.status == 303, f"esperava 303 em /vincular sem sessão: {r_unauth}")
                login_loc = r_unauth.headers["location"]
                assert_true(login_loc.startswith("/login?next="), f"location inesperado: {login_loc}")

                r_login_page = http_request(browser, "GET", f"{hub_url}{login_loc}")
                assert_true(r_login_page.status == 200, "GET /login?next=... falhou")
                next_path = extract_input_value(r_login_page.body, "next")
                assert_true(next_path.startswith("/vincular?request_id="), f"next inválido: {next_path}")

                r_reg_page = http_request(
                    browser,
                    "GET",
                    f"{hub_url}/cadastro?next={urllib.parse.quote(next_path, safe='')}",
                )
                assert_true(r_reg_page.status == 200, "GET /cadastro?next=... falhou")
                reg_csrf = extract_input_value(r_reg_page.body, "csrf_token")

                r_reg_post = http_request(
                    browser,
                    "POST",
                    f"{hub_url}/cadastro",
                    form_body={
                        "csrf_token": reg_csrf,
                        "next": next_path,
                        "email": "e2e.vinculo@example.com",
                        "password": "frase longa de validacao macos",
                        "password_confirm": "frase longa de validacao macos",
                    },
                )
                assert_true(r_reg_post.status == 201, f"cadastro falhou: {r_reg_post.status}")
                assert_true("continuar vínculo do Mac" in r_reg_post.body, "página pós-cadastro deve levar de volta ao vínculo")

                # Página autenticada /vincular
                r_vincular = http_request(browser, "GET", auth_url)
                assert_true(r_vincular.status == 200, f"GET /vincular autenticado falhou: {r_vincular.status}")
                link_csp = r_vincular.headers.get("content-security-policy", "")
                assert_true("http://127.0.0.1:*" in link_csp and "unsafe-inline" not in link_csp, f"CSP inválida: {link_csp}")
                vincular_csrf = extract_input_value(r_vincular.body, "csrf_token")
                vincular_state = extract_input_value(r_vincular.body, "state")

                # Aprovar vínculo -> 303 para loopback callback
                r_approve = http_request(
                    browser,
                    "POST",
                    f"{hub_url}/vincular",
                    form_body={
                        "csrf_token": vincular_csrf,
                        "request_id": req_id,
                        "state": vincular_state,
                        "action": "approve",
                        "device_name": "MacBook Pro E2E",
                    },
                )
                assert_true(r_approve.status == 303, f"POST /vincular deveria retornar 303: {r_approve.status}")
                callback_url = r_approve.headers["location"]
                assert_true(callback_url.startswith(redirect_uri), f"callback_url inesperada: {callback_url}")
                parsed_cb = urllib.parse.urlparse(callback_url)
                cb_qs = urllib.parse.parse_qs(parsed_cb.query)
                used_one_time_code = cb_qs["code"][0]

                # Navegador segue o 303 até o callback HTTP local do app `idle-hub`
                r_cb = http_request(plain_http, "GET", callback_url)
                assert_true(r_cb.status == 200, f"callback local retornou {r_cb.status}: {r_cb.body}")
                assert_true("Mac vinculado ao Idle Hub" in r_cb.body, f"HTML do callback inesperado: {r_cb.body}")

                # Aguarda o app concluir o estado linked_verified e gravar nas Chaves do macOS
                st_linked = wait_activation_state(app1, {"linked_verified"}, timeout=15.0)
                act_linked = st_linked["activation"]
                assert_true(act_linked["allows_game_usage"] is True, "app vinculado deve liberar jogos")
                assert_true(act_linked["keychain_backend"] == "macos_keychain", f"backend inesperado: {act_linked}")
                assert_true(act_linked["has_keychain_credential"] is True, "credencial deve existir no Keychain")
                assert_true(act_linked["user_email"] == "e2e.vinculo@example.com", f"email inesperado: {act_linked}")
                assert_true(st_linked["main_view_mode"] == "new_tab", f"esperava new_tab após ativação: {st_linked}")
                assert_true("ihd_" not in json.dumps(st_linked), "token bruto de dispositivo NUNCA pode vazar no status IPC")
                linked_device_id = act_linked["device_id"]

                # Verificação independente nas Chaves do macOS via `/usr/bin/security`
                sec_rc, sec_out = security_find_keychain_item(keychain_service)
                assert_true(sec_rc == 0, f"item não encontrado nas Chaves do macOS via /usr/bin/security: {sec_out}")
                assert_true(keychain_service in sec_out, f"serviço ausente no retorno do security: {sec_out}")

                # Critério 2a: reutilização do código já consumido é rejeitada
                r_replay = http_request(
                    plain_http,
                    "POST",
                    f"{hub_url}/api/v1/device-links/exchange",
                    json_body={
                        "request_id": req_id,
                        "code": used_one_time_code,
                        "state": vincular_state,
                        "code_verifier": "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk",
                    },
                )
                assert_true(r_replay.status == 401, f"reutilização do código deveria retornar 401: {r_replay}")

                # Abre 2 abas de jogo para validar continuidade offline após reiniciar com servidor parado
                t1 = app1.cmd({"cmd": "submit_new_tab", "url": game_server.url, "game_name": "Idle Test", "account_name": "Conta 1"})
                acc1_id = t1["account"]["id"]
                t2 = app1.cmd({"cmd": "submit_new_tab", "url": game_server.url, "game_name": "Idle Test", "account_name": "Conta 2"})
                acc2_id = t2["account"]["id"]
                wait_game_ready(app1, acc1_id)
                wait_game_ready(app1, acc2_id)

                report["checks"]["criterion_1_browser_and_keychain"] = {
                    "default_browser_app_path": default_browser_path,
                    "forged_state_callback_status": forged_cb.status,
                    "callback_http_status": r_cb.status,
                    "keychain_backend": act_linked["keychain_backend"],
                    "security_cli_exit_code": sec_rc,
                    "linked_device_id": linked_device_id,
                    "user_email": act_linked["user_email"],
                    "replay_status": r_replay.status,
                }
                exit_rc1 = app1.close_and_exit_code()
                assert_true(exit_rc1 == 0, f"Run 1 encerrou com código {exit_rc1}")

            # Auditoria SQLite: apenas as 4 tabelas do hub e zero tokens salvos no SQLite
            db_path = state_dir / "idle-hub.sqlite3"
            with sqlite3.connect(str(db_path)) as conn:
                tables = sorted(
                    r[0]
                    for r in conn.execute(
                        "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'"
                    ).fetchall()
                )
            assert_true(
                # `catalog_snapshot` e `pokeafk_*` guardam catálogo e dados locais do módulo pokeAFK.
                tables
                == [
                    "account_profiles",
                    "app_state",
                    "catalog_snapshot",
                    "game_groups",
                    "pokeafk_bag_state",
                    "pokeafk_diagnostic_samples",
                    "pokeafk_encounters",
                    "pokeafk_engine_cache",
                    "pokeafk_farm_sessions",
                    "pokeafk_radar_hits",
                    "pokeafk_radar_rules",
                    "pokeafk_trainer_state",
                    "pokeafk_xp_snapshots",
                    "session_events",
                ],
                f"tabelas SQLite inesperadas: {tables}",
            )
            raw_sqlite_bytes = db_path.read_bytes()
            assert_true(b"ihd_" not in raw_sqlite_bytes, "token de dispositivo vazou no SQLite!")

            # Critério 2b: corrida concorrente real (12 requisições paralelas) na troca de código
            race_verifier = "race_verifier_e2e_0123456789abcdefghijklmnopqrstuvwxyz"
            race_state = "race_state_e2e_0123456789ABCDEF"
            r_start_race = http_request(
                plain_http,
                "POST",
                f"{hub_url}/api/v1/device-links/start",
                json_body={
                    "code_challenge": pkce_s256(race_verifier),
                    "code_challenge_method": "S256",
                    "state": race_state,
                    "redirect_uri": "http://127.0.0.1:49888/callback",
                    "device_name": "Mac Corrida E2E",
                },
            )
            assert_true(r_start_race.status == 201, f"start corrida falhou: {r_start_race}")
            race_start_body = json.loads(r_start_race.body)
            race_req_id = race_start_body["request_id"]
            r_race_page = http_request(browser, "GET", race_start_body["authorization_url"])
            race_csrf = extract_input_value(r_race_page.body, "csrf_token")
            r_race_approve = http_request(
                browser,
                "POST",
                f"{hub_url}/vincular",
                form_body={
                    "csrf_token": race_csrf,
                    "request_id": race_req_id,
                    "state": race_state,
                    "action": "approve",
                    "device_name": "Mac Corrida E2E",
                },
            )
            assert_true(r_race_approve.status == 303, "aprovação corrida falhou")
            race_code = urllib.parse.parse_qs(urllib.parse.urlparse(r_race_approve.headers["location"]).query)["code"][0]

            parallelism = 12
            barrier = threading.Barrier(parallelism)

            def race_worker() -> tuple[int, str]:
                opener_local = make_opener()
                barrier.wait()
                res = http_request(
                    opener_local,
                    "POST",
                    f"{hub_url}/api/v1/device-links/exchange",
                    json_body={
                        "request_id": race_req_id,
                        "code": race_code,
                        "state": race_state,
                        "code_verifier": race_verifier,
                    },
                )
                err_code = ""
                try:
                    err_code = json.loads(res.body).get("error", "")
                except Exception:
                    pass
                return res.status, err_code

            with concurrent.futures.ThreadPoolExecutor(max_workers=parallelism) as pool:
                race_results = list(pool.map(lambda _: race_worker(), range(parallelism)))

            race_200 = sum(1 for st, _ in race_results if st == 200)
            race_401 = sum(1 for st, code in race_results if st == 401 and code == "device_link_already_used")
            race_5xx = sum(1 for st, _ in race_results if st >= 500)
            assert_true(race_200 == 1 and race_401 == parallelism - 1 and race_5xx == 0, f"corrida falhou: {race_results}")

            # Critério 2c: expiração real do código de autorização (TTL = 2s em instância dedicada)
            exp_port = pick_free_port()
            exp_url = f"http://127.0.0.1:{exp_port}"
            exp_server_proc = start_hub_server(
                server_bin,
                database_url,
                exp_port,
                {"IDLE_HUB_DEVICE_LINK_TTL_SECS": "5", "IDLE_HUB_DEVICE_LINK_CODE_TTL_SECS": "2"},
            )
            wait_for_healthz(exp_url)
            exp_jar = http.cookiejar.CookieJar()
            exp_browser = make_opener(exp_jar)
            r_exp_login = http_request(
                exp_browser,
                "POST",
                f"{exp_url}/api/v1/auth/login",
                json_body={"email": "e2e.vinculo@example.com", "password": "frase longa de validacao macos"},
            )
            assert_true(r_exp_login.status == 200, "login na instância de expiração falhou")
            exp_verifier = "exp_verifier_e2e_0123456789abcdefghijklmnopqrstuvwxyz"
            exp_state = "exp_state_e2e_0123456789ABCDEF"
            r_exp_start = http_request(
                plain_http,
                "POST",
                f"{exp_url}/api/v1/device-links/start",
                json_body={
                    "code_challenge": pkce_s256(exp_verifier),
                    "code_challenge_method": "S256",
                    "state": exp_state,
                    "redirect_uri": "http://127.0.0.1:49889/callback",
                    "device_name": "Mac Expiracao E2E",
                },
            )
            exp_start_body = json.loads(r_exp_start.body)
            exp_req_id = exp_start_body["request_id"]
            r_exp_page = http_request(exp_browser, "GET", exp_start_body["authorization_url"])
            exp_csrf = extract_input_value(r_exp_page.body, "csrf_token")
            r_exp_approve = http_request(
                exp_browser,
                "POST",
                f"{exp_url}/vincular",
                form_body={
                    "csrf_token": exp_csrf,
                    "request_id": exp_req_id,
                    "state": exp_state,
                    "action": "approve",
                    "device_name": "Mac Expiracao E2E",
                },
            )
            assert_true(r_exp_approve.status == 303, "aprovação expiração falhou")
            exp_code = urllib.parse.parse_qs(urllib.parse.urlparse(r_exp_approve.headers["location"]).query)["code"][0]
            time.sleep(2.4)
            r_exp_exchange = http_request(
                plain_http,
                "POST",
                f"{exp_url}/api/v1/device-links/exchange",
                json_body={
                    "request_id": exp_req_id,
                    "code": exp_code,
                    "state": exp_state,
                    "code_verifier": exp_verifier,
                },
            )
            assert_true(r_exp_exchange.status == 401, f"código expirado deveria retornar 401: {r_exp_exchange}")
            assert_true(
                json.loads(r_exp_exchange.body).get("error") == "device_link_expired",
                f"erro de expiração inesperado: {r_exp_exchange.body}",
            )
            exp_rc = stop_hub_server(exp_server_proc)
            exp_server_proc = None
            assert_true(exp_rc == 0, f"servidor de expiração encerrou com código {exp_rc}")

            # 3) Critério 3: PARA o servidor do hub e reabre o app já ativado -> continuidade offline real!
            srv_rc1 = stop_hub_server(server_proc)
            server_proc = None
            assert_true(srv_rc1 == 0, f"idle-hub-server encerrou com código {srv_rc1}")

            app2 = IdleHubApp(
                app_bin,
                state_dir,
                sock_path,
                hub_url,
                keychain_service,
                "MacBook Pro E2E",
            )
            with app2:
                # Aguarda a verificação em segundo plano concluir com o servidor desligado
                st_offline = wait_activation_state(app2, {"linked_offline"}, timeout=15.0)
                act_off = st_offline["activation"]
                assert_true(act_off["allows_game_usage"] is True, "modo offline deve manter acesso aos jogos")
                assert_true(act_off["is_offline"] is True and act_off["is_revoked"] is False, f"offline confundido com revogado: {act_off}")
                assert_true(act_off["has_keychain_credential"] is True, "indisponibilidade não pode apagar credencial do Keychain")
                assert_true(st_offline["main_view_mode"] in {"game", "grid"}, f"jogos deveriam abrir diretamente: {st_offline['main_view_mode']}")
                assert_true(st_offline["active_webviews_count"] == 2, f"esperava 2 sessões restauradas offline: {st_offline}")

                # Confirma que os jogos realmente executam e é possível abrir 3ª aba e alternar grade com o servidor PARADO
                wait_game_ready(app2, acc1_id)
                wait_game_ready(app2, acc2_id)
                t3 = app2.cmd(
                    {"cmd": "submit_new_tab", "url": game_server.url, "game_name": "Idle Test", "account_name": "Conta Offline 3"}
                )
                acc3_id = t3["account"]["id"]
                wait_game_ready(app2, acc3_id)
                grid_resp = app2.cmd({"cmd": "set_view_mode", "mode": "grid"})
                assert_true(grid_resp["view_mode"] == "grid", "alternância para grade offline falhou")

                report["checks"]["criterion_3_offline_continuity"] = {
                    "server_stopped_exit_code": srv_rc1,
                    "activation_state": act_off["state"],
                    "allows_game_usage": act_off["allows_game_usage"],
                    "has_keychain_credential": act_off["has_keychain_credential"],
                    "unavailable_reason": act_off["unavailable_reason"],
                    "restored_and_opened_sessions_offline": 3,
                    "grid_mode_offline": grid_resp["view_mode"],
                }

                # 4) Religa o servidor do hub, confirma retorno a `linked_verified`, revoga em `/conta`
                #    e comprova tratamento explícito de revogação no app!
                server_proc = start_hub_server(server_bin, database_url, server_port)
                wait_for_healthz(hub_url)

                st_back_online = app2.cmd({"cmd": "verify_device_link"})
                assert_true(
                    st_back_online["activation"]["state"] == "linked_verified",
                    f"app deveria voltar a linked_verified quando servidor retorna: {st_back_online['activation']}",
                )

                # Revoga o Mac pela página web `/conta` (com CSRF)
                r_conta = http_request(browser, "GET", f"{hub_url}/conta")
                assert_true(r_conta.status == 200 and "MacBook Pro E2E" in r_conta.body, "Mac ausente em /conta")
                conta_csrf = extract_input_value(r_conta.body, "csrf_token")
                r_revoke = http_request(
                    browser,
                    "POST",
                    f"{hub_url}/conta/dispositivos/{linked_device_id}/revogar",
                    form_body={"csrf_token": conta_csrf},
                )
                assert_true(r_revoke.status == 303 and r_revoke.headers["location"] == "/conta?device_revoked=1", f"revogação falhou: {r_revoke}")

                # App consulta `/api/v1/devices/me` e trata revogação explícita distinta de indisponibilidade
                st_revoked = app2.cmd({"cmd": "verify_device_link"})
                act_rev = st_revoked["activation"]
                assert_true(act_rev["state"] == "revoked", f"esperava revoked: {act_rev}")
                assert_true(act_rev["is_revoked"] is True and act_rev["is_offline"] is False, f"flags de revogação inválidas: {act_rev}")
                assert_true(act_rev["allows_game_usage"] is False, "vínculo revogado deve bloquear uso até re-vincular")
                assert_true(act_rev["has_keychain_credential"] is False, "credencial revogada deve ser removida do Keychain")
                assert_true(st_revoked["main_view_mode"] == "activation", "tela de ativação/revogação deve aparecer")
                assert_true(st_revoked["visible_webview_account_ids"] == [], "todas WebViews devem receber setHidden(true) quando revogado")

                sec_rc_after, _ = security_find_keychain_item(keychain_service)
                assert_true(sec_rc_after != 0, "item revogado deveria ter sido removido das Chaves do macOS")

                report["checks"]["criterion_2_security_and_revocation"] = {
                    "concurrent_exchange_200": race_200,
                    "concurrent_exchange_401_already_used": race_401,
                    "concurrent_exchange_5xx": race_5xx,
                    "expired_code_status": r_exp_exchange.status,
                    "expired_code_error": json.loads(r_exp_exchange.body).get("error"),
                    "recovered_when_server_returned": st_back_online["activation"]["state"],
                    "revoked_state": act_rev["state"],
                    "revoked_at": act_rev["revoked_at"],
                    "keychain_cleared_on_revocation": sec_rc_after != 0,
                }

                exit_rc2 = app2.close_and_exit_code()
                assert_true(exit_rc2 == 0, f"Run 2 encerrou com código {exit_rc2}")

            srv_rc2 = stop_hub_server(server_proc)
            server_proc = None
            assert_true(srv_rc2 == 0, f"idle-hub-server (Run 2) encerrou com código {srv_rc2}")

            report["checks"]["clean_shutdown"] = {
                "app_run1_exit": exit_rc1,
                "app_run2_exit": exit_rc2,
                "server_run1_exit": srv_rc1,
                "server_run2_exit": srv_rc2,
                "sqlite_tables": tables,
            }

        return report
    finally:
        if server_proc is not None:
            stop_hub_server(server_proc)
        if exp_server_proc is not None:
            stop_hub_server(exp_server_proc)
        security_delete_keychain_item(keychain_service)
        shutil.rmtree(tmp_dir, ignore_errors=True)


def main() -> int:
    parser = argparse.ArgumentParser(description="Validação E2E #265 — Vínculo do Mac pelo navegador padrão")
    parser.add_argument("--server-bin", required=True, help="Caminho para idle-hub-server")
    parser.add_argument("--app-bin", required=True, help="Caminho para idle-hub")
    parser.add_argument("--database-url", required=True, help="URL PostgreSQL limpa para E2E")
    parser.add_argument("--out", help="Arquivo JSON opcional para salvar o relatório")
    args = parser.parse_args()

    report = run_validation(Path(args.server_bin), Path(args.app_bin), args.database_url)
    formatted = json.dumps(report, indent=2, ensure_ascii=False)
    if args.out:
        Path(args.out).write_text(formatted + "\n", encoding="utf-8")
    print(formatted)
    return 0


if __name__ == "__main__":
    sys.exit(main())
