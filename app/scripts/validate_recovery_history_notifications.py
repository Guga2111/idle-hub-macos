#!/usr/bin/env python3
"""Suíte reproduzível de validação end-to-end do Idle Hub (#263).

Executa o binário real Rust + AppKit + WebKit + SQLite (`idle-hub`) contra um
servidor HTTPS local controlado (com certificado loopback efêmero) e comprova:

1. Critério 1 (Recuperação espaçada + histórico SQLite + mesmo perfil):
   - Falha controlada HTTP 503 gera reconexão automática espaçada na mesma WKWebView
     e mesmo WKWebsiteDataStore UUID (preservando cookie, localStorage e IndexedDB)
     e grava disconnected -> reconnect_attempt -> recovered em session_events.
   - Encerramento real do processo com.apple.WebKit.WebContent (SIGKILL) aciona
     webViewWebContentProcessDidTerminate e recupera automaticamente na mesma conta.
2. Critério 2 (Cancelamento ao encerrar + notificações macOS em esgotamento e login):
   - Encerrar uma sessão com tentativa pendente cancela o timer imediatamente, grava
     reconnect_cancelled e nunca recarrega a sessão encerrada.
   - Esgotar todas as tentativas marca attention_required (reconnect_exhausted), grava
     no SQLite e dispara notificação do macOS (sem tentativas extras).
   - Redirecionamento para /login (com query secreta sanitizada) e HTTP 401 disparam
     login_required + notificação do macOS sem loop de reload, e voltam a active após
     re-autenticação.
3. Critério 3 (Retomada após suspensão NSWorkspaceDidWakeNotification):
   - Postar NSWorkspaceDidWakeNotification no workspace notification center reavalia
     todas as sessões ativas: mantém sessão saudável intacta (sem reload), inicia
     recuperação na sessão que caiu durante a suspensão e alerta login_required na
     sessão cuja autenticação expirou.
4. Interface nativa de histórico (⌘Y / Esc), persistência SQLite entre reinícios e
   verificação de UNUserNotificationCenter em bundle .app vs fallback fora de .app.
"""

from __future__ import annotations

import argparse
import http.server
import json
import os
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
from pathlib import Path
from typing import Any

TEST_KEYCHAIN_SERVICE = "com.idlehub.macos.recovery263-test"
TEST_LOGIN_VAULT_SERVICE = "com.idlehub.macos.recovery263-test-login"


def assert_true(cond: bool, message: str) -> None:
    if not cond:
        raise AssertionError(message)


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


class ControlledGameServer:
    """Servidor HTTPS local controlável para simular falhas, login e retomada."""

    def __init__(self, cert_path: Path, key_path: Path):
        self.lock = threading.Lock()
        self.modes: dict[str, dict[str, Any]] = {}
        self.hits: dict[str, list[dict[str, Any]]] = {}
        self.cert_path = cert_path
        self.key_path = key_path
        self.httpd: http.server.ThreadingHTTPServer | None = None
        self.thread: threading.Thread | None = None
        self.port: int = 0

    def set_mode(self, slot: str, mode: str, **kwargs: Any) -> None:
        with self.lock:
            entry = {"mode": mode, **kwargs}
            self.modes[slot] = entry

    def clear_hits(self, slot: str) -> None:
        with self.lock:
            self.hits[slot] = []

    def get_hits(self, slot: str) -> list[dict[str, Any]]:
        with self.lock:
            return list(self.hits.get(slot, []))

    def start(self) -> int:
        parent = self

        class Handler(http.server.BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, format: str, *args: Any) -> None:
                pass

            def _send_html(self, code: int, body: str, extra_headers: dict[str, str] | None = None) -> None:
                encoded = body.encode("utf-8")
                self.send_response(code)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.send_header("Content-Length", str(len(encoded)))
                self.send_header("Cache-Control", "no-store, no-cache, must-revalidate")
                if extra_headers:
                    for k, v in extra_headers.items():
                        self.send_header(k, v)
                self.end_headers()
                self.wfile.write(encoded)

            def do_GET(self) -> None:
                path = self.path.split("?", 1)[0]

                if path == "/login":
                    html = """<!doctype html>
<html>
<head><meta charset="utf-8"><title>Sessão expirada — Entrar</title></head>
<body data-session-state="login_required">
  <main class="login">
    <h1>Sessão expirada — faça login novamente</h1>
    <form action="/login" method="post">
      <input type="text" name="username" placeholder="Usuário" />
      <input type="password" name="password" placeholder="Senha" />
      <button type="submit">Entrar</button>
    </form>
  </main>
</body>
</html>"""
                    self._send_html(200, html)
                    return

                if path.startswith("/game/"):
                    slot = path[len("/game/") :].strip("/")
                    now = time.monotonic()
                    with parent.lock:
                        cfg = parent.modes.get(slot, {"mode": "ok"})
                        mode = cfg["mode"]
                        status_out = 200
                        if mode == "fail_503":
                            status_out = 503
                        elif mode == "fail_then_recover":
                            remaining = int(cfg.get("remaining_failures", 0))
                            if remaining > 0:
                                cfg["remaining_failures"] = remaining - 1
                                status_out = 503
                            else:
                                cfg["mode"] = "ok"
                                status_out = 200
                        elif mode == "http_401":
                            status_out = 401
                        elif mode == "redirect_login":
                            status_out = 302
                        parent.hits.setdefault(slot, []).append(
                            {
                                "ts": now,
                                "status": status_out,
                                "mode": mode,
                                "cookie": self.headers.get("Cookie", ""),
                            }
                        )

                    if status_out == 302:
                        self._send_html(
                            302,
                            "Redirecting to login",
                            {
                                "Location": "/login?expired=1&token=secret_should_not_persist",
                            },
                        )
                        return

                    if status_out == 503:
                        self._send_html(
                            503,
                            f"<!doctype html><html><head><title>503 Indisponível ({slot})</title></head><body><h1>Serviço temporariamente indisponível</h1></body></html>",
                        )
                        return

                    if status_out == 401:
                        self._send_html(
                            401,
                            f"<!doctype html><html><head><title>401 Unauthorized ({slot})</title></head><body><h1>Login necessário</h1></body></html>",
                        )
                        return

                    html = f"""<!doctype html>
<html>
<head><meta charset="utf-8"><title>Idle Game — {slot}</title></head>
<body>
  <main id="game-root" data-slot="{slot}">
    <h1>Idle Game ({slot})</h1>
    <div id="status">Online</div>
  </main>
</body>
</html>"""
                    self._send_html(200, html)
                    return

                self._send_html(404, "Not found")

        class QuietThreadingHTTPServer(http.server.ThreadingHTTPServer):
            def handle_error(self, request: Any, client_address: Any) -> None:
                exc_type = sys.exc_info()[0]
                if exc_type in (ConnectionResetError, BrokenPipeError, ssl.SSLError, OSError):
                    return
                super().handle_error(request, client_address)

        self.httpd = QuietThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.port = self.httpd.server_address[1]
        ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        ctx.load_cert_chain(certfile=str(self.cert_path), keyfile=str(self.key_path))
        self.httpd.socket = ctx.wrap_socket(self.httpd.socket, server_side=True)
        self.thread = threading.Thread(target=self.httpd.serve_forever, daemon=True)
        self.thread.start()
        return self.port

    def url_for(self, slot: str) -> str:
        return f"https://127.0.0.1:{self.port}/game/{slot}"

    def stop(self) -> None:
        if self.httpd is not None:
            self.httpd.shutdown()
            self.httpd.server_close()
            self.httpd = None


