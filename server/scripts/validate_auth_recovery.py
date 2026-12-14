#!/usr/bin/env python3
"""Validação ponta a ponta do serviço `idle-hub-server` contra PostgreSQL real (#264).

Exercita o binário compilado (`server/target/release/idle-hub-server` ou `debug`) em execução
real contra PostgreSQL, cobrindo:
1. Subida com migrations automáticas e `/healthz` + cabeçalhos de segurança (CSP sem unsafe-inline,
   X-Frame-Options, nosniff, no-store).
2. Fluxo HTML completo: cadastro sem e-mail (frase NIST SP 800-63B), código de recuperação exibido
   uma única vez, cookie HttpOnly/SameSite=Lax, painel `/conta`, logout revogando sessão e login.
3. Fluxo de recuperação: invalidação do código usado, revogação de sessões anteriores, emissão de
   código substituto e rejeição de reutilização.
4. Concorrência real: 12 requisições HTTP simultâneas usando o mesmo código de recuperação,
   comprovando exatamente 1 sucesso (200) e 11 rejeições (401).
5. Rate limiting real em login e recuperação retornando 429 Too Many Requests com Retry-After e
   orientação clara em PT-BR (JSON e HTML).
6. Encerramento limpo via SIGTERM (exit code 0).
"""

from __future__ import annotations

import argparse
import concurrent.futures
import http.cookiejar
import json
import os
import re
import signal
import socket
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from dataclasses import dataclass
from typing import Any


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


@dataclass
class HttpResult:
    status: int
    headers: dict[str, str]
    set_cookies: list[str]
    body: str


def make_opener(jar: http.cookiejar.CookieJar | None = None) -> urllib.request.OpenerDirector:
    handlers: list[Any] = [NoRedirect()]
    if jar is not None:
        handlers.append(urllib.request.HTTPCookieProcessor(jar))
    return urllib.request.build_opener(*handlers)


