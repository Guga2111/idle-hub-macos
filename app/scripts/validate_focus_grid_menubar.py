#!/usr/bin/env python3
"""Suíte reproduzível de validação end-to-end do Idle Hub (#262).

Executa o binário real Rust + AppKit + WebKit + SQLite (`idle-hub`) e comprova:
1. Critério 1 (Foco <-> Grade): alternância entre visão em foco e visão em grade (2x2 / responsiva
   para até 4 contas) preservando exatamente as mesmas instâncias WKWebView (mesmo instance_id,
   mesmo WebContent PID, mesmo estado volátil em RAM JS), sem recarregar nem misturar cookies,
   localStorage ou IndexedDB; seleção rápida na grade/sidebar e persistência do modo ao reabrir.
2. Critério 2 (Barra de menus e ciclo de janela): fechar janela (⌘W ou botão fechar) oculta via
   orderOut mantendo app no NSStatusItem, NSProcessInfo ativo e todas as contas progredindo em
   segundo plano (Web Worker + setInterval); reabrir pela barra de menus ou Dock restaura o modo
   atual sem reiniciar sessões; Sair (menu da barra de menus) e ⌘Q encerram explicitamente todas
   as sessões ativas, liberam NSProcessInfo e finalizam os processos WebContent com exit 0.
3. Critério 3 (Navegação por teclado e estados visível/minimizado/sem janela): atalhos reais
   AppKit (⌘T, ⌘G, ⌘1-⌘4, ⌘[, ⌘], ⌘W, ⌘M, ⌘Q, Esc), anel keyView funcional (Tab / Shift-Tab),
   firstResponder na WKWebView selecionada e setHidden(true) correto em todas as WKWebViews nos
   estados minimizado e sem janela (mantendo execução em segundo plano).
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
GAME_B_URL = "https://trimps.github.io/"
TEST_KEYCHAIN_SERVICE = "com.idlehub.macos.focusgrid262-test"
TEST_LOGIN_VAULT_SERVICE = "com.idlehub.macos.focusgrid262-test-login"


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


def pid_alive(pid: int) -> bool:
    if pid <= 0:
        return False
    try:
        os.kill(pid, 0)
        return True
    except ProcessLookupError:
        return False
    except PermissionError:
        return True


def wait_pids_exited(pids: list[int], timeout: float = 10.0) -> list[int]:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        alive = [p for p in pids if pid_alive(p)]
        if not alive:
            return []
        time.sleep(0.25)
    return [p for p in pids if pid_alive(p)]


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
            # Estado isolado: serviços de Keychain só de teste (sem ler o cofre real nem pedir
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

    def wait_exit(self, timeout: float = 10.0) -> int:
        assert self.proc is not None
        return self.proc.wait(timeout=timeout)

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
        time.sleep(0.8)


def assert_true(cond: bool, message: str) -> None:
    if not cond:
        raise AssertionError(message)


def all_accounts_map(status: dict[str, Any]) -> dict[str, dict[str, Any]]:
    out: dict[str, dict[str, Any]] = {}
    for grp in status.get("sidebar_groups", []):
        for acc in grp.get("accounts", []):
            out[acc["id"]] = acc
    return out


def wait_page_ready(
    app: IdleHubProcess,
    account_id: str,
    expected_host: str,
    timeout: float = 35.0,
) -> dict[str, Any]:
    deadline = time.monotonic() + timeout
    last_val: Any = None
    script = (
        "JSON.stringify({href: location.href, host: location.host, "
        "title: document.title, readyState: document.readyState})"
    )
    while time.monotonic() < deadline:
        resp = app.raw_cmd({"cmd": "eval_js", "account_id": account_id, "script": script})
        if resp.get("ok"):
            val = resp["data"].get("result")
            last_val = val
            if (
                isinstance(val, dict)
                and val.get("host") == expected_host
                and val.get("readyState") == "complete"
                and bool(val.get("title"))
            ):
                return val
        time.sleep(0.4)
    raise RuntimeError(f"Página da conta {account_id} não ficou pronta: último={last_val}")


def install_session_probe(
    app: IdleHubProcess,
    account_id: str,
    tag: str,
    token: str,
    mem_nonce: str,
) -> dict[str, Any]:
    """Grava estado persistente isolado + marcador volátil em RAM + Web Worker + setInterval."""
    script = f"""(() => {{
        const tag = {json.dumps(tag)};
        const token = {json.dumps(token)};
        const nonce = {json.dumps(mem_nonce)};
        document.cookie = `idle_hub_262=${{tag}}:${{token}}; path=/; max-age=86400; SameSite=Lax`;
        localStorage.setItem('idle_hub_262_tag', tag);
        localStorage.setItem('idle_hub_262_token', token);
        window.__ih262_mem_nonce = nonce;
        window.__ih262_interval_ticks = 0;
        window.__ih262_worker_ticks = 0;
        if (window.__ih262_interval_id) clearInterval(window.__ih262_interval_id);
        window.__ih262_interval_id = setInterval(() => {{
            window.__ih262_interval_ticks += 1;
        }}, 500);
        if (window.__ih262_worker) {{
            try {{ window.__ih262_worker.terminate(); }} catch (_) {{}}
        }}
        const workerSrc = "let n = 0; setInterval(() => {{ n += 1; postMessage(n); }}, 500);";
        const blob = new Blob([workerSrc], {{ type: 'application/javascript' }});
        const w = new Worker(URL.createObjectURL(blob));
        w.onmessage = (e) => {{ window.__ih262_worker_ticks = e.data; }};
        window.__ih262_worker = w;
        return JSON.stringify({{
            tag,
            token,
            nonce: window.__ih262_mem_nonce,
            cookie: document.cookie,
            visibility: document.visibilityState
        }});
    }})()"""
    return app.cmd({"cmd": "eval_js", "account_id": account_id, "script": script})["result"]


def read_session_probe(app: IdleHubProcess, account_id: str) -> dict[str, Any]:
    script = """JSON.stringify({
        cookie: document.cookie,
        lsTag: localStorage.getItem('idle_hub_262_tag'),
        lsToken: localStorage.getItem('idle_hub_262_token'),
        memNonce: window.__ih262_mem_nonce || null,
        intervalTicks: window.__ih262_interval_ticks || 0,
        workerTicks: window.__ih262_worker_ticks || 0,
        visibility: document.visibilityState
    })"""
    return app.cmd({"cmd": "eval_js", "account_id": account_id, "script": script})["result"]


def wait_for_visibility(
    app: IdleHubProcess, account_id: str, expected: str, timeout: float = 3.0
) -> dict[str, Any]:
    deadline = time.monotonic() + timeout
    snap = read_session_probe(app, account_id)
    while snap.get("visibility") != expected and time.monotonic() < deadline:
        time.sleep(0.15)
        snap = read_session_probe(app, account_id)
    return snap


def rects_overlap(a: dict[str, float], b: dict[str, float]) -> bool:
    return (
        a["x"] < b["x"] + b["width"]
        and a["x"] + a["width"] > b["x"]
        and a["y"] < b["y"] + b["height"]
        and a["y"] + a["height"] > b["y"]
    )


def assert_grid_tiles_non_overlapping(tiles: list[dict[str, Any]], expected_count: int) -> None:
    assert_true(
        len(tiles) == expected_count,
        f"Esperados {expected_count} quadros na grade, obtidos {len(tiles)}: {tiles}",
    )
    for i, t in enumerate(tiles):
        assert_true(t["hidden"] is False, f"Quadro {i} da grade deveria estar visível: {t}")
        tf = t["tile_frame"]
        wf = t["webview_frame"]
        assert_true(wf is not None, f"Quadro {i} sem webview_frame: {t}")
        assert_true(
            wf["width"] > 100 and wf["height"] > 100,
            f"WebView do quadro {i} com dimensões inválidas: {wf}",
        )
        assert_true(
            wf["x"] >= tf["x"] - 0.1
            and wf["y"] >= tf["y"] - 0.1
            and wf["x"] + wf["width"] <= tf["x"] + tf["width"] + 0.1
            and wf["y"] + wf["height"] <= tf["y"] + tf["height"] - 20.0,
            f"webview_frame {wf} fora da área útil abaixo do header de tile_frame {tf}",
        )
        for other in tiles[i + 1 :]:
            assert_true(
                not rects_overlap(tf, other["tile_frame"]),
                f"Sobreposição entre quadros {i} e {other['slot_index']}: {tf} vs {other['tile_frame']}",
            )


def run_validation(binary: Path) -> dict[str, Any]:
    state_dir = Path(tempfile.mkdtemp(prefix="idle-hub-262-e2e-"))
    sock_path = Path(f"/tmp/ih-262-{os.getpid()}.sock")
    report: dict[str, Any] = {
        "binary": str(binary),
        "state_dir": str(state_dir),
        "timestamp_iso": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
        "checks": {},
    }
    # Contas que leram `visibilityState=hidden` na Grade com a janela coberta na tela.
    occluded_warnings: list[str] = []

    try:
        print("=== [RUN 1] Foco <-> Grade, Barra de Menus, Minimizado, Sem Janela, Teclado e Sair ===")
        with IdleHubProcess(binary, state_dir, sock_path) as app1:
            st0 = app1.status()
            assert_true(st0["view_mode"] == "focus", f"Modo padrão deve ser focus: {st0}")
            assert_true(st0["status_item_installed"] is True, "NSStatusItem deve estar instalado")
            assert_true(
                st0["new_tab_key_view_chain"]
                == ["url_field", "game_name_field", "account_name_field", "cancel_button", "submit_button"],
                f"Cadeia keyView inesperada no painel Nova Aba: {st0['new_tab_key_view_chain']}",
            )

            # Confirma atalhos reais no NSMenu principal do NSApplication
            shortcuts = {
                (s["key"], tuple(sorted(s["modifiers"]))) for s in st0["main_menu_shortcuts"]
            }
            for expected_sc in [
                ("t", ("command",)),
                ("g", ("command",)),
                ("1", ("command",)),
                ("2", ("command",)),
                ("3", ("command",)),
                ("4", ("command",)),
                ("[", ("command",)),
                ("]", ("command",)),
                ("w", ("command",)),
                ("W", ("command", "shift")),
                ("m", ("command",)),
                ("q", ("command",)),
            ]:
                assert_true(
                    expected_sc in shortcuts,
                    f"Atalho ausente no NSMenu principal: {expected_sc} (encontrados={sorted(shortcuts)})",
                )
            print("  [OK] NSStatusItem instalado, modo padrão Foco e todos os atalhos macOS registrados no NSMenu.")

            # 1. Abre 4 contas de Evolve Idle e instala sondas (cookie + localStorage + RAM nonce + Web Worker)
            evolve_accounts: list[dict[str, Any]] = []
            for idx in range(1, 5):
                res = app1.cmd(
                    {
                        "cmd": "submit_new_tab",
                        "url": GAME_A_URL,
                        "game_name": "Evolve Idle",
                        "account_name": f"Evolve {idx}",
                    }
                )
                evolve_accounts.append(res["account"])

            expected_probes: dict[str, dict[str, str]] = {}
            for idx, acc in enumerate(evolve_accounts, start=1):
                app1.cmd({"cmd": "select_account", "account_id": acc["id"]})
                wait_page_ready(app1, acc["id"], "pmotschmann.github.io")
                tag = f"evolve-{idx}"
                token = f"tok-{idx}-{acc['data_store_uuid'][:8]}"
                nonce = f"ram-nonce-{idx}-{acc['id'][:8]}"
                install_session_probe(app1, acc["id"], tag, token, nonce)
                expected_probes[acc["id"]] = {"tag": tag, "token": token, "nonce": nonce}

            time.sleep(1.5)
            st_focus_4 = app1.status()
            acc_map_initial = all_accounts_map(st_focus_4)
            initial_instances = {
                acc["id"]: acc_map_initial[acc["id"]]["webview_instance_id"]
                for acc in evolve_accounts
            }
            initial_pids = {
                acc["id"]: acc_map_initial[acc["id"]]["web_content_pid"]
                for acc in evolve_accounts
            }
            assert_true(
                len(set(initial_pids.values())) == 4 and all(p > 0 for p in initial_pids.values()),
                f"Esperados 4 WebContent PIDs distintos: {initial_pids}",
            )
            assert_true(
                st_focus_4["main_view_mode"] == "game"
                and st_focus_4["view_mode"] == "focus"
                and st_focus_4["visible_webview_account_ids"] == [evolve_accounts[3]["id"]],
                f"Estado Foco inesperado: {st_focus_4}",
            )
            print("  [OK] 4 contas ativas em modo Foco (1 visível, 3 setHidden(true), 4 WebContent PIDs).")

            # 2. Alternar Foco -> Grade via atalho real ⌘G (sem recarregar nem misturar sessões)
            res_grid = app1.cmd({"cmd": "trigger_shortcut", "key": "g", "modifiers": ["command"]})
            assert_true(res_grid["handled"] is True, "Atalho ⌘G não foi tratado pelo NSMenu")
            st_grid_4 = res_grid["status"]
            assert_true(
                st_grid_4["view_mode"] == "grid" and st_grid_4["main_view_mode"] == "grid",
                f"⌘G deveria ativar Grade: {st_grid_4}",
            )
            assert_true(
                set(st_grid_4["visible_webview_account_ids"]) == {a["id"] for a in evolve_accounts},
                f"Em Grade 2x2 todas as 4 WebViews devem estar visíveis: {st_grid_4['visible_webview_account_ids']}",
            )
            assert_grid_tiles_non_overlapping(st_grid_4["grid_tiles"], 4)

            # Verifica preservação integral de instance_id, WebContent PID, RAM nonce, cookie e localStorage
            acc_map_grid = all_accounts_map(st_grid_4)
            for acc in evolve_accounts:
                aid = acc["id"]
                assert_true(
                    acc_map_grid[aid]["webview_instance_id"] == initial_instances[aid],
                    f"WebView da conta {aid} foi recriada ao entrar na Grade!",
                )
                assert_true(
                    acc_map_grid[aid]["web_content_pid"] == initial_pids[aid],
                    f"WebContent PID da conta {aid} mudou ao entrar na Grade!",
                )
                probe = wait_for_visibility(app1, aid, "visible", timeout=3.0)
                exp = expected_probes[aid]
                assert_true(
                    probe["memNonce"] == exp["nonce"],
                    f"Estado volátil em RAM perdido (recarregou!) na conta {aid}: {probe}",
                )
                assert_true(
                    probe["lsTag"] == exp["tag"]
                    and probe["lsToken"] == exp["token"]
                    and f"idle_hub_262={exp['tag']}:{exp['token']}" in probe["cookie"],
                    f"Isolamento comprometido na Grade para conta {aid}: {probe}",
                )
                # O WebKit só reporta `visible` com a janela aparecendo na tela. Coberta por
                # outra janela (o teste não ativa o app), a leitura vira aviso, não falha.
                if app1.status().get("window_on_screen") is False:
                    if probe["visibility"] != "visible":
                        occluded_warnings.append(aid)
                else:
                    assert_true(
                        probe["visibility"] == "visible",
                        f"Conta {aid} visível na Grade deveria reportar visibilityState=visible: {probe}",
                    )
            print("  [OK] ⌘G ativou Grade 2x2 sem sobreposição, preservando 4/4 WebViews, PIDs e estado em RAM.")

            # 3. Seleção rápida na grade: select_grid_tile (mantém grade) e focus_grid_tile (volta para foco)
            sel_tile = app1.cmd({"cmd": "select_grid_tile", "slot_index": 1})
            assert_true(
                sel_tile["status"]["view_mode"] == "grid"
                and sel_tile["status"]["selected_account_id"] == evolve_accounts[1]["id"]
                and sel_tile["status"]["first_responder"] == f"webview:{evolve_accounts[1]['id']}",
                f"Seleção rápida de quadro na grade falhou: {sel_tile['status']}",
            )

            foc_tile = app1.cmd({"cmd": "focus_grid_tile", "slot_index": 2})
            assert_true(
                foc_tile["status"]["view_mode"] == "focus"
                and foc_tile["status"]["main_view_mode"] == "game"
                and foc_tile["status"]["selected_account_id"] == evolve_accounts[2]["id"]
                and foc_tile["status"]["visible_webview_account_ids"] == [evolve_accounts[2]["id"]],
                f"Botão Focar no quadro da grade falhou: {foc_tile['status']}",
            )
            # Volta para Grade via menu da barra de menus
            mb_grid = app1.cmd({"cmd": "trigger_menu_bar_item", "action": "set_grid"})
            assert_true(mb_grid["status"]["view_mode"] == "grid", "Menu da barra de menus falhou em set_grid")
            print("  [OK] Seleção rápida na grade, botão Focar e alternância pela barra de menus validados.")

            # 4. Navegação por teclado (⌘1-⌘4, ⌘[, ⌘], ⌘T + Tab/Shift-Tab keyView + Esc)
            for slot in range(4):
                sc = app1.cmd({"cmd": "trigger_shortcut", "key": str(slot + 1), "modifiers": ["command"]})
                assert_true(sc["handled"] is True, f"Atalho ⌘{slot + 1} não tratado")
                assert_true(
                    sc["status"]["selected_account_id"] == evolve_accounts[slot]["id"],
                    f"⌘{slot + 1} selecionou conta errada: {sc['status']['selected_account_id']}",
                )
                assert_true(
                    sc["status"]["first_responder"] == f"webview:{evolve_accounts[slot]['id']}",
                    f"Foco de teclado após ⌘{slot + 1} não foi para a WebView: {sc['status']['first_responder']}",
                )

            # ⌘] da conta 4 dá a volta para conta 1; ⌘[ volta para conta 4
            sc_next = app1.cmd({"cmd": "trigger_shortcut", "key": "]", "modifiers": ["command"]})
            assert_true(
                sc_next["handled"] and sc_next["status"]["selected_account_id"] == evolve_accounts[0]["id"],
                f"⌘] falhou no wrap-around: {sc_next['status']['selected_account_id']}",
            )
            sc_prev = app1.cmd({"cmd": "trigger_shortcut", "key": "[", "modifiers": ["command"]})
            assert_true(
                sc_prev["handled"] and sc_prev["status"]["selected_account_id"] == evolve_accounts[3]["id"],
                f"⌘[ falhou no wrap-around reverso: {sc_prev['status']['selected_account_id']}",
            )

            # ⌘T abre painel Nova Aba com foco no url_field e todas WebViews ocultas
            sc_new_tab = app1.cmd({"cmd": "trigger_shortcut", "key": "t", "modifiers": ["command"]})
            assert_true(
                sc_new_tab["handled"]
                and sc_new_tab["status"]["main_view_mode"] == "new_tab"
                and sc_new_tab["status"]["visible_webview_account_ids"] == []
                and sc_new_tab["status"]["first_responder"] == "url_field",
                f"⌘T falhou: {sc_new_tab['status']}",
            )

            # Percorre o anel real de keyView via NSWindow (Tab / Shift-Tab)
            visited_forward = [sc_new_tab["status"]["first_responder"]]
            for _ in range(5):
                step = app1.cmd({"cmd": "advance_key_view", "backward": False})
                visited_forward.append(step["first_responder"])
                if step["first_responder"] == "url_field":
                    break
            valid_full_kbd = [
                "url_field",
                "game_name_field",
                "account_name_field",
                "cancel_button",
                "submit_button",
                "url_field",
            ]
            valid_text_only = [
                "url_field",
                "game_name_field",
                "account_name_field",
                "url_field",
            ]
            assert_true(
                visited_forward in (valid_full_kbd, valid_text_only),
                f"Navegação Tab (keyView) divergiu: {visited_forward}",
            )
            step_back = app1.cmd({"cmd": "advance_key_view", "backward": True})
            expected_back = "submit_button" if visited_forward == valid_full_kbd else "account_name_field"
            assert_true(
                step_back["first_responder"] == expected_back,
                f"Navegação Shift-Tab (keyView) divergiu: esperado {expected_back}, obtido {step_back['first_responder']}",
            )

            # Esc cancela Nova Aba e devolve visão em Grade + foco na WebView selecionada
            sc_esc = app1.cmd({"cmd": "trigger_shortcut", "key": "\u001b", "modifiers": []})
            assert_true(
                sc_esc["handled"]
                and sc_esc["status"]["main_view_mode"] == "grid"
                and len(sc_esc["status"]["visible_webview_account_ids"]) == 4
                and sc_esc["status"]["first_responder"] == f"webview:{evolve_accounts[3]['id']}",
                f"Esc ao cancelar Nova Aba falhou: {sc_esc['status']}",
            )
            report["checks"]["keyboard_navigation"] = {
                "passed": True,
                "shortcuts_verified": ["⌘T", "⌘G", "⌘1", "⌘2", "⌘3", "⌘4", "⌘[", "⌘]", "Esc", "⌘M", "⌘W", "⌘Q"],
                "key_view_tab_cycle": visited_forward,
                "shift_tab_from_url_field": step_back["first_responder"],
            }
            print("  [OK] Navegação por teclado completa (⌘1-⌘4, ⌘[/⌘], ⌘T, Tab/Shift-Tab keyView, Esc).")

            # 5. Estado MINIMIZADO via ⌘M: setHidden(true) em todas WebViews + execução ativa em segundo plano
            ticks_before_min = {
                a["id"]: read_session_probe(app1, a["id"]) for a in evolve_accounts
            }
            sc_min = app1.cmd({"cmd": "trigger_shortcut", "key": "m", "modifiers": ["command"]})
            assert_true(sc_min["handled"] is True, "Atalho ⌘M não foi tratado")
            st_min = sc_min["status"]
            assert_true(
                st_min["window_state"] == "minimized"
                and st_min["visible_webview_account_ids"] == []
                and st_min["activity_assertion_active"] is True
                and st_min["active_webviews_count"] == 4,
                f"Estado minimizado incorreto: {st_min}",
            )
            acc_map_min = all_accounts_map(st_min)
            for acc in evolve_accounts:
                assert_true(
                    acc_map_min[acc["id"]]["webview_hidden"] is True,
                    f"Conta {acc['id']} não recebeu setHidden(true) ao minimizar",
                )

            time.sleep(3.5)
            min_bg_progress = {}
            for acc in evolve_accounts:
                snap = read_session_probe(app1, acc["id"])
                before = ticks_before_min[acc["id"]]
                worker_delta = snap["workerTicks"] - before["workerTicks"]
                interval_delta = snap["intervalTicks"] - before["intervalTicks"]
                assert_true(
                    snap["visibility"] == "hidden",
                    f"Conta {acc['id']} minimizada deveria ter visibilityState=hidden: {snap}",
                )
                assert_true(
                    worker_delta >= 2 and interval_delta >= 1,
                    f"Conta {acc['id']} congelou minimizada: before={before}, after={snap}",
                )
                assert_true(
                    snap["memNonce"] == expected_probes[acc["id"]]["nonce"],
                    f"Conta {acc['id']} recarregou ao minimizar",
                )
                min_bg_progress[acc["account_name"]] = {
                    "worker_delta": worker_delta,
                    "interval_delta": interval_delta,
                    "visibility": snap["visibility"],
                }

            # Restaura da minimização via Dock reopen
            reopen_min = app1.cmd({"cmd": "trigger_dock_reopen"})["status"]
            assert_true(
                reopen_min["window_state"] == "visible"
                and reopen_min["view_mode"] == "grid"
                and set(reopen_min["visible_webview_account_ids"]) == {a["id"] for a in evolve_accounts},
                f"Restauração da minimização falhou: {reopen_min}",
            )
            print("  [OK] Minimizado (⌘M): 4/4 WebViews com setHidden(true), 4/4 progredindo em segundo plano, restauradas intactas.")

            # 6. Estado SEM JANELA (fechar janela via ⌘W): orderOut + setHidden(true) + barra de menus + segundo plano
            ticks_before_hide = {
                a["id"]: read_session_probe(app1, a["id"]) for a in evolve_accounts
            }
            sc_close_win = app1.cmd({"cmd": "trigger_shortcut", "key": "w", "modifiers": ["command"]})
            assert_true(sc_close_win["handled"] is True, "Atalho ⌘W não foi tratado")
            st_hidden = sc_close_win["status"]
            assert_true(
                st_hidden["window_state"] == "hidden"
                and st_hidden["window_visible"] is False
                and st_hidden["status_item_installed"] is True
                and st_hidden["active_webviews_count"] == 4
                and st_hidden["activity_assertion_active"] is True
                and st_hidden["visible_webview_account_ids"] == [],
                f"Fechar janela (⌘W) não manteve estado esperado: {st_hidden}",
            )
            assert_true(
                any("Reabrir janela" in t for t in st_hidden["status_menu_titles"]),
                f"Menu da barra de menus não exibiu 'Reabrir janela': {st_hidden['status_menu_titles']}",
            )
            acc_map_hidden = all_accounts_map(st_hidden)
            for acc in evolve_accounts:
                assert_true(
                    acc_map_hidden[acc["id"]]["webview_hidden"] is True,
                    f"Conta {acc['id']} não recebeu setHidden(true) ao fechar janela",
                )

            time.sleep(4.0)
            hidden_bg_progress = {}
            for acc in evolve_accounts:
                snap = read_session_probe(app1, acc["id"])
                before = ticks_before_hide[acc["id"]]
                worker_delta = snap["workerTicks"] - before["workerTicks"]
                interval_delta = snap["intervalTicks"] - before["intervalTicks"]
                assert_true(
                    snap["visibility"] == "hidden",
                    f"Conta {acc['id']} sem janela deveria ter visibilityState=hidden: {snap}",
                )
                assert_true(
                    worker_delta >= 3 and interval_delta >= 1,
                    f"Conta {acc['id']} congelou sem janela: before={before}, after={snap}",
                )
                assert_true(
                    snap["memNonce"] == expected_probes[acc["id"]]["nonce"],
                    f"Conta {acc['id']} recarregou enquanto sem janela",
                )
                hidden_bg_progress[acc["account_name"]] = {
                    "worker_delta": worker_delta,
                    "interval_delta": interval_delta,
                    "visibility": snap["visibility"],
                }

            # Testa alternar modo pela barra de menus enquanto sem janela: WebViews continuam 100% ocultas!
            mb_focus_while_hidden = app1.cmd({"cmd": "trigger_menu_bar_item", "action": "set_focus"})["status"]
            assert_true(
                mb_focus_while_hidden["view_mode"] == "focus"
                and mb_focus_while_hidden["window_state"] == "hidden"
                and mb_focus_while_hidden["visible_webview_account_ids"] == [],
                "Trocar modo com janela fechada não pode tornar WebViews visíveis",
            )

            # Reabre pela barra de menus ("Reabrir janela") -> restaura em Foco (1 visível) mantendo sessões
            reopened_mb = app1.cmd({"cmd": "trigger_menu_bar_item", "action": "show_window"})["status"]
            assert_true(
                reopened_mb["window_state"] == "visible"
                and reopened_mb["window_visible"] is True
                and reopened_mb["view_mode"] == "focus"
                and reopened_mb["visible_webview_account_ids"] == [evolve_accounts[3]["id"]],
                f"Reabrir pela barra de menus falhou: {reopened_mb}",
            )

            # Testa botão fechar da janela (performClose -> windowShouldClose:) e volta para Grade
            app1.cmd({"cmd": "trigger_menu_bar_item", "action": "set_grid"})
            st_close_btn = app1.cmd({"cmd": "trigger_window_close_button"})["status"]
            assert_true(
                st_close_btn["window_state"] == "hidden"
                and st_close_btn["window_visible"] is False
                and st_close_btn["visible_webview_account_ids"] == [],
                f"Botão fechar da janela falhou: {st_close_btn}",
            )
            st_reopen_dock = app1.cmd({"cmd": "trigger_dock_reopen"})["status"]
            assert_true(
                st_reopen_dock["window_state"] == "visible"
                and st_reopen_dock["view_mode"] == "grid"
                and set(st_reopen_dock["visible_webview_account_ids"]) == {a["id"] for a in evolve_accounts},
                f"Reabrir pelo Dock em modo Grade falhou: {st_reopen_dock}",
            )

            # Confirma após todo o ciclo (Foco -> Grade -> Minimizado -> Sem janela -> Reabrir) zero recarregamento!
            final_map = all_accounts_map(st_reopen_dock)
            for acc in evolve_accounts:
                aid = acc["id"]
                assert_true(
                    final_map[aid]["webview_instance_id"] == initial_instances[aid],
                    f"instance_id mudou após ciclo completo de janela para {aid}",
                )
                assert_true(
                    final_map[aid]["web_content_pid"] == initial_pids[aid],
                    f"web_content_pid mudou após ciclo completo de janela para {aid}",
                )
                probe = read_session_probe(app1, aid)
                assert_true(
                    probe["memNonce"] == expected_probes[aid]["nonce"],
                    f"memNonce perdido após ciclo completo de janela para {aid}",
                )

            # 7. Multi-jogo (>4 sessões ativas): abre 2 contas de Trimps (total 6) e valida escopo da Grade
            trimps_accounts = []
            for idx in range(1, 3):
                res_b = app1.cmd(
                    {
                        "cmd": "submit_new_tab",
                        "url": GAME_B_URL,
                        "game_name": "Trimps",
                        "account_name": f"Trimps {idx}",
                    }
                )
                trimps_accounts.append(res_b["account"])

            st_six_trimps = app1.status()
            assert_true(
                st_six_trimps["view_mode"] == "grid"
                and st_six_trimps["active_webviews_count"] == 6
                and set(st_six_trimps["visible_webview_account_ids"]) == {a["id"] for a in trimps_accounts},
                f"Com 6 sessões e Trimps selecionado, Grade deve exibir as 2 do Trimps e ocultar 4 do Evolve: {st_six_trimps}",
            )
            assert_grid_tiles_non_overlapping(st_six_trimps["grid_tiles"], 2)

            # Selecionar Evolve 1 muda a Grade para as 4 contas do Evolve e oculta as 2 do Trimps
            st_six_evolve = app1.cmd(
                {"cmd": "select_account", "account_id": evolve_accounts[0]["id"]}
            )["status"]
            assert_true(
                set(st_six_evolve["visible_webview_account_ids"]) == {a["id"] for a in evolve_accounts},
                f"Selecionar Evolve 1 deve exibir 4 contas do Evolve na Grade: {st_six_evolve['visible_webview_account_ids']}",
            )
            assert_grid_tiles_non_overlapping(st_six_evolve["grid_tiles"], 4)

            all_run1_pids = [
                a["web_content_pid"]
                for a in all_accounts_map(st_six_evolve).values()
                if a["web_content_pid"] > 0
            ]

            report["checks"]["focus_grid_preservation"] = {
                "passed": True,
                "evolve_instances_preserved": initial_instances,
                "evolve_pids_preserved": initial_pids,
                "multi_game_grid_scoping_6_sessions": True,
                "grid_visibility_warnings_window_occluded": occluded_warnings,
            }
            report["checks"]["window_states_and_background"] = {
                "passed": True,
                "minimized_all_hidden": True,
                "minimized_background_progress": min_bg_progress,
                "hidden_all_hidden": True,
                "hidden_background_progress": hidden_bg_progress,
            }

            # 8. Sair pelo menu da barra de menus -> encerra todas as 6 sessões, libera NSProcessInfo, exit 0
            quit_mb = app1.cmd({"cmd": "trigger_menu_bar_item", "action": "quit"})
            assert_true(
                quit_mb["quitting"] is True
                and quit_mb["closed_webviews"] == 6
                and quit_mb["status"]["active_webviews_count"] == 0
                and quit_mb["status"]["activity_assertion_active"] is False
                and quit_mb["status"]["status_item_installed"] is False,
                f"Sair pela barra de menus não realizou shutdown limpo: {quit_mb}",
            )
            exit_code_1 = app1.wait_exit(timeout=10.0)
            assert_true(exit_code_1 == 0, f"Exit code esperado 0 ao Sair pela barra de menus, obtido {exit_code_1}")
            lingering_1 = wait_pids_exited(all_run1_pids, timeout=10.0)
            assert_true(
                lingering_1 == [],
                f"Processos WebContent permaneceram vivos após Sair pela barra de menus: {lingering_1}",
            )
            print("  [OK] Sair pela barra de menus encerrou 6/6 sessões, liberou NSProcessInfo, exit 0 e 0 WebContent órfãos.")

        # Confirma persistência do view_mode='grid' no SQLite sem novas tabelas
        conn = sqlite3.connect(str(state_dir / "idle-hub.sqlite3"))
        tables = sorted(
            r[0]
            for r in conn.execute(
                "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'"
            ).fetchall()
        )
        vm_row = conn.execute("SELECT value FROM app_state WHERE key='view_mode'").fetchone()
        conn.close()
        assert_true(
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
            f"Tabelas inesperadas: {tables}",
        )
        assert_true(vm_row == ("grid",), f"view_mode não persistido no SQLite: {vm_row}")

        print("\n=== [RUN 2] Restauração do modo Grade após reinício e encerramento via ⌘Q ===")
        with IdleHubProcess(binary, state_dir, sock_path) as app2:
            st_reopen = app2.status()
            assert_true(
                st_reopen["view_mode"] == "grid"
                and st_reopen["main_view_mode"] == "grid"
                and st_reopen["active_webviews_count"] == 6
                and set(st_reopen["visible_webview_account_ids"]) == {a["id"] for a in evolve_accounts},
                f"Modo Grade não foi restaurado após reinício: {st_reopen}",
            )

            # Confirma isolamento persistente dos 4 perfis após reinício em modo Grade (zero gravações)
            for acc in evolve_accounts:
                wait_page_ready(app2, acc["id"], "pmotschmann.github.io")
                snap = read_session_probe(app2, acc["id"])
                exp = expected_probes[acc["id"]]
                assert_true(
                    snap["lsTag"] == exp["tag"]
                    and snap["lsToken"] == exp["token"]
                    and f"idle_hub_262={exp['tag']}:{exp['token']}" in snap["cookie"],
                    f"Perfil {acc['id']} perdeu isolamento após reinício em Grade: {snap}",
                )

            run2_pids = [
                a["web_content_pid"]
                for a in all_accounts_map(app2.status()).values()
                if a["web_content_pid"] > 0
            ]

            # Remove os perfis de teste? Primeiro testa ⌘Q encerrando explicitamente todas as 6 sessões ativas!
            sc_quit = app2.cmd({"cmd": "trigger_shortcut", "key": "q", "modifiers": ["command"]})
            assert_true(
                sc_quit["handled"] is True
                and sc_quit["quitting"] is True
                and sc_quit["closed_webviews"] == 6
                and sc_quit["status"]["active_webviews_count"] == 0
                and sc_quit["status"]["activity_assertion_active"] is False
                and sc_quit["status"]["status_item_installed"] is False,
                f"⌘Q não realizou shutdown limpo das sessões: {sc_quit}",
            )
            exit_code_2 = app2.wait_exit(timeout=10.0)
            assert_true(exit_code_2 == 0, f"Exit code esperado 0 ao encerrar com ⌘Q, obtido {exit_code_2}")
            lingering_2 = wait_pids_exited(run2_pids, timeout=10.0)
            assert_true(
                lingering_2 == [],
                f"Processos WebContent permaneceram vivos após ⌘Q: {lingering_2}",
            )
            print("  [OK] Run 2 restaurou modo Grade + 4 perfis isolados, e ⌘Q encerrou 6/6 sessões com exit 0.")

        # Limpeza final dos WKWebsiteDataStores criados pelo teste (Run 3 rápida via delete_account)
        with IdleHubProcess(binary, state_dir, sock_path) as app3:
            for acc_id in list(all_accounts_map(app3.status()).keys()):
                app3.cmd({"cmd": "delete_account", "account_id": acc_id})
            st_clean = app3.status()
            assert_true(
                st_clean["active_webviews_count"] == 0
                and st_clean["activity_assertion_active"] is False,
                f"Limpeza final falhou: {st_clean}",
            )

        report["checks"]["menubar_and_clean_quit"] = {
            "passed": True,
            "menubar_quit_closed_webviews": 6,
            "menubar_quit_exit_code": exit_code_1,
            "menubar_quit_lingering_webcontent_pids": lingering_1,
            "cmd_q_closed_webviews": 6,
            "cmd_q_exit_code": exit_code_2,
            "cmd_q_lingering_webcontent_pids": lingering_2,
            "persisted_view_mode_restored": "grid",
        }
        report["passed_all"] = True
        return report
    finally:
        shutil.rmtree(state_dir, ignore_errors=True)


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Validação end-to-end do Idle Hub (#262 — foco, grade, barra de menus e teclado)"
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
    print(f"\nValidação #262 concluída com sucesso! Relatório JSON salvo em {args.out}")
    return 0


if __name__ == "__main__":
    signal.signal(signal.SIGINT, signal.default_int_handler)
    raise SystemExit(main())