class IdleHubProcess:
    def __init__(
        self,
        binary: Path,
        state_dir: Path,
        sock_path: Path,
        backoff_csv: str = "700,1400,2200",
        trust_loopback_tls: bool = True,
    ):
        self.binary = binary
        self.state_dir = state_dir
        self.sock_path = sock_path
        self.backoff_csv = backoff_csv
        self.trust_loopback_tls = trust_loopback_tls
        self.proc: subprocess.Popen[str] | None = None

    def __enter__(self) -> "IdleHubProcess":
        if self.sock_path.exists():
            self.sock_path.unlink()
        cmd = [
            str(self.binary),
            "--state-dir",
            str(self.state_dir),
            "--control-socket",
            str(self.sock_path),
            "--scheduling-policy",
            "none",
            "--window-state",
            "visible",
            "--reconnect-backoff-ms",
            self.backoff_csv,
            # Estado isolado: serviços de Keychain só de teste (sem ler o vínculo real nem pedir
            # acesso às Chaves), sem a etapa de vínculo e com o hub inalcançável.
            "--keychain-service",
            TEST_KEYCHAIN_SERVICE,
            "--login-vault-service",
            TEST_LOGIN_VAULT_SERVICE,
            "--skip-activation-for-testing",
            "--hub-url",
            "http://127.0.0.1:9",
        ]
        if self.trust_loopback_tls:
            cmd.append("--trust-loopback-tls-for-testing")
        self.proc = subprocess.Popen(
            cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        try:
            wait_for_control(self.sock_path, timeout=25.0)
        except BaseException:
            # `__exit__` não roda quando `__enter__` falha: sem isto, o app fica preso.
            self.proc.kill()
            self.proc.wait(timeout=5.0)
            raise
        return self

    def raw_cmd(self, payload: dict[str, Any], timeout: float = 20.0) -> dict[str, Any]:
        return send_control(self.sock_path, payload, timeout=timeout)

    def cmd(self, payload: dict[str, Any], timeout: float = 20.0) -> dict[str, Any]:
        resp = self.raw_cmd(payload, timeout=timeout)
        if not resp.get("ok"):
            raise RuntimeError(f"Comando {payload} falhou inesperadamente: {resp}")
        return resp["data"]

    def status(self) -> dict[str, Any]:
        return self.cmd({"cmd": "status"})

    def account_map(self, st: dict[str, Any] | None = None) -> dict[str, dict[str, Any]]:
        data = st if st is not None else self.status()
        out: dict[str, dict[str, Any]] = {}
        for grp in data.get("sidebar_groups", []):
            for acc in grp.get("accounts", []):
                out[acc["id"]] = acc
        return out

    def wait_account_health(
        self,
        account_id: str,
        predicate: Any,
        desc: str,
        timeout: float = 18.0,
    ) -> tuple[dict[str, Any], dict[str, Any]]:
        deadline = time.monotonic() + timeout
        last_acc: dict[str, Any] | None = None
        last_st: dict[str, Any] | None = None
        while time.monotonic() < deadline:
            st = self.status()
            acc = self.account_map(st).get(account_id)
            last_st = st
            last_acc = acc
            if acc is not None and predicate(acc, st):
                return acc, st
            time.sleep(0.15)
        raise AssertionError(
            f"Timeout aguardando {desc} para conta {account_id}. Último estado={last_acc}; status_resumo={{attention:{last_st.get('attention_count') if last_st else None}, reconnecting:{last_st.get('reconnecting_count') if last_st else None}}}"
        )

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        if self.proc is not None and self.proc.poll() is None:
            try:
                send_control(self.sock_path, {"cmd": "quit"}, timeout=4.0)
                self.proc.wait(timeout=8.0)
            except Exception:
                self.proc.terminate()
                try:
                    self.proc.wait(timeout=5.0)
                except subprocess.TimeoutExpired:
                    self.proc.kill()
        if self.sock_path.exists():
            try:
                self.sock_path.unlink()
            except OSError:
                pass
        time.sleep(0.6)


def seed_profile_data(app: IdleHubProcess, account_id: str, marker: str) -> dict[str, Any]:
    script = f"""(() => {{
        const marker = {json.dumps(marker)};
        document.cookie = `ih263_cookie_secret=${{marker}}; path=/; max-age=86400; SameSite=Lax`;
        localStorage.setItem('ih263_marker', marker);
        window.__ih263_ram_nonce = 'ram-' + marker;
        return JSON.stringify({{
            cookie: document.cookie,
            ls: localStorage.getItem('ih263_marker'),
            ram: window.__ih263_ram_nonce
        }});
    }})()"""
    res = app.cmd({"cmd": "eval_js", "account_id": account_id, "script": script})["result"]

    idb_write = f"""(() => {{
        window.__ih263_idb = 'pending';
        const req = indexedDB.open('ih263_db', 1);
        req.onupgradeneeded = () => {{
            const db = req.result;
            if (!db.objectStoreNames.contains('state')) {{
                db.createObjectStore('state', {{ keyPath: 'k' }});
            }}
        }};
        req.onsuccess = () => {{
            const db = req.result;
            const tx = db.transaction('state', 'readwrite');
            tx.objectStore('state').put({{ k: 'marker', v: {json.dumps(marker)} }});
            tx.oncomplete = () => {{ db.close(); window.__ih263_idb = 'ok'; }};
        }};
        return 'started';
    }})()"""
    app.cmd({"cmd": "eval_js", "account_id": account_id, "script": idb_write})
    deadline = time.monotonic() + 8.0
    while time.monotonic() < deadline:
        st = app.cmd({"cmd": "eval_js", "account_id": account_id, "script": "window.__ih263_idb"})["result"]
        if st == "ok":
            break
        time.sleep(0.15)
    return res


def read_profile_data(app: IdleHubProcess, account_id: str) -> dict[str, Any]:
    idb_read = """(() => {
        window.__ih263_idb_val = '__pending__';
        const req = indexedDB.open('ih263_db', 1);
        req.onupgradeneeded = () => {
            const db = req.result;
            if (!db.objectStoreNames.contains('state')) {
                db.createObjectStore('state', { keyPath: 'k' });
            }
        };
        req.onsuccess = () => {
            const db = req.result;
            const tx = db.transaction('state', 'readonly');
            const getReq = tx.objectStore('state').get('marker');
            getReq.onsuccess = () => {
                db.close();
                window.__ih263_idb_val = JSON.stringify(getReq.result || null);
            };
        };
        return 'reading';
    })()"""
    app.cmd({"cmd": "eval_js", "account_id": account_id, "script": idb_read})
    idb_val: Any = None
    deadline = time.monotonic() + 8.0
    while time.monotonic() < deadline:
        raw = app.cmd({"cmd": "eval_js", "account_id": account_id, "script": "window.__ih263_idb_val"})["result"]
        if raw not in (None, "<null>", "__pending__"):
            idb_val = raw
            break
        time.sleep(0.15)

    snap = app.cmd(
        {
            "cmd": "eval_js",
            "account_id": account_id,
            "script": """JSON.stringify({
                href: location.href,
                title: document.title,
                cookie: document.cookie,
                ls: localStorage.getItem('ih263_marker'),
                ram: window.__ih263_ram_nonce || null
            })""",
        }
    )["result"]
    snap["idb"] = idb_val
    return snap


def test_app_bundle_notification_backend(binary: Path, info_plist: Path) -> dict[str, Any]:
    """Cria um bundle .app temporário para comprovar inicialização real de UNUserNotificationCenter."""
    tmp_root = Path(tempfile.mkdtemp(prefix="idle-hub-263-bundle-"))
    sock_path = Path(f"/tmp/ih-263-bundle-{os.getpid()}.sock")
    try:
        app_bundle = tmp_root / "Idle Hub.app"
        macos_dir = app_bundle / "Contents" / "MacOS"
        macos_dir.mkdir(parents=True, exist_ok=True)
        bundled_bin = macos_dir / "idle-hub"
        shutil.copy2(binary, bundled_bin)
        shutil.copy2(info_plist, app_bundle / "Contents" / "Info.plist")
        state_dir = tmp_root / "state"

        with IdleHubProcess(
            bundled_bin,
            state_dir,
            sock_path,
            backoff_csv="500,1000",
            trust_loopback_tls=True,
        ) as app:
            st = app.status()
            ns = st["notification_status"]
            assert_true(ns["bundle_is_app"] is True, f"Bundle .app não reconhecido: {ns}")
            assert_true(
                ns["backend"] == "user_notifications",
                f"Esperado UNUserNotificationCenter no bundle .app: {ns}",
            )
            return {
                "passed": True,
                "bundle_is_app": ns["bundle_is_app"],
                "backend": ns["backend"],
                "bundle_identifier": ns["bundle_identifier"],
                "permission_state": ns["permission_state"],
                "fallback_reason": ns.get("fallback_reason"),
            }
    finally:
        shutil.rmtree(tmp_root, ignore_errors=True)


def run_validation(binary: Path) -> dict[str, Any]:
    work_dir = Path(tempfile.mkdtemp(prefix="idle-hub-263-e2e-"))
    state_dir = work_dir / "state"
    cert_dir = work_dir / "certs"
    cert_dir.mkdir(parents=True, exist_ok=True)
    sock_path = Path(f"/tmp/ih-263-{os.getpid()}.sock")

    cert_path, key_path = generate_loopback_cert(cert_dir)
    server = ControlledGameServer(cert_path, key_path)
    port = server.start()

    report: dict[str, Any] = {
        "binary": str(binary),
        "test_server": f"https://127.0.0.1:{port}",
        "timestamp_iso": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
        "checks": {},
    }

    try:
        print(f"=== Servidor HTTPS controlado ativo em https://127.0.0.1:{port} ===")
        print("=== [RUN 1] Reconexão espaçada, crash WebContent, cancelamento, esgotamento, login e wake ===")

        with IdleHubProcess(
            binary,
            state_dir,
            sock_path,
            backoff_csv="700,1400,2200",
            trust_loopback_tls=True,
        ) as app:
            st0 = app.status()
            assert_true(
                st0["workspace_wake_observer_installed"] is True,
                "Observer NSWorkspaceDidWakeNotification não foi registrado",
            )
            assert_true(
                st0["reconnect_backoff_ms"] == [700, 1400, 2200],
                f"Backoff inesperado: {st0['reconnect_backoff_ms']}",
            )
            raw_notif_st = st0["notification_status"]
            assert_true(
                raw_notif_st["bundle_is_app"] is False
                and raw_notif_st["permission_state"] == "unbundled_binary"
                and bool(raw_notif_st["fallback_reason"]),
                f"Fallback de notificação fora de .app deveria ser registrado claramente: {raw_notif_st}",
            )
            print("  [OK] Observer NSWorkspaceDidWakeNotification instalado e fallback de notificações fora de .app registrado.")

            # ------------------------------------------------------------------
            # 1A. Falha HTTP 503 recuperável -> reconexão espaçada na mesma conta
            # ------------------------------------------------------------------
            server.set_mode("rec-http", "ok")
            acc_rec = app.cmd(
                {
                    "cmd": "submit_new_tab",
                    "url": server.url_for("rec-http"),
                    "game_name": "Jogo Reconexão",
                    "account_name": "Conta Recuperável",
                }
            )["account"]
            acc_rec_id = acc_rec["id"]
            acc_rec_snap, _ = app.wait_account_health(
                acc_rec_id, lambda a, _: a["health_state"] == "active", "carga inicial ativa"
            )
            orig_instance_id = acc_rec_snap["webview_instance_id"]
            orig_uuid = acc_rec_snap["data_store_uuid"]
            orig_pid = acc_rec_snap["web_content_pid"]
            seed_profile_data(app, acc_rec_id, "marker-rec-http-1")

            # Falha na recarga inicial + falha na tentativa 1 (700ms) -> sucesso na tentativa 2 (1400ms)!
            server.clear_hits("rec-http")
            server.set_mode("rec-http", "fail_then_recover", remaining_failures=2)
            app.cmd({"cmd": "eval_js", "account_id": acc_rec_id, "script": "location.reload(); 'reloading'"})

            app.wait_account_health(
                acc_rec_id,
                lambda a, _: a["health_state"] == "reconnecting",
                "estado reconnecting",
                timeout=8.0,
            )
            recovered_snap, _ = app.wait_account_health(
                acc_rec_id,
                lambda a, _: a["health_state"] == "active"
                and len(server.get_hits("rec-http")) >= 3,
                "recuperação automática na tentativa 2",
                timeout=15.0,
            )

            rec_hits = server.get_hits("rec-http")
            assert_true(len(rec_hits) == 3, f"Esperados 3 hits (503, 503, 200), obtidos {rec_hits}")
            assert_true(
                [h["status"] for h in rec_hits] == [503, 503, 200],
                f"Sequência de status inesperada: {rec_hits}",
            )
            dt1 = rec_hits[1]["ts"] - rec_hits[0]["ts"]
            dt2 = rec_hits[2]["ts"] - rec_hits[1]["ts"]
            assert_true(
                dt1 >= 0.55 and dt2 >= 1.15 and dt2 > dt1,
                f"Backoff não foi espaçado conforme esperado: dt1={dt1:.3f}s, dt2={dt2:.3f}s",
            )
            assert_true(
                recovered_snap["webview_instance_id"] == orig_instance_id
                and recovered_snap["data_store_uuid"] == orig_uuid
                and recovered_snap["webview_data_store_uuid"] == orig_uuid,
                f"Reconexão não reutilizou mesma WKWebView/WKWebsiteDataStore: {recovered_snap}",
            )
            post_rec_data = read_profile_data(app, acc_rec_id)
            assert_true(
                post_rec_data["ls"] == "marker-rec-http-1"
                and "ih263_cookie_secret=marker-rec-http-1" in post_rec_data["cookie"]
                and isinstance(post_rec_data["idb"], dict)
                and post_rec_data["idb"].get("v") == "marker-rec-http-1",
                f"Dados do perfil perdidos após reconexão: {post_rec_data}",
            )

            rec_events = app.cmd({"cmd": "get_history", "account_id": acc_rec_id, "limit": 20})["events"]
            rec_kinds = [e["event_kind"] for e in reversed(rec_events)]
            assert_true(
                rec_kinds == ["disconnected", "reconnect_attempt", "reconnect_attempt", "recovered"],
                f"Sequência de eventos SQLite inesperada para rec-http: {rec_kinds}",
            )
            report["checks"]["spaced_http_recovery"] = {
                "passed": True,
                "hit_statuses": [h["status"] for h in rec_hits],
                "delta_attempt_1_secs": round(dt1, 3),
                "delta_attempt_2_secs": round(dt2, 3),
                "same_webview_instance_id": orig_instance_id,
                "same_data_store_uuid": orig_uuid,
                "profile_storage_preserved": True,
                "sqlite_events": rec_kinds,
            }
            print(
                f"  [OK] Falha HTTP 503 recuperada automaticamente com backoff espaçado ({dt1:.2f}s -> {dt2:.2f}s) no mesmo perfil."
            )

            # ------------------------------------------------------------------
            # 1B. Crash real do processo WebContent -> webViewWebContentProcessDidTerminate
            # ------------------------------------------------------------------
            pid_before_crash = app.account_map()[acc_rec_id]["web_content_pid"]
            assert_true(pid_before_crash > 0, f"PID WebContent inválido: {pid_before_crash}")
            term_res = app.cmd({"cmd": "terminate_web_content", "account_id": acc_rec_id})
            assert_true(term_res["terminated_pid"] == pid_before_crash, "PID encerrado divergiu")

            after_crash_snap, _ = app.wait_account_health(
                acc_rec_id,
                lambda a, _: a["health_state"] == "active"
                and a["web_content_pid"] > 0
                and a["web_content_pid"] != pid_before_crash,
                "recuperação após WebContentProcessDidTerminate",
                timeout=15.0,
            )
            assert_true(
                after_crash_snap["webview_instance_id"] == orig_instance_id
                and after_crash_snap["data_store_uuid"] == orig_uuid,
                "Crash WebContent deveria recuperar na mesma WKWebView e mesmo UUID",
            )
            post_crash_data = read_profile_data(app, acc_rec_id)
            assert_true(
                post_crash_data["ls"] == "marker-rec-http-1"
                and "ih263_cookie_secret=marker-rec-http-1" in post_crash_data["cookie"],
                f"Dados do perfil perdidos após crash WebContent: {post_crash_data}",
            )
            crash_events = app.cmd({"cmd": "get_history", "account_id": acc_rec_id, "limit": 20})["events"]
            assert_true(
                any(
                    e["event_kind"] == "disconnected" and "WebContent" in e["detail"]
                    for e in crash_events
                ),
                f"Evento de crash WebContent não registrado no SQLite: {crash_events}",
            )
            report["checks"]["webcontent_crash_recovery"] = {
                "passed": True,
                "killed_web_content_pid": pid_before_crash,
                "recovered_web_content_pid": after_crash_snap["web_content_pid"],
                "same_webview_instance_id": orig_instance_id,
                "same_data_store_uuid": orig_uuid,
                "profile_storage_preserved": True,
            }
            print(
                f"  [OK] Crash real do processo WebContent (PID {pid_before_crash} -> {after_crash_snap['web_content_pid']}) recuperado automaticamente no mesmo perfil."
            )

            # ------------------------------------------------------------------
            # 2A. Falha permanente esgotando tentativas -> attention_required + notificação
            # ------------------------------------------------------------------
            server.set_mode("exhaust", "ok")
            acc_exh = app.cmd(
                {
                    "cmd": "submit_new_tab",
                    "url": server.url_for("exhaust"),
                    "game_name": "Jogo Reconexão",
                    "account_name": "Conta Esgotada",
                }
            )["account"]
            acc_exh_id = acc_exh["id"]
            app.wait_account_health(
                acc_exh_id, lambda a, _: a["health_state"] == "active", "exhaust ativa"
            )
            server.clear_hits("exhaust")
            server.set_mode("exhaust", "fail_503")
            app.cmd({"cmd": "eval_js", "account_id": acc_exh_id, "script": "location.reload(); 'reloading'"})

            exh_snap, exh_status = app.wait_account_health(
                acc_exh_id,
                lambda a, _: a["health_state"] == "attention_required"
                and a["attention_kind"] == "reconnect_exhausted",
                "esgotamento de tentativas (reconnect_exhausted)",
                timeout=18.0,
            )
            exh_hits_at_done = len(server.get_hits("exhaust"))
            assert_true(
                exh_hits_at_done == 4,
                f"Esperados 4 hits (1 falha inicial + 3 tentativas), obtidos {exh_hits_at_done}",
            )
            time.sleep(2.6)
            assert_true(
                len(server.get_hits("exhaust")) == exh_hits_at_done,
                "Não deveria haver 4a tentativa após esgotar reconexões",
            )
            exh_notifs = [
                r
                for r in exh_status["notification_status"]["records"]
                if r["account_id"] == acc_exh_id and r["kind"] == "reconnect_exhausted"
            ]
            assert_true(
                len(exh_notifs) == 1,
                f"Esperada 1 notificação reconnect_exhausted, obtidas: {exh_notifs}",
            )
            exh_events = app.cmd({"cmd": "get_history", "account_id": acc_exh_id, "limit": 20})["events"]
            exh_kinds = [e["event_kind"] for e in reversed(exh_events)]
            assert_true(
                exh_kinds
                == [
                    "disconnected",
                    "reconnect_attempt",
                    "reconnect_attempt",
                    "reconnect_attempt",
                    "reconnect_exhausted",
                ],
                f"Eventos SQLite inesperados em esgotamento: {exh_kinds}",
            )
            report["checks"]["exhausted_retries_and_notification"] = {
                "passed": True,
                "total_http_hits": exh_hits_at_done,
                "no_extra_retries_after_exhaustion": True,
                "health_state": exh_snap["health_state"],
                "attention_kind": exh_snap["attention_kind"],
                "notification_record": exh_notifs[0],
                "sqlite_events": exh_kinds,
            }
            print("  [OK] Falha permanente esgotou 3/3 tentativas, marcou atenção necessária e disparou notificação macOS.")

            # ------------------------------------------------------------------
            # 2B. Cancelamento ao encerrar sessão -> nunca recarrega sessão encerrada
            # ------------------------------------------------------------------
            server.set_mode("cancel-me", "ok")
            acc_cancel = app.cmd(
                {
                    "cmd": "submit_new_tab",
                    "url": server.url_for("cancel-me"),
                    "game_name": "Jogo Reconexão",
                    "account_name": "Conta Cancelada",
                }
            )["account"]
            acc_cancel_id = acc_cancel["id"]
            app.wait_account_health(
                acc_cancel_id, lambda a, _: a["health_state"] == "active", "cancel-me ativa"
            )
            server.clear_hits("cancel-me")
            server.set_mode("cancel-me", "fail_503")
            app.cmd({"cmd": "eval_js", "account_id": acc_cancel_id, "script": "location.reload(); 'reloading'"})

            # Espera entrar na tentativa 2 (timer de 1400ms pendente) e encerra imediatamente!
            app.wait_account_health(
                acc_cancel_id,
                lambda a, _: a["health_state"] == "reconnecting" and a["reconnect_attempt"] == 2,
                "tentativa 2 pendente para cancelar",
                timeout=10.0,
            )
            hits_at_close = len(server.get_hits("cancel-me"))
            close_res = app.cmd({"cmd": "close_session", "account_id": acc_cancel_id})
            assert_true(
                close_res["status"]["cancelled_retries_count"] >= 1,
                f"Contador cancelled_retries_count não incrementou: {close_res['status']}",
            )
            time.sleep(2.4)
            hits_after_wait = len(server.get_hits("cancel-me"))
            assert_true(
                hits_after_wait == hits_at_close,
                f"Sessão encerrada recarregou após close_session! antes={hits_at_close}, depois={hits_after_wait}",
            )
            cancel_events = app.cmd({"cmd": "get_history", "account_id": acc_cancel_id, "limit": 20})["events"]
            assert_true(
                any(e["event_kind"] == "reconnect_cancelled" for e in cancel_events),
                f"Evento reconnect_cancelled ausente no SQLite: {cancel_events}",
            )
            report["checks"]["cancel_on_close_session"] = {
                "passed": True,
                "hits_at_close": hits_at_close,
                "hits_after_2_4s_wait": hits_after_wait,
                "cancelled_retries_count": close_res["status"]["cancelled_retries_count"],
                "sqlite_events": [e["event_kind"] for e in reversed(cancel_events)],
            }
            print("  [OK] Encerrar sessão cancelou timer pendente e garantiu 0 recarregamentos posteriores.")

            # Encerra exhaust para liberar vaga no grupo (limite 4/4) antes dos testes de login e wake
            app.cmd({"cmd": "close_session", "account_id": acc_exh_id})

            # ------------------------------------------------------------------
            # 2C. Login necessário (redirect /login + HTTP 401) -> notificação + retorno após relogin
            # ------------------------------------------------------------------
            server.set_mode("auth-redirect", "ok")
            acc_auth = app.cmd(
                {
                    "cmd": "submit_new_tab",
                    "url": server.url_for("auth-redirect"),
                    "game_name": "Jogo Reconexão",
                    "account_name": "Conta Login Redirect",
                }
            )["account"]
            acc_auth_id = acc_auth["id"]
            app.wait_account_health(
                acc_auth_id, lambda a, _: a["health_state"] == "active", "auth-redirect ativa"
            )
            server.clear_hits("auth-redirect")
            server.set_mode("auth-redirect", "redirect_login")
            app.cmd({"cmd": "eval_js", "account_id": acc_auth_id, "script": "location.reload(); 'reloading'"})

            auth_snap, auth_st = app.wait_account_health(
                acc_auth_id,
                lambda a, _: a["health_state"] == "attention_required"
                and a["attention_kind"] == "login_required",
                "login_required via redirect /login",
                timeout=10.0,
            )
            auth_notifs = [
                r
                for r in auth_st["notification_status"]["records"]
                if r["account_id"] == acc_auth_id and r["kind"] == "login_required"
            ]
            assert_true(len(auth_notifs) == 1, f"Notificação login_required esperada: {auth_notifs}")
            hits_login_before = len(server.get_hits("auth-redirect"))
            time.sleep(1.5)
            assert_true(
                len(server.get_hits("auth-redirect")) == hits_login_before,
                "login_required não deve entrar em loop automático de reload",
            )
            # Simula usuário fazendo login e voltando para /game/auth-redirect -> recupera automaticamente!
            server.set_mode("auth-redirect", "ok")
            app.cmd(
                {
                    "cmd": "eval_js",
                    "account_id": acc_auth_id,
                    "script": f"location.href = {json.dumps(server.url_for('auth-redirect'))}; 'nav'",
                }
            )
            app.wait_account_health(
                acc_auth_id,
                lambda a, _: a["health_state"] == "active",
                "retorno a active após re-login",
                timeout=10.0,
            )
            auth_events = app.cmd({"cmd": "get_history", "account_id": acc_auth_id, "limit": 20})["events"]
            assert_true(
                [e["event_kind"] for e in reversed(auth_events)] == ["login_required", "recovered"],
                f"Eventos esperados [login_required, recovered]: {auth_events}",
            )

            # Também valida HTTP 401 direto
            server.set_mode("auth-401", "ok")
            acc_401 = app.cmd(
                {
                    "cmd": "submit_new_tab",
                    "url": server.url_for("auth-401"),
                    "game_name": "Jogo Reconexão",
                    "account_name": "Conta HTTP 401",
                }
            )["account"]
            acc_401_id = acc_401["id"]
            app.wait_account_health(
                acc_401_id, lambda a, _: a["health_state"] == "active", "auth-401 ativa"
            )
            server.set_mode("auth-401", "http_401")
            app.cmd({"cmd": "eval_js", "account_id": acc_401_id, "script": "location.reload(); 'reloading'"})
            _, st_401 = app.wait_account_health(
                acc_401_id,
                lambda a, _: a["health_state"] == "attention_required"
                and a["attention_kind"] == "login_required",
                "login_required via HTTP 401",
                timeout=10.0,
            )
            notifs_401 = [
                r
                for r in st_401["notification_status"]["records"]
                if r["account_id"] == acc_401_id and r["kind"] == "login_required"
            ]
            assert_true(len(notifs_401) == 1, f"Notificação HTTP 401 esperada: {notifs_401}")
            report["checks"]["login_required_detection"] = {
                "passed": True,
                "redirect_login_detected": True,
                "redirect_no_auto_reload_loop": True,
                "recovered_after_relogin": True,
                "http_401_detected": True,
                "redirect_notification": auth_notifs[0],
                "http_401_notification": notifs_401[0],
            }
            print("  [OK] Login necessário (redirect /login e HTTP 401) detectado com notificação macOS e recuperação após re-login.")

            # ------------------------------------------------------------------
            # 3. Retomada após suspensão (NSWorkspaceDidWakeNotification)
            # ------------------------------------------------------------------
            # Temos agora 3 contas ativas: acc_rec (saudável), acc_auth (saudável), acc_401 (fecharemos para abrir wake-expired)
            app.cmd({"cmd": "close_session", "account_id": acc_401_id})

            server.set_mode("wake-expired", "ok")
            acc_wake_exp = app.cmd(
                {
                    "cmd": "submit_new_tab",
                    "url": server.url_for("wake-expired"),
                    "game_name": "Jogo Reconexão",
                    "account_name": "Conta Wake Expirada",
                }
            )["account"]
            acc_wake_exp_id = acc_wake_exp["id"]
            app.wait_account_health(
                acc_wake_exp_id, lambda a, _: a["health_state"] == "active", "wake-expired ativa"
            )

            # Marca RAM nonce na conta saudável (acc_rec) para comprovar que o wake NÃO a recarrega!
            app.cmd(
                {
                    "cmd": "eval_js",
                    "account_id": acc_rec_id,
                    "script": "window.__ih263_wake_nonce = 'alive-across-wake'; 'ok'",
                }
            )

            # Simula o que mudou enquanto o Mac dormia:
            # - acc_rec ('rec-http'): continua 200 OK
            # - acc_auth ('auth-redirect'): caiu para 503 durante o sleep e volta depois da 1a tentativa
            # - acc_wake_exp ('wake-expired'): sessão expirou durante o sleep (401)
            server.set_mode("rec-http", "ok")
            server.set_mode("auth-redirect", "fail_then_recover", remaining_failures=1)
            server.set_mode("wake-expired", "http_401")

            wake_res = app.cmd({"cmd": "trigger_wake"})
            assert_true(
                wake_res["wake_reevaluations_count"] >= 1,
                f"wake_reevaluations_count não incrementou: {wake_res}",
            )

            # acc_wake_exp deve virar login_required + notificação
            _, st_after_wake = app.wait_account_health(
                acc_wake_exp_id,
                lambda a, _: a["health_state"] == "attention_required"
                and a["attention_kind"] == "login_required",
                "wake detectando login_required em wake-expired",
                timeout=12.0,
            )
            # acc_auth deve detectar falha no wake, iniciar reconexão e recuperar na tentativa 1!
            app.wait_account_health(
                acc_auth_id,
                lambda a, _: a["health_state"] == "active"
                and any(
                    e["event_kind"] == "wake_reevaluation"
                    for e in app.cmd({"cmd": "get_history", "account_id": acc_auth_id, "limit": 10})["events"]
                )
                and any(
                    e["event_kind"] == "disconnected"
                    for e in app.cmd({"cmd": "get_history", "account_id": acc_auth_id, "limit": 10})["events"]
                ),
                "wake detectando queda e recuperando auth-redirect",
                timeout=15.0,
            )

            # acc_rec saudável recebeu wake_reevaluation e manteve RAM nonce sem recarregar!
            wake_nonce_after = app.cmd(
                {
                    "cmd": "eval_js",
                    "account_id": acc_rec_id,
                    "script": "window.__ih263_wake_nonce || null",
                }
            )["result"]
            assert_true(
                wake_nonce_after == "alive-across-wake",
                f"Conta saudável foi recarregada sem necessidade no wake: nonce={wake_nonce_after}",
            )
            rec_wake_events = app.cmd({"cmd": "get_history", "account_id": acc_rec_id, "limit": 10})["events"]
            assert_true(
                any(e["event_kind"] == "wake_reevaluation" for e in rec_wake_events),
                f"Evento wake_reevaluation ausente na conta saudável: {rec_wake_events}",
            )
            report["checks"]["wake_reevaluation"] = {
                "passed": True,
                "wake_reevaluations_count": st_after_wake["wake_reevaluations_count"],
                "healthy_session_preserved_ram_nonce": wake_nonce_after == "alive-across-wake",
                "broken_session_recovered_after_wake": True,
                "expired_session_flagged_login_required_on_wake": True,
            }
            print("  [OK] NSWorkspaceDidWakeNotification reavaliou todas as 3 sessões ativas (saudável intacta, caída recuperada, expirada alertada).")

            # ------------------------------------------------------------------
            # 4. Interface nativa de Histórico (⌘Y / Esc) sem poluir área do jogo
            # ------------------------------------------------------------------
            sc_hist = app.cmd({"cmd": "trigger_shortcut", "key": "y", "modifiers": ["command"]})
            assert_true(
                sc_hist["handled"] is True
                and sc_hist["status"]["main_view_mode"] == "history"
                and sc_hist["status"]["showing_history"] is True
                and sc_hist["status"]["visible_webview_account_ids"] == [],
                f"Atalho ⌘Y não abriu painel Histórico corretamente: {sc_hist['status']}",
            )
            sc_esc = app.cmd({"cmd": "trigger_shortcut", "key": "\u001b", "modifiers": []})
            assert_true(
                sc_esc["handled"] is True
                and sc_esc["status"]["main_view_mode"] == "game"
                and sc_esc["status"]["showing_history"] is False
                and len(sc_esc["status"]["visible_webview_account_ids"]) == 1,
                f"Esc não retornou ao jogo limpamente: {sc_esc['status']}",
            )
            report["checks"]["history_ui_panel"] = {
                "passed": True,
                "cmd_y_opened_history_and_hid_webviews": True,
                "esc_returned_to_game_cleanly": True,
                "status_menu_shows_history_and_attention": any(
                    "Histórico" in t for t in sc_esc["status"]["status_menu_titles"]
                ),
            }
            print("  [OK] Painel nativo de Histórico (⌘Y / Esc) exibiu estados/eventos ocultando WebViews e voltou ao jogo sem recarregar.")

            run1_total_events = len(app.cmd({"cmd": "get_history", "limit": 200})["events"])

        # Inspeção direta do SQLite em disco: tabelas corretas e ZERO segredos vazados
        db_path = state_dir / "idle-hub.sqlite3"
        conn = sqlite3.connect(str(db_path))
        tables = sorted(
            r[0]
            for r in conn.execute(
                "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'"
            ).fetchall()
        )
        ev_count_sql = conn.execute("SELECT COUNT(*) FROM session_events").fetchone()[0]
        conn.close()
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
            f"Tabelas SQLite inesperadas: {tables}",
        )
        assert_true(
            ev_count_sql == run1_total_events and ev_count_sql >= 12,
            f"Contagem SQLite divergiu: sql={ev_count_sql}, api={run1_total_events}",
        )
        raw_db_bytes = db_path.read_bytes()
        for forbidden in [b"ih263_cookie_secret", b"secret_should_not_persist", b"marker-rec-http-1"]:
            assert_true(
                forbidden not in raw_db_bytes,
                f"Segredo/dado de jogo vazou para o SQLite: {forbidden!r}",
            )

        # RUN 2: Reabre o app e comprova persistência integral do histórico SQLite + limpeza de perfis
        print("\n=== [RUN 2] Persistência do histórico SQLite após reinício e limpeza ===")
        with IdleHubProcess(
            binary,
            state_dir,
            sock_path,
            backoff_csv="700,1400,2200",
            trust_loopback_tls=True,
        ) as app2:
            persisted_events = app2.cmd({"cmd": "get_history", "limit": 200})["events"]
            assert_true(
                len(persisted_events) >= run1_total_events,
                f"Histórico SQLite não persistiu após reinício: antes={run1_total_events}, depois={len(persisted_events)}",
            )
            # Limpa todos os perfis de teste criados no WebKit
            for acc_id in list(app2.account_map().keys()):
                app2.cmd({"cmd": "delete_account", "account_id": acc_id})

        report["checks"]["sqlite_persistence_and_hygiene"] = {
            "passed": True,
            "sqlite_tables": tables,
            "persisted_events_count": ev_count_sql,
            "no_cookies_or_query_secrets_in_sqlite": True,
        }
        print(f"  [OK] SQLite persistiu {ev_count_sql} eventos em session_events entre reinícios com 0 vazamentos de cookies/query.")

        # Verificação extra: bundle .app real para UNUserNotificationCenter
        info_plist = binary.parents[2] / "Info.plist"
        if info_plist.is_file():
            print("\n=== [RUN 3] Verificação de UNUserNotificationCenter dentro de bundle .app ===")
            bundle_res = test_app_bundle_notification_backend(binary, info_plist)
            report["checks"]["app_bundle_user_notifications"] = bundle_res
            print(
                f"  [OK] Bundle .app detectado: backend={bundle_res['backend']}, permission_state={bundle_res['permission_state']}."
            )

        report["passed_all"] = True
        return report
    finally:
        server.stop()
        shutil.rmtree(work_dir, ignore_errors=True)


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Validação end-to-end do Idle Hub (#263 — reconexão, histórico e notificações)"
    )
    parser.add_argument("--bin", required=True, type=Path, help="Caminho do binário idle-hub")
    parser.add_argument("--out", required=True, type=Path, help="Arquivo JSON de saída")
    args = parser.parse_args()

    if not args.bin.exists():
        print(f"Binário não encontrado: {args.bin}", file=sys.stderr)
        return 2

    result = run_validation(args.bin)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(result, indent=2, ensure_ascii=False))
    print(f"\nValidação #263 concluída com sucesso! Relatório JSON salvo em {args.out}")
    return 0


if __name__ == "__main__":
    signal.signal(signal.SIGINT, signal.default_int_handler)
    raise SystemExit(main())