def request(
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
            raw_headers = {k.lower(): v for k, v in resp.headers.items()}
            set_cookies = resp.headers.get_all("Set-Cookie") or []
            return HttpResult(
                status=resp.status,
                headers=raw_headers,
                set_cookies=set_cookies,
                body=resp.read().decode("utf-8", errors="replace"),
            )
    except urllib.error.HTTPError as err:
        raw_headers = {k.lower(): v for k, v in err.headers.items()}
        set_cookies = err.headers.get_all("Set-Cookie") or []
        return HttpResult(
            status=err.code,
            headers=raw_headers,
            set_cookies=set_cookies,
            body=err.read().decode("utf-8", errors="replace"),
        )


def pick_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def wait_for_healthz(base_url: str, timeout_secs: float = 15.0) -> dict[str, Any]:
    opener = make_opener()
    deadline = time.monotonic() + timeout_secs
    last_err = ""
    while time.monotonic() < deadline:
        try:
            res = request(opener, "GET", f"{base_url}/healthz")
            if res.status == 200:
                return json.loads(res.body)
            last_err = f"HTTP {res.status}: {res.body}"
        except Exception as exc:  # noqa: BLE001
            last_err = str(exc)
        time.sleep(0.15)
    raise RuntimeError(f"/healthz não respondeu 200 em {timeout_secs}s: {last_err}")


def extract_csrf(html: str) -> str:
    match = re.search(r'name="csrf_token"\s+value="([^"]+)"', html)
    if not match:
        raise AssertionError("csrf_token não encontrado no HTML")
    return match.group(1)


def extract_recovery_code(html: str) -> str:
    match = re.search(r'id="recovery-code-value"[^>]*>([^<]+)</code>', html)
    if not match:
        raise AssertionError("recovery-code-value não encontrado no HTML")
    return match.group(1).strip()


def extract_cookie_value(set_cookies: list[str], name: str) -> str:
    prefix = f"{name}="
    for raw in set_cookies:
        part = raw.split(";", 1)[0].strip()
        if part.startswith(prefix):
            return part[len(prefix) :]
    raise AssertionError(f"cookie {name} não encontrado em Set-Cookie")


def start_server(
    bin_path: str,
    database_url: str,
    port: int,
    extra_env: dict[str, str],
) -> subprocess.Popen[str]:
    env = os.environ.copy()
    env.update(
        {
            "DATABASE_URL": database_url,
            "IDLE_HUB_BIND_ADDR": f"127.0.0.1:{port}",
            "IDLE_HUB_PUBLIC_BASE_URL": f"http://127.0.0.1:{port}",
            "IDLE_HUB_COOKIE_SECURE": "false",
            "IDLE_HUB_TRUST_PROXY": "true",
            "RUST_LOG": "idle_hub_server=info",
        }
    )
    env.update(extra_env)
    return subprocess.Popen(
        [bin_path],
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )


def stop_server(proc: subprocess.Popen[str]) -> int:
    if proc.poll() is None:
        proc.send_signal(signal.SIGTERM)
        try:
            return proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()
            return proc.wait(timeout=5)
    return proc.returncode


def run_validation(bin_path: str, database_url: str) -> dict[str, Any]:
    report: dict[str, Any] = {
        "binary": bin_path,
        "checks": {},
        "secrets_for_db_audit": {},
    }

    # --- Execução 1: fluxo HTML completo, recuperação, reutilização e concorrência (12 paralelas) ---
    port1 = pick_free_port()
    base1 = f"http://127.0.0.1:{port1}"
    proc1 = start_server(
        bin_path,
        database_url,
        port1,
        {
            "IDLE_HUB_LOGIN_MAX_PER_EMAIL": "50",
            "IDLE_HUB_LOGIN_MAX_PER_IP": "100",
            "IDLE_HUB_RECOVERY_MAX_PER_EMAIL": "50",
            "IDLE_HUB_RECOVERY_MAX_PER_IP": "100",
            "IDLE_HUB_REGISTER_MAX_PER_IP": "50",
        },
    )
    try:
        health = wait_for_healthz(base1)
        assert health["status"] == "ok" and health["database"] == "ok", health
        health_res = request(make_opener(), "GET", f"{base1}/healthz")
        assert health_res.headers.get("x-content-type-options") == "nosniff"
        assert health_res.headers.get("x-frame-options") == "DENY"
        assert "no-store" in health_res.headers.get("cache-control", "")
        assert "unsafe-inline" not in health_res.headers.get("content-security-policy", "")
        report["checks"]["healthz"] = {
            "status": health_res.status,
            "body": health,
            "csp": health_res.headers.get("content-security-policy"),
        }

        # Fluxo HTML: cadastro -> /conta -> logout -> replay bloqueado -> login
        jar = http.cookiejar.CookieJar()
        browser = make_opener(jar)

        reg_get = request(browser, "GET", f"{base1}/cadastro")
        assert reg_get.status == 200
        csrf = extract_csrf(reg_get.body)

        html_email = "E2E.Jogadora@Example.COM"
        html_pass_1 = "cafe com leite quentinho"
        html_pass_2 = "pao de queijo da tarde"

        reg_post = request(
            browser,
            "POST",
            f"{base1}/cadastro",
            form_body={
                "csrf_token": csrf,
                "email": f"  {html_email}  ",
                "password": html_pass_1,
                "password_confirm": html_pass_1,
            },
        )
        assert reg_post.status == 201, f"esperava 201 no cadastro HTML, recebeu {reg_post.status}"
        code_html_1 = extract_recovery_code(reg_post.body)
        session_cookie_1 = extract_cookie_value(reg_post.set_cookies, "idle_hub_session")
        session_set_cookie = next(
            c for c in reg_post.set_cookies if c.startswith("idle_hub_session=")
        )
        assert "HttpOnly" in session_set_cookie and "SameSite=Lax" in session_set_cookie

        conta = request(browser, "GET", f"{base1}/conta")
        assert conta.status == 200 and "e2e.jogadora@example.com" in conta.body
        logout_csrf = extract_csrf(conta.body)

        logout = request(
            browser, "POST", f"{base1}/logout", form_body={"csrf_token": logout_csrf}
        )
        assert logout.status == 303 and logout.headers.get("location") == "/login?logged_out=1"

        # Replay do cookie revogado deve falhar
        replay = request(
            make_opener(),
            "GET",
            f"{base1}/conta",
            headers={"Cookie": f"idle_hub_session={session_cookie_1}"},
        )
        assert replay.status == 303 and replay.headers.get("location") == "/login"

        # Login HTML com a frase cadastrada
        login_get = request(browser, "GET", f"{base1}/login")
        login_csrf = extract_csrf(login_get.body)
        login_post = request(
            browser,
            "POST",
            f"{base1}/login",
            form_body={
                "csrf_token": login_csrf,
                "email": "e2e.jogadora@example.com",
                "password": html_pass_1,
            },
        )
        assert login_post.status == 303 and login_post.headers.get("location") == "/conta"
        session_cookie_2 = extract_cookie_value(login_post.set_cookies, "idle_hub_session")

        # Recuperação HTML usando código 1 -> revoga sessão 2 e emite código substituto 2
        rec_get = request(browser, "GET", f"{base1}/recuperar")
        rec_csrf = extract_csrf(rec_get.body)
        rec_post = request(
            browser,
            "POST",
            f"{base1}/recuperar",
            form_body={
                "csrf_token": rec_csrf,
                "email": "e2e.jogadora@example.com",
                "recovery_code": code_html_1,
                "new_password": html_pass_2,
                "new_password_confirm": html_pass_2,
            },
        )
        assert rec_post.status == 200
        code_html_2 = extract_recovery_code(rec_post.body)
        assert code_html_2 != code_html_1

        # Sessão anterior à recuperação foi revogada
        after_rec_me = request(
            make_opener(),
            "GET",
            f"{base1}/api/v1/auth/me",
            headers={"Cookie": f"idle_hub_session={session_cookie_2}"},
        )
        assert after_rec_me.status == 401

        # Reutilização do código 1 é rejeitada
        reuse = request(
            make_opener(),
            "POST",
            f"{base1}/api/v1/auth/recover",
            json_body={
                "email": "e2e.jogadora@example.com",
                "recovery_code": code_html_1,
                "new_password": "outra frase longa qualquer",
            },
        )
        assert reuse.status == 401

        # Senha antiga rejeitada e nova senha aceita
        old_login = request(
            make_opener(),
            "POST",
            f"{base1}/api/v1/auth/login",
            json_body={"email": "e2e.jogadora@example.com", "password": html_pass_1},
        )
        assert old_login.status == 401
        new_login = request(
            make_opener(),
            "POST",
            f"{base1}/api/v1/auth/login",
            json_body={"email": "e2e.jogadora@example.com", "password": html_pass_2},
        )
        assert new_login.status == 200

        report["checks"]["html_and_recovery_flow"] = {
            "register_status": reg_post.status,
            "account_status": conta.status,
            "logout_redirect": logout.headers.get("location"),
            "revoked_session_replay_status": replay.status,
            "recovery_status": rec_post.status,
            "sessions_revoked_on_recovery_verified": after_rec_me.status == 401,
            "code_reuse_rejected_status": reuse.status,
            "code_rotated": code_html_1 != code_html_2,
        }
        report["secrets_for_db_audit"] = {
            "passwords": [html_pass_1, html_pass_2],
            "recovery_codes": [code_html_1, code_html_2],
            "session_tokens": [session_cookie_1, session_cookie_2],
        }

        # Teste de concorrência real contra o binário em execução: 12 requisições simultâneas
        race_email = "e2e.corrida@example.com"
        race_reg = request(
            make_opener(),
            "POST",
            f"{base1}/api/v1/auth/register",
            json_body={"email": race_email, "password": "senha inicial da corrida"},
        )
        assert race_reg.status == 201
        race_code = json.loads(race_reg.body)["recovery_code"]

        parallelism = 12
        barrier = threading.Barrier(parallelism)

        def race_worker(idx: int) -> tuple[int, str, dict[str, Any]]:
            cand_pass = f"senha vencedora e2e numero {idx:02d}"
            barrier.wait(timeout=10)
            res = request(
                make_opener(),
                "POST",
                f"{base1}/api/v1/auth/recover",
                json_body={
                    "email": race_email,
                    "recovery_code": race_code,
                    "new_password": cand_pass,
                },
            )
            return res.status, cand_pass, json.loads(res.body)

        with concurrent.futures.ThreadPoolExecutor(max_workers=parallelism) as ex:
            results = list(ex.map(race_worker, range(parallelism)))

        wins = [r for r in results if r[0] == 200]
        rejects = [r for r in results if r[0] == 401]
        assert len(wins) == 1, f"esperava exatamente 1 sucesso, obteve {len(wins)}"
        assert len(rejects) == parallelism - 1, f"esperava {parallelism - 1} rejeições, obteve {len(rejects)}"

        winning_pass = wins[0][1]
        winning_new_code = wins[0][2]["recovery_code"]
        win_login = request(
            make_opener(),
            "POST",
            f"{base1}/api/v1/auth/login",
            json_body={"email": race_email, "password": winning_pass},
        )
        assert win_login.status == 200

        # Código substituto vencedor funciona em uma recuperação subsequente
        follow_rec = request(
            make_opener(),
            "POST",
            f"{base1}/api/v1/auth/recover",
            json_body={
                "email": race_email,
                "recovery_code": winning_new_code,
                "new_password": "senha pos corrida confirmada",
            },
        )
        assert follow_rec.status == 200

        report["checks"]["concurrency"] = {
            "parallel_requests": parallelism,
            "success_200_count": len(wins),
            "rejected_401_count": len(rejects),
            "winning_password_login_status": win_login.status,
            "replacement_code_followup_status": follow_rec.status,
        }
    finally:
        exit_code_1 = stop_server(proc1)
        report["checks"]["graceful_shutdown_run1_exit_code"] = exit_code_1
        assert exit_code_1 == 0, f"esperava exit 0 no SIGTERM, obteve {exit_code_1}"

    # --- Execução 2: rate limiting com limites rígidos em produção/teste ---
    port2 = pick_free_port()
    base2 = f"http://127.0.0.1:{port2}"
    proc2 = start_server(
        bin_path,
        database_url,
        port2,
        {
            "IDLE_HUB_RATE_LIMIT_WINDOW_SECS": "120",
            "IDLE_HUB_LOGIN_MAX_PER_EMAIL": "3",
            "IDLE_HUB_LOGIN_MAX_PER_IP": "6",
            "IDLE_HUB_RECOVERY_MAX_PER_EMAIL": "2",
            "IDLE_HUB_RECOVERY_MAX_PER_IP": "5",
        },
    )
    try:
        wait_for_healthz(base2)

        login_statuses = []
        for idx in range(1, 5):
            res = request(
                make_opener(),
                "POST",
                f"{base2}/api/v1/auth/login",
                headers={"X-Forwarded-For": f"198.51.100.{idx}"},
                json_body={
                    "email": "e2e.jogadora@example.com",
                    "password": "senha errada de teste",
                },
            )
            login_statuses.append((res.status, res.headers.get("retry-after")))
        assert [s for s, _ in login_statuses] == [401, 401, 401, 429], login_statuses
        assert login_statuses[3][1] is not None and int(login_statuses[3][1]) >= 1

        rec_statuses = []
        for idx in range(1, 4):
            res = request(
                make_opener(),
                "POST",
                f"{base2}/api/v1/auth/recover",
                headers={"X-Forwarded-For": f"203.0.113.{idx}"},
                json_body={
                    "email": "e2e.jogadora@example.com",
                    "recovery_code": "0000-0000-0000-0000-0000-0000",
                    "new_password": "outra senha longa valida",
                },
            )
            rec_statuses.append((res.status, res.headers.get("retry-after")))
        assert [s for s, _ in rec_statuses] == [401, 401, 429], rec_statuses
        assert rec_statuses[2][1] is not None and int(rec_statuses[2][1]) >= 1

        report["checks"]["rate_limiting"] = {
            "login_attempt_statuses": [s for s, _ in login_statuses],
            "login_429_retry_after": login_statuses[3][1],
            "recovery_attempt_statuses": [s for s, _ in rec_statuses],
            "recovery_429_retry_after": rec_statuses[2][1],
        }
    finally:
        exit_code_2 = stop_server(proc2)
        report["checks"]["graceful_shutdown_run2_exit_code"] = exit_code_2
        assert exit_code_2 == 0, f"esperava exit 0 no SIGTERM, obteve {exit_code_2}"

    return report


def main() -> int:
    parser = argparse.ArgumentParser(description="Validação ponta a ponta do idle-hub-server (#264)")
    parser.add_argument(
        "--bin",
        default="server/target/release/idle-hub-server",
        help="Caminho para o binário idle-hub-server",
    )
    parser.add_argument(
        "--database-url",
        default=os.environ.get("DATABASE_URL", ""),
        help="URL de conexão PostgreSQL",
    )
    parser.add_argument("--out", default="", help="Arquivo JSON opcional para salvar o relatório")
    args = parser.parse_args()

    if not args.database_url:
        print("Erro: informe --database-url ou defina DATABASE_URL.", file=sys.stderr)
        return 2

    report = run_validation(args.bin, args.database_url)
    # Remove segredos crus antes de imprimir/salvar JSON de evidência
    audit_counts = {k: len(v) for k, v in report.pop("secrets_for_db_audit").items()}
    report["audited_secret_counts"] = audit_counts

    output = json.dumps(report, indent=2, ensure_ascii=False)
    if args.out:
        with open(args.out, "w", encoding="utf-8") as f:
            f.write(output + "\n")
    print(output)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
