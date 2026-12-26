#!/usr/bin/env python3
"""Suíte reproduzível de validação end-to-end do Idle Hub (#261).

Executa o binário real Rust + AppKit + WebKit + SQLite (`idle-hub`) e comprova:
1. Critério 1: rejeição de URLs não-HTTPS com orientação clara, abertura via painel +,
   área principal exibindo somente o jogo selecionado e sidebar agrupada por jogo/conta.
2. Critério 2: 4 sessões simultâneas do mesmo jogo mantêm cookies, localStorage, IndexedDB
   e saves totalmente isolados; a 5a sessão simultânea (nova ou reativação) é bloqueada
   com orientação clara ao usuário.
3. Critério 3: o limite de 4 sessões é independente entre jogos distintos (4/4 no Jogo A
   não bloqueia abrir 4/4 no Jogo B), e reabrir o app restaura grupos, contas, UUIDs de
   perfil e estado isolado do WebKit, sem gravar dados dos jogos no SQLite.
4. Garantias #260: CFBundleIdentifier fixo (com.idlehub.macos), WKInactiveSchedulingPolicy::None,
   asserção NSProcessInfo ativa apenas com >=1 sessão e setHidden(true) nas WebViews ocultas.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import signal
import socket
import sqlite3
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any


GAME_A_URL = "https://pmotschmann.github.io/Evolve/"
GAME_A_ALT_URL = "https://www.pmotschmann.github.io/Evolve/?tab=extra"
GAME_B_URL = "https://trimps.github.io/"
TEST_KEYCHAIN_SERVICE = "com.idlehub.macos.tabs261-test"
TEST_LOGIN_VAULT_SERVICE = "com.idlehub.macos.tabs261-test-login"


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
        time.sleep(0.25)
    raise RuntimeError(f"Timeout aguardando socket {sock_path}: {last_err}")


class IdleHubProcess:
    def __init__(self, binary: Path, state_dir: Path, sock_path: Path):
        self.binary = binary
        self.state_dir = state_dir
        self.sock_path = sock_path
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
        time.sleep(1.2)


def assert_true(cond: bool, message: str) -> None:
    if not cond:
        raise AssertionError(message)


def wait_page_ready(
    app: IdleHubProcess,
    account_id: str,
    expected_host: str,
    required_selector: str | None = None,
    timeout: float = 35.0,
) -> dict[str, Any]:
    deadline = time.monotonic() + timeout
    last_val: Any = None
    sel_check = (
        f"Boolean(document.querySelector({json.dumps(required_selector)}))"
        if required_selector
        else "true"
    )
    script = (
        f"JSON.stringify({{href: location.href, host: location.host, "
        f"title: document.title, readyState: document.readyState, hasSelector: {sel_check}}})"
    )
    while time.monotonic() < deadline:
        resp = app.raw_cmd(
            {
                "cmd": "eval_js",
                "account_id": account_id,
                "script": script,
            }
        )
        if resp.get("ok"):
            val = resp["data"].get("result")
            last_val = val
            if (
                isinstance(val, dict)
                and val.get("host") == expected_host
                and val.get("readyState") == "complete"
                and bool(val.get("title"))
                and bool(val.get("hasSelector"))
            ):
                return val
        time.sleep(0.5)
    raise RuntimeError(
        f"Página da conta {account_id} não ficou pronta em {expected_host}: último={last_val}"
    )


def seed_account_storage(app: IdleHubProcess, account_id: str, tag: str, token: str, clicks: int) -> dict[str, Any]:
    script = f"""(() => {{
        const tag = {json.dumps(tag)};
        const token = {json.dumps(token)};
        document.cookie = `idle_hub_e2e=${{tag}}:${{token}}; path=/; max-age=86400; SameSite=Lax`;
        localStorage.setItem('idle_hub_e2e_account', tag);
        localStorage.setItem('idle_hub_e2e_token', token);
        let clicked = 0;
        const btn = document.querySelector('#evolution .button, .action .button, button');
        if (btn && {clicks} > 0) {{
            for (let i = 0; i < {clicks}; i++) {{ btn.click(); clicked++; }}
        }}
        return JSON.stringify({{
            href: location.href,
            title: document.title,
            cookie: document.cookie,
            lsAccount: localStorage.getItem('idle_hub_e2e_account'),
            lsToken: localStorage.getItem('idle_hub_e2e_token'),
            clicked,
            evolvedLen: (localStorage.getItem('evolved') || '').length
        }});
    }})()"""
    res = app.cmd({"cmd": "eval_js", "account_id": account_id, "script": script})["result"]

    # Grava também em IndexedDB (assíncrono via callback -> guarda resultado em window.__ih_idb_done)
    idb_write = f"""(() => {{
        window.__ih_idb_done = 'pending';
        const req = indexedDB.open('idle_hub_261_db', 1);
        req.onupgradeneeded = () => {{
            const db = req.result;
            if (!db.objectStoreNames.contains('profiles')) {{
                db.createObjectStore('profiles', {{ keyPath: 'id' }});
            }}
        }};
        req.onsuccess = () => {{
            const db = req.result;
            const tx = db.transaction('profiles', 'readwrite');
            tx.objectStore('profiles').put({{ id: 'current', tag: {json.dumps(tag)}, token: {json.dumps(token)} }});
            tx.oncomplete = () => {{ db.close(); window.__ih_idb_done = 'ok'; }};
            tx.onerror = () => {{ db.close(); window.__ih_idb_done = 'tx_err'; }};
        }};
        req.onerror = () => {{ window.__ih_idb_done = 'open_err'; }};
        return 'started';
    }})()"""
    app.cmd({"cmd": "eval_js", "account_id": account_id, "script": idb_write})
    deadline = time.monotonic() + 8.0
    while time.monotonic() < deadline:
        st = app.cmd({"cmd": "eval_js", "account_id": account_id, "script": "window.__ih_idb_done"})["result"]
        if st == "ok":
            break
        time.sleep(0.2)
    else:
        raise RuntimeError(f"IndexedDB write timeout para {tag}")
    return res


def read_account_storage(app: IdleHubProcess, account_id: str) -> dict[str, Any]:
    read_idb = """(() => {
        window.__ih_idb_read = "__pending__";
        const req = indexedDB.open('idle_hub_261_db', 1);
        req.onupgradeneeded = () => {
            const db = req.result;
            if (!db.objectStoreNames.contains('profiles')) {
                db.createObjectStore('profiles', { keyPath: 'id' });
            }
        };
        req.onsuccess = () => {
            const db = req.result;
            const tx = db.transaction('profiles', 'readonly');
            const getReq = tx.objectStore('profiles').get('current');
            getReq.onsuccess = () => {
                db.close();
                window.__ih_idb_read = JSON.stringify(getReq.result || null);
            };
            getReq.onerror = () => {
                db.close();
                window.__ih_idb_read = '"err"';
            };
        };
        req.onerror = () => { window.__ih_idb_read = '"open_err"'; };
        return 'reading';
    })()"""
    app.cmd({"cmd": "eval_js", "account_id": account_id, "script": read_idb})
    idb_val: Any = None
    deadline = time.monotonic() + 8.0
    while time.monotonic() < deadline:
        raw = app.cmd({"cmd": "eval_js", "account_id": account_id, "script": "window.__ih_idb_read"})["result"]
        if raw not in (None, "<null>", "__pending__"):
            idb_val = raw
            break
        time.sleep(0.2)

    sync_val = app.cmd(
        {
            "cmd": "eval_js",
            "account_id": account_id,
            "script": """JSON.stringify({
                href: location.href,
                title: document.title,
                cookie: document.cookie,
                lsAccount: localStorage.getItem('idle_hub_e2e_account'),
                lsToken: localStorage.getItem('idle_hub_e2e_token'),
                evolvedLen: (localStorage.getItem('evolved') || '').length,
                evolvedPrefix: (localStorage.getItem('evolved') || '').slice(0, 28)
            })""",
        }
    )["result"]
    sync_val["idb"] = idb_val
    return sync_val


def run_validation(binary: Path) -> dict[str, Any]:
    state_dir = Path(tempfile.mkdtemp(prefix="idle-hub-261-e2e-"))
    sock_path = Path(f"/tmp/ih-261-{os.getpid()}.sock")
    report: dict[str, Any] = {
        "binary": str(binary),
        "state_dir": str(state_dir),
        "timestamp_iso": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
        "checks": {},
    }

    try:
        print("=== [RUN 1] Abertura, validação HTTPS, isolamento 4 contas e limites independentes ===")
        with IdleHubProcess(binary, state_dir, sock_path) as app1:
            st0 = app1.status()
            assert_true(st0["main_view_mode"] == "new_tab", f"Esperado new_tab inicial: {st0}")
            assert_true(st0["active_webviews_count"] == 0, "Esperado 0 WebViews iniciais")
            assert_true(
                st0["activity_assertion_active"] is False,
                "Asserção NSProcessInfo deve estar desligada com 0 sessões (#260)",
            )
            assert_true(st0["scheduling_policy"] == "none", "Política padrão deve ser none (#260)")
            report["checks"]["initial_empty_state"] = {
                "passed": True,
                "main_view_mode": st0["main_view_mode"],
                "activity_assertion_active": st0["activity_assertion_active"],
            }
            print("  [OK] Estado inicial vazio: painel Nova Aba aberto, 0 WebViews, anti-App-Nap inativo.")

            # 1. Validação de URLs não-HTTPS no painel +
            rejected_urls = []
            for bad_url in [
                "http://pmotschmann.github.io/Evolve/",
                "file:///etc/passwd",
                "pmotschmann.github.io/Evolve/",
                "https://user:secret@example.com/game",
            ]:
                resp = app1.raw_cmd(
                    {
                        "cmd": "submit_new_tab",
                        "url": bad_url,
                        "game_name": "Teste Inválido",
                        "account_name": "Conta X",
                    }
                )
                assert_true(resp.get("ok") is False, f"URL inválida deveria ser rejeitada: {bad_url}")
                err_msg = resp.get("error", "")
                st_err = app1.status()
                assert_true(
                    st_err.get("new_tab_error") == err_msg,
                    f"Erro inline da UI divergiu para {bad_url}: {st_err.get('new_tab_error')} vs {err_msg}",
                )
                assert_true(st_err["active_webviews_count"] == 0, "URL inválida não pode abrir WebView")
                rejected_urls.append({"url": bad_url, "error": err_msg})
            report["checks"]["https_url_rejection"] = {"passed": True, "cases": rejected_urls}
            print(f"  [OK] {len(rejected_urls)} URLs inválidas/não-HTTPS rejeitadas com orientação clara na UI.")

            # 2. Abrir 4 contas do Jogo A (Evolve Idle) pela interface nativa +
            evolve_accounts: list[dict[str, Any]] = []
            for idx in range(1, 5):
                app1.cmd({"cmd": "open_new_tab_panel", "group_id": None})
                res = app1.cmd(
                    {
                        "cmd": "submit_new_tab",
                        "url": GAME_A_URL,
                        "game_name": "Evolve Idle",
                        "account_name": f"Evolve {idx}",
                    }
                )
                acc = res["account"]
                st = res["status"]
                assert_true(st["main_view_mode"] == "game", "Área principal deve mostrar somente o jogo")
                assert_true(
                    st["visible_webview_account_ids"] == [acc["id"]],
                    f"Apenas o jogo selecionado deve estar visível: {st['visible_webview_account_ids']}",
                )
                assert_true(
                    st["activity_assertion_active"] is True,
                    "Asserção NSProcessInfo deve ficar ativa com >=1 sessão",
                )
                evolve_accounts.append(acc)

            st_a4 = app1.status()
            assert_true(len(st_a4["sidebar_groups"]) == 1, "As 4 contas devem ficar em 1 grupo")
            group_a = st_a4["sidebar_groups"][0]
            assert_true(group_a["name"] == "Evolve Idle", f"Nome do grupo inesperado: {group_a}")
            assert_true(group_a["group_key"] == "pmotschmann.github.io", "group_key inesperado")
            assert_true(group_a["active_count"] == 4, "Esperadas 4 sessões ativas no Jogo A")
            uuids_a = {a["data_store_uuid"] for a in group_a["accounts"]}
            assert_true(len(uuids_a) == 4, "Os 4 perfis devem possuir UUIDs distintos")
            print("  [OK] 4 contas do Jogo A (Evolve Idle) abertas no mesmo grupo com 4 UUIDs distintos.")

            # Aguarda carregamento real e grava estado distinto em cada uma das 4 sessões
            evolve_seed_results = []
            for idx, acc in enumerate(evolve_accounts, start=1):
                app1.cmd({"cmd": "select_account", "account_id": acc["id"]})
                st_sel = app1.status()
                assert_true(
                    st_sel["visible_webview_account_ids"] == [acc["id"]],
                    "Ao alternar conta, somente a WebView selecionada deve ficar visível",
                )
                wait_page_ready(
                    app1,
                    acc["id"],
                    "pmotschmann.github.io",
                    required_selector="#evolution .button, .action .button, button",
                    timeout=35.0,
                )
                seeded = seed_account_storage(
                    app1,
                    acc["id"],
                    tag=f"evolve-{idx}",
                    token=f"tok-evolve-{idx}-{acc['data_store_uuid'][:8]}",
                    clicks=idx * 3,
                )
                evolve_seed_results.append(seeded)

            # Aguarda autosave do Evolve Idle gravar o localStorage 'evolved'
            time.sleep(3.5)

            # Confirma 4 WebContent PIDs distintos e isolamento imediato ao alternar contas
            st_a4_loaded = app1.status()
            web_pids_a = [
                a["web_content_pid"]
                for a in st_a4_loaded["sidebar_groups"][0]["accounts"]
                if a["web_content_pid"] > 0
            ]
            assert_true(len(set(web_pids_a)) == 4, f"Esperados 4 WebContent PIDs distintos: {web_pids_a}")

            run1_evolve_reads = []
            for idx, acc in enumerate(evolve_accounts, start=1):
                app1.cmd({"cmd": "select_account", "account_id": acc["id"]})
                snap = read_account_storage(app1, acc["id"])
                expected_tag = f"evolve-{idx}"
                expected_tok = f"tok-evolve-{idx}-{acc['data_store_uuid'][:8]}"
                assert_true(snap["lsAccount"] == expected_tag, f"localStorage divergente: {snap}")
                assert_true(snap["lsToken"] == expected_tok, f"token divergente: {snap}")
                assert_true(
                    f"idle_hub_e2e={expected_tag}:{expected_tok}" in snap["cookie"],
                    f"cookie divergente: {snap}",
                )
                assert_true(
                    isinstance(snap["idb"], dict) and snap["idb"].get("tag") == expected_tag,
                    f"IndexedDB divergente: {snap}",
                )
                run1_evolve_reads.append(snap)
            print("  [OK] 4 contas de Evolve Idle com 4 processos WebContent e cookies/localStorage/IndexedDB isolados.")

            # 3. Bloqueio da 5a sessão simultânea no mesmo jogo (mesma URL e variante www.)
            fifth_resp = app1.raw_cmd(
                {
                    "cmd": "submit_new_tab",
                    "url": GAME_A_URL,
                    "game_name": "Evolve Idle",
                    "account_name": "Evolve 5",
                }
            )
            assert_true(fifth_resp.get("ok") is False, "5a sessão no Jogo A deveria ser bloqueada")
            fifth_err = fifth_resp.get("error", "")
            assert_true(
                "Limite de 4 sessões simultâneas" in fifth_err and "Encerre uma sessão" in fifth_err,
                f"Mensagem de bloqueio pouco clara: {fifth_err}",
            )
            assert_true(
                app1.status().get("new_tab_error") == fifth_err,
                "Erro de limite deve aparecer no banner inline do painel +",
            )

            fifth_www_resp = app1.raw_cmd(
                {
                    "cmd": "submit_new_tab",
                    "url": GAME_A_ALT_URL,
                    "game_name": "Outro Nome Tentando Burle",
                    "account_name": "Evolve 5 www",
                }
            )
            assert_true(
                fifth_www_resp.get("ok") is False,
                "Variante www/query da mesma origem também deve ser bloqueada no limite 4/4",
            )
            report["checks"]["fifth_session_blocked"] = {
                "passed": True,
                "error_message": fifth_err,
                "www_variant_error": fifth_www_resp.get("error"),
            }
            print("  [OK] 5a sessão simultânea no Jogo A bloqueada com orientação clara (incluindo variante www).")

            # 4. Independência do limite: abrir 4 contas no Jogo B (Trimps) com Jogo A cheio (4/4)
            trimps_accounts: list[dict[str, Any]] = []
            for idx in range(1, 5):
                res_b = app1.cmd(
                    {
                        "cmd": "submit_new_tab",
                        "url": GAME_B_URL,
                        "game_name": "Trimps",
                        "account_name": f"Trimps {idx}",
                    }
                )
                trimps_accounts.append(res_b["account"])

            # Verifica carregamento real no Trimps 1 e grava marcador distinto
            app1.cmd({"cmd": "select_account", "account_id": trimps_accounts[0]["id"]})
            wait_page_ready(app1, trimps_accounts[0]["id"], "trimps.github.io", timeout=35.0)
            seed_account_storage(
                app1,
                trimps_accounts[0]["id"],
                tag="trimps-1",
                token=f"tok-trimps-1-{trimps_accounts[0]['data_store_uuid'][:8]}",
                clicks=0,
            )

            # 5a sessão no Jogo B também bloqueada (painel + permanece aberto com erro inline)
            fifth_b = app1.raw_cmd(
                {
                    "cmd": "submit_new_tab",
                    "url": GAME_B_URL,
                    "game_name": "Trimps",
                    "account_name": "Trimps 5",
                }
            )
            assert_true(fifth_b.get("ok") is False, "5a sessão no Jogo B deveria ser bloqueada")
            st_new_tab_err = app1.status()
            assert_true(
                st_new_tab_err["main_view_mode"] == "new_tab"
                and st_new_tab_err["visible_webview_account_ids"] == [],
                "Enquanto o painel + exibe erro de limite, todas as WebViews ficam ocultas",
            )
            # Cancelar o painel + retorna imediatamente ao último jogo selecionado (somente 1 WebView visível)
            st_both = app1.cmd({"cmd": "cancel_new_tab"})
            assert_true(len(st_both["sidebar_groups"]) == 2, "Sidebar deve exibir 2 grupos de jogo")
            assert_true(st_both["active_webviews_count"] == 8, "Esperadas 8 WebViews ativas (4 + 4)")
            assert_true(
                st_both["main_view_mode"] == "game"
                and st_both["visible_webview_account_ids"] == [trimps_accounts[0]["id"]],
                f"Apenas 1 WebView deve ficar visível na área principal: {st_both['visible_webview_account_ids']}",
            )
            print("  [OK] Independência comprovada: Jogo B abriu 4/4 com Jogo A em 4/4 e bloqueou a 5a do Jogo B.")

            # 5. Encerrar 1 sessão do Jogo A libera vaga apenas no Jogo A (não no Jogo B), e reativação respeita limite
            app1.cmd({"cmd": "close_session", "account_id": evolve_accounts[3]["id"]})
            # Jogo B ainda bloqueado em 4/4
            still_blocked_b = app1.raw_cmd(
                {
                    "cmd": "submit_new_tab",
                    "url": GAME_B_URL,
                    "game_name": "Trimps",
                    "account_name": "Trimps 5",
                }
            )
            assert_true(
                still_blocked_b.get("ok") is False,
                "Encerrar sessão no Jogo A não pode liberar vaga no Jogo B",
            )
            # Jogo A agora aceita abrir Evolve 5
            evolve_5 = app1.cmd(
                {
                    "cmd": "submit_new_tab",
                    "url": GAME_A_URL,
                    "game_name": "Evolve Idle",
                    "account_name": "Evolve 5",
                }
            )["account"]
            # Com Evolve 1, 2, 3 e 5 ativas (4/4), tentar reabrir Evolve 4 salva deve ser bloqueado com aviso na sidebar
            reactivate_blocked = app1.raw_cmd(
                {"cmd": "select_account", "account_id": evolve_accounts[3]["id"]}
            )
            assert_true(
                reactivate_blocked.get("ok") is False,
                "Reativar 5a conta salva no mesmo jogo deveria ser bloqueado",
            )
            assert_true(
                app1.status().get("sidebar_notice") == reactivate_blocked.get("error"),
                "Aviso de bloqueio ao reativar deve aparecer na sidebar",
            )
            # Encerra Evolve 5 (fica salva inativa) e reabre Evolve 4 (preservando o UUID e dados originais!)
            app1.cmd({"cmd": "close_session", "account_id": evolve_5["id"]})
            reopened_4 = app1.cmd(
                {"cmd": "select_account", "account_id": evolve_accounts[3]["id"]}
            )["account"]
            assert_true(
                reopened_4["data_store_uuid"] == evolve_accounts[3]["data_store_uuid"],
                "Reabrir conta encerrada deve manter exatamente o mesmo UUID de perfil",
            )
            wait_page_ready(app1, evolve_accounts[3]["id"], "pmotschmann.github.io", timeout=35.0)
            reopened_4_storage = read_account_storage(app1, evolve_accounts[3]["id"])
            assert_true(
                reopened_4_storage["lsAccount"] == "evolve-4",
                f"Conta 4 reaberta perdeu dados isolados: {reopened_4_storage}",
            )
            print("  [OK] Ciclo encerrar -> abrir 5a -> bloquear reativação -> reabrir preservando UUID/dados validado.")

            # 6. Valida diretriz #260 de setHidden(true) quando a janela é ocultada
            app1.cmd({"cmd": "window", "state": "hidden"})
            st_hidden = app1.status()
            assert_true(
                st_hidden["visible_webview_account_ids"] == [],
                f"Com janela oculta todas WebViews devem ter setHidden(true): {st_hidden['visible_webview_account_ids']}",
            )
            app1.cmd({"cmd": "window", "state": "visible"})
            st_before_restart = app1.status()
            assert_true(
                st_before_restart["visible_webview_account_ids"] == [evolve_accounts[3]["id"]],
                "Ao voltar visível, apenas a conta selecionada deve ficar visível",
            )
            report["checks"]["independent_limits_and_lifecycle"] = {
                "passed": True,
                "game_a_active": 4,
                "game_a_saved_inactive": 1,
                "game_b_active": 4,
                "hidden_window_visible_webviews": st_hidden["visible_webview_account_ids"],
                "reopened_account4_uuid_preserved": True,
                "reopened_account4_storage": reopened_4_storage,
            }

        # Inspeção direta do SQLite (sem dados de jogo) e dos diretórios WebKit em disco
        db_path = state_dir / "idle-hub.sqlite3"
        assert_true(db_path.exists(), f"Banco SQLite não encontrado em {db_path}")
        conn = sqlite3.connect(str(db_path))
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
            f"Tabelas SQLite inesperadas: {tables}",
        )
        raw_db_bytes = db_path.read_bytes()
        for forbidden in [b"idle_hub_e2e", b"tok-evolve-", b"tok-trimps-"]:
            assert_true(
                forbidden not in raw_db_bytes,
                f"Dados do jogo vazaram para o SQLite: {forbidden!r}",
            )
        conn.close()

        webkit_root = Path.home() / "Library" / "WebKit" / "com.idlehub.macos"
        expected_uuids = {a["data_store_uuid"].upper() for a in evolve_accounts}
        found_webkit_dirs = []
        if webkit_root.exists():
            for p in webkit_root.rglob("*"):
                if p.is_dir() and p.name.upper() in expected_uuids:
                    found_webkit_dirs.append(str(p))
        assert_true(
            len(set(found_webkit_dirs)) == 4,
            f"Esperados 4 diretórios WKWebsiteDataStore em {webkit_root}, encontrados: {found_webkit_dirs}",
        )
        report["checks"]["sqlite_and_webkit_disk"] = {
            "passed": True,
            "sqlite_tables": tables,
            "no_game_data_in_sqlite": True,
            "webkit_data_store_dirs": sorted(set(found_webkit_dirs)),
        }
        print("  [OK] SQLite contém apenas metadados do hub e WebKit persistiu 4 diretórios UUID em disco.")

        print("\n=== [RUN 2] Reabertura completa do app (restauração de grupos, perfis e sessões) ===")
        with IdleHubProcess(binary, state_dir, sock_path) as app2:
            st_reopened = app2.status()
            assert_true(len(st_reopened["sidebar_groups"]) == 2, "Grupos não foram restaurados")
            assert_true(
                st_reopened["selected_account_id"] == evolve_accounts[3]["id"],
                "Conta selecionada não foi restaurada",
            )
            assert_true(
                st_reopened["visible_webview_account_ids"] == [evolve_accounts[3]["id"]],
                "Somente a conta restaurada selecionada deve ficar visível",
            )

            restored_group_a = st_reopened["sidebar_groups"][0]
            restored_group_b = st_reopened["sidebar_groups"][1]
            assert_true(
                restored_group_a["active_count"] == 4 and len(restored_group_a["accounts"]) == 5,
                f"Grupo A restaurado incorretamente: {restored_group_a}",
            )
            assert_true(
                restored_group_b["active_count"] == 4 and len(restored_group_b["accounts"]) == 4,
                f"Grupo B restaurado incorretamente: {restored_group_b}",
            )

            # ZERO gravações na Run 2: confirma restauração independente dos 4 perfis do Jogo A + Jogo B
            run2_evolve_reads = []
            for idx, acc in enumerate(evolve_accounts, start=1):
                app2.cmd({"cmd": "select_account", "account_id": acc["id"]})
                wait_page_ready(app2, acc["id"], "pmotschmann.github.io", timeout=35.0)
                snap = read_account_storage(app2, acc["id"])
                expected_tag = f"evolve-{idx}"
                expected_tok = f"tok-evolve-{idx}-{acc['data_store_uuid'][:8]}"
                assert_true(
                    snap["lsAccount"] == expected_tag and snap["lsToken"] == expected_tok,
                    f"localStorage não restaurado após reinício na conta {idx}: {snap}",
                )
                assert_true(
                    f"idle_hub_e2e={expected_tag}:{expected_tok}" in snap["cookie"],
                    f"Cookie não restaurado após reinício na conta {idx}: {snap}",
                )
                assert_true(
                    isinstance(snap["idb"], dict) and snap["idb"].get("tag") == expected_tag,
                    f"IndexedDB não restaurado após reinício na conta {idx}: {snap}",
                )
                assert_true(
                    snap["evolvedLen"] > 0,
                    f"Save real do Evolve Idle não foi restaurado na conta {idx}: {snap}",
                )
                run2_evolve_reads.append(
                    {
                        "account_name": acc["account_name"],
                        "data_store_uuid": acc["data_store_uuid"],
                        "ls_account": snap["lsAccount"],
                        "ls_token": snap["lsToken"],
                        "cookie_matched": True,
                        "idb_tag": snap["idb"]["tag"],
                        "evolved_save_len": snap["evolvedLen"],
                    }
                )

            app2.cmd({"cmd": "select_account", "account_id": trimps_accounts[0]["id"]})
            wait_page_ready(app2, trimps_accounts[0]["id"], "trimps.github.io", timeout=35.0)
            trimps1_read = read_account_storage(app2, trimps_accounts[0]["id"])
            assert_true(
                trimps1_read["lsAccount"] == "trimps-1",
                f"Perfil do Jogo B não restaurado após reinício: {trimps1_read}",
            )

            # Limpa todos os perfis de teste via DeleteAccount e valida desligamento do anti-App-Nap com 0 sessões
            all_ids = (
                [a["id"] for a in evolve_accounts]
                + [evolve_5["id"]]
                + [a["id"] for a in trimps_accounts]
            )
            for acc_id in all_ids:
                app2.cmd({"cmd": "delete_account", "account_id": acc_id})

            st_clean = app2.status()
            assert_true(st_clean["active_webviews_count"] == 0, "Esperado 0 WebViews após limpeza")
            assert_true(len(st_clean["sidebar_groups"]) == 0, "Grupos vazios devem ser removidos")
            assert_true(
                st_clean["activity_assertion_active"] is False,
                "Asserção NSProcessInfo deve ser liberada ao voltar para 0 sessões (#260)",
            )
            assert_true(
                st_clean["main_view_mode"] == "new_tab",
                "Com 0 sessões ativas, painel Nova Aba deve ficar visível",
            )

            report["checks"]["restart_restoration_and_isolation"] = {
                "passed": True,
                "evolve_profiles_restored": run2_evolve_reads,
                "trimps1_ls_account": trimps1_read["lsAccount"],
                "cleanup_activity_assertion_released": not st_clean["activity_assertion_active"],
            }
            print("  [OK] Reabertura do app restaurou 100% dos grupos, contas, UUIDs e dados isolados no WebKit!")
            print("  [OK] Limpeza concluída: 0 sessões, grupos vazios removidos e anti-App-Nap liberado.")

        report["passed_all"] = True
        return report
    finally:
        shutil.rmtree(state_dir, ignore_errors=True)


def main() -> int:
    parser = argparse.ArgumentParser(description="Validação end-to-end do Idle Hub (#261)")
    parser.add_argument("--bin", required=True, type=Path, help="Caminho do binário idle-hub")
    parser.add_argument("--out", required=True, type=Path, help="Arquivo JSON de saída")
    args = parser.parse_args()

    if not args.bin.exists():
        print(f"Binário não encontrado: {args.bin}", file=sys.stderr)
        return 2

    result = run_validation(args.bin)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(result, indent=2, ensure_ascii=False))
    print(f"\nValidação #261 concluída com sucesso! Relatório JSON salvo em {args.out}")
    return 0


if __name__ == "__main__":
    signal.signal(signal.SIGINT, signal.default_int_handler)
    raise SystemExit(main())
