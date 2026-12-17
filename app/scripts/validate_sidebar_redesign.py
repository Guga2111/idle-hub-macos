#!/usr/bin/env python3
"""Valida a barra lateral redesenhada (#275) executando o binário real `idle-hub`.

Cada execução usa `--state-dir` e socket de controle temporários, serviços de Keychain
exclusivos de teste, `--skip-activation-for-testing` e o hub em `127.0.0.1:9`
(inalcançável), sem tocar no estado real do app. Com `--no-activate-for-testing`, a janela
aparece sem ativar o app: o foco do teclado continua com quem está usando o Mac.

Cenário A — dois jogos, 4 contas no Evolve e 2 no Trimps:
  * cabeçalho de grupo selecionável; o grupo atual segue a conta selecionada;
  * grupo com sessões foca a mais recente (ou a primeira, sem seleção anterior);
  * ⌘1–⌘4 numeram só as sessões ativas do grupo atual, na ordem da lista, em Foco e em
    Grade; posição vazia não faz nada; rótulos da lista, da Grade e do menu batem;
  * grupo sem sessões é selecionável e deixa os atalhos vazios;
  * expandida, compacta e oculta por teclado (⌃⌘S e ⌥⌘S) e pelo ponteiro (barra superior,
    rodapé e trilho), sem recriar WebViews e devolvendo o espaço ao jogo;
  * janela estreita (860×540) com títulos longos: nada sai da barra nem se sobrepõe, e as
    ações globais continuam visíveis;
  * cadeia de teclado (`nextKeyView`) na ordem visual;
  * métricas: conta ativa em duas linhas (tempo de sessão e RAM), encerrada em uma, sem nada
    truncado ou sobreposto; memória do app no rodapé fixo só com a barra expandida.

Cenário B — dois jogos com 2 + 2 sessões (a Grade mostra as 4):
  * só as sessões do grupo atual recebem ⌘N; ⌘3 e ⌘4 não pulam para o outro jogo;
  * o estado da barra lateral volta após reiniciar o app.

Uso:
    python3 app/scripts/validate_sidebar_redesign.py \
        --bin app/target/release/idle-hub --out /tmp/validation_275.json
"""

from __future__ import annotations

import argparse
import json
import shutil
import socket
import subprocess
import tempfile
import time
from pathlib import Path
from typing import Any

EVOLVE = "https://pmotschmann.github.io/Evolve/"
TRIMPS = "https://trimps.github.io/"
LONG_GAME = "Evolve Idle — Universo de teste com nome longo"
LONG_ACCOUNT = "Conta principal com nome bem longo para truncar"
NARROW = (860, 540)
WIDE = (1240, 780)
KEYCHAIN = "com.idlehub.macos.sidebar275-test"


class Failure(AssertionError):
    pass


def check(cond: bool, message: str) -> None:
    if not cond:
        raise Failure(message)


class IdleHub:
    def __init__(self, binary: Path, state_dir: Path, keychain_service: str = KEYCHAIN, no_activate: bool = True):
        self.binary = binary
        # Padrão: a janela aparece sem ativar o app nem tirar o teclado de quem usa o Mac.
        # Só passos que precisam de teclado real (Esc de hardware) pedem `no_activate=False`.
        self.no_activate = no_activate
        self.state_dir = state_dir
        self.keychain_service = keychain_service
        # Caminho curto: sockets Unix aceitam no máximo ~104 bytes.
        self.sock = Path(tempfile.mkdtemp(prefix="ih275-", dir="/tmp")) / "ctl.sock"
        self.proc: subprocess.Popen[str] | None = None

    def start(self) -> subprocess.Popen[str]:
        self.proc = subprocess.Popen(
            [
                str(self.binary),
                "--state-dir", str(self.state_dir),
                "--control-socket", str(self.sock),
                "--hub-url", "http://127.0.0.1:9",
                "--keychain-service", self.keychain_service,
                "--login-vault-service", self.keychain_service + "-login",
                "--skip-activation-for-testing",
                *(["--no-activate-for-testing"] if self.no_activate else []),
                "--scheduling-policy", "none",
                "--window-state", "visible",
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
            text=True,
        )
        return self.proc

    def __enter__(self) -> "IdleHub":
        self.start()
        deadline = time.monotonic() + 25
        while time.monotonic() < deadline:
            try:
                if self.raw({"cmd": "status"}).get("ok"):
                    return self
            except OSError:
                pass
            if self.proc.poll() is not None:
                raise RuntimeError(f"idle-hub saiu cedo: {self.proc.stderr.read() if self.proc.stderr else ''}")
            time.sleep(0.25)
        raise RuntimeError("socket de controle não respondeu")

    def raw(self, payload: dict[str, Any]) -> dict[str, Any]:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
            s.settimeout(30)
            s.connect(str(self.sock))
            s.sendall((json.dumps(payload) + "\n").encode())
            buf = b""
            while b"\n" not in buf:
                chunk = s.recv(1 << 16)
                if not chunk:
                    break
                buf += chunk
        return json.loads(buf.decode().strip())

    def cmd(self, payload: dict[str, Any]) -> dict[str, Any]:
        res = self.raw(payload)
        if not res.get("ok"):
            raise RuntimeError(f"{payload} falhou: {res}")
        return res.get("data", {})

    def status(self) -> dict[str, Any]:
        return self.cmd({"cmd": "status"})

    def open(self, url: str, game: str, account: str) -> str:
        data = self.cmd({"cmd": "submit_new_tab", "url": url, "game_name": game, "account_name": account})
        return data["account"]["id"]

    def shortcut(self, key: str, *mods: str) -> dict[str, Any]:
        res = self.cmd({"cmd": "trigger_shortcut", "key": key, "modifiers": list(mods)})
        return res["status"]

    def click(self, control: str) -> dict[str, Any]:
        return self.cmd({"cmd": "click_control", "control": control})["status"]

    def resize(self, size: tuple[int, int]) -> dict[str, Any]:
        self.cmd({"cmd": "resize_window", "width": size[0], "height": size[1]})
        time.sleep(0.3)
        return self.status()

    def __exit__(self, *exc: Any) -> None:
        if self.proc and self.proc.poll() is None:
            try:
                self.raw({"cmd": "quit"})
                self.proc.wait(timeout=15)
            except Exception:
                self.proc.kill()
                self.proc.wait(timeout=5)
        shutil.rmtree(self.sock.parent, ignore_errors=True)


# ---------------------------------------------------------------------------
# Leituras do status


def groups_by_name(st: dict[str, Any]) -> dict[str, dict[str, Any]]:
    return {g["name"]: g for g in st["sidebar_groups"]}


def instances(st: dict[str, Any]) -> dict[str, int]:
    return {
        acc["id"]: acc["webview_instance_id"]
        for g in st["sidebar_groups"]
        for acc in g["accounts"]
        if acc["webview_instance_id"] is not None
    }


def row(st: dict[str, Any], kind: str, ident: str) -> dict[str, Any]:
    for r in st["sidebar"]["rows"]:
        if r["kind"] == kind and r["id"] == ident:
            return r
    raise Failure(f"linha {kind}:{ident} ausente da barra lateral")


def account_shortcuts(st: dict[str, Any]) -> dict[str, str | None]:
    return {r["id"]: r["shortcut"] for r in st["sidebar"]["rows"] if r["kind"] == "account"}


def menu_slot_titles(st: dict[str, Any]) -> list[str]:
    titles = {
        m["key"]: m["title"]
        for m in st["main_menu_shortcuts"]
        if m["key"] in "1234" and m["modifiers"] == ["command"]
    }
    return [titles.get(str(n), "") for n in range(1, 5)]


def account_name(st: dict[str, Any], ident: str) -> str:
    for g in st["sidebar_groups"]:
        for acc in g["accounts"]:
            if acc["id"] == ident:
                return acc["account_name"]
    raise Failure(f"conta {ident} ausente")


def content_width(st: dict[str, Any]) -> float:
    bar = st["sidebar"]["top_bar"]["frame"]
    return bar["x"] + bar["width"]


def overlap(a: dict[str, float], b: dict[str, float]) -> bool:
    return (
        a["x"] < b["x"] + b["width"] - 0.5
        and b["x"] < a["x"] + a["width"] - 0.5
        and a["y"] < b["y"] + b["height"] - 0.5
        and b["y"] < a["y"] + a["height"] - 0.5
    )


# ---------------------------------------------------------------------------
# Verificações compostas


def check_shortcut_labels(st: dict[str, Any], expected: list[str], where: str) -> None:
    """Lista, Grade e menu mostram ⌘N exatamente nas sessões do grupo atual."""
    sb = st["sidebar"]
    check(sb["shortcut_account_ids"] == expected, f"{where}: alvos {sb['shortcut_account_ids']} ≠ {expected}")
    labels = account_shortcuts(st)
    for ident, label in labels.items():
        want = f"⌘{expected.index(ident) + 1}" if ident in expected else None
        check(label == want, f"{where}: linha {account_name(st, ident)} mostra {label}, esperado {want}")
    titles = menu_slot_titles(st)
    for slot in range(4):
        want = f"Conta {slot + 1}: {account_name(st, expected[slot])}" if slot < len(expected) else f"Conta {slot + 1}"
        check(titles[slot] == want, f"{where}: menu ⌘{slot + 1} = {titles[slot]!r}, esperado {want!r}")
    if st["main_view_mode"] == "grid":
        for tile in st["grid_tiles"]:
            ident = tile["account_id"]
            want = f"⌘{expected.index(ident) + 1}" if ident in expected else None
            check(tile["shortcut_label"] == want, f"{where}: quadro {account_name(st, ident)} mostra {tile['shortcut_label']}, esperado {want}")


def check_numeric_navigation(app: IdleHub, expected: list[str], where: str) -> dict[str, Any]:
    """⌘N seleciona o N-ésimo alvo; posição vazia não muda nada; a Grade não muda de conteúdo."""
    st = app.status()
    mode = st["main_view_mode"]
    tiles_before = [t["account_id"] for t in st["grid_tiles"]] if mode == "grid" else None
    for slot in range(4):
        before = app.status()
        after = app.shortcut(str(slot + 1), "command")
        if slot < len(expected):
            check(after["selected_account_id"] == expected[slot], f"{where}: ⌘{slot + 1} selecionou {after['selected_account_id']}, esperado {expected[slot]}")
        else:
            check(after["selected_account_id"] == before["selected_account_id"], f"{where}: ⌘{slot + 1} vazio mudou a seleção")
            check(after["sidebar"]["current_group_id"] == before["sidebar"]["current_group_id"], f"{where}: ⌘{slot + 1} vazio mudou o grupo")
        check(after["main_view_mode"] == mode, f"{where}: ⌘{slot + 1} trocou o modo para {after['main_view_mode']}")
        if tiles_before is not None:
            # A numeração não reordena a Grade: as contas visíveis continuam as mesmas.
            check(sorted(t["account_id"] for t in after["grid_tiles"]) == sorted(tiles_before), f"{where}: ⌘{slot + 1} trocou as contas da Grade")
        check_shortcut_labels(after, expected, f"{where} após ⌘{slot + 1}")
    return app.status()


def check_layout(st: dict[str, Any], where: str) -> dict[str, Any]:
    sb = st["sidebar"]
    bad_rows = [r["title"] for r in sb["rows"] if not r["inside_sidebar"] or r["parts_overlap"]]
    check(not bad_rows, f"{where}: linhas fora da barra ou sobrepostas: {bad_rows}")
    bar = sb["top_bar"]
    controls = bar["controls"]
    essentials = ["sidebar", "mode", "catalog", "history", "live", "new_tab"]
    for name in essentials:
        check(not controls[name]["hidden"], f"{where}: {name} oculto na barra superior")
        f = controls[name]["frame"]
        b = bar["frame"]
        check(f["x"] >= b["x"] - 0.5 and f["x"] + f["width"] <= b["x"] + b["width"] + 0.5, f"{where}: {name} fora da barra superior")
    visible = [n for n, c in controls.items() if not c["hidden"] and c["frame"]["width"] > 0]
    for i, a in enumerate(visible):
        for b in visible[i + 1:]:
            check(not overlap(controls[a]["frame"], controls[b]["frame"]), f"{where}: {a} sobrepõe {b}")
    check(bar["frame"]["x"] == sb["width"], f"{where}: barra superior começa em {bar['frame']['x']}, barra lateral mede {sb['width']}")
    if sb["mode"] != "hidden":
        check(not sb["list_vertical_scroller_visible"] or sb["list_document_frame"]["height"] > sb["list_frame"]["height"], f"{where}: barra de rolagem sem conteúdo excedente")
    check_metrics_layout(st, where)
    return {
        "mode": sb["mode"],
        "width": sb["width"],
        "content_width": content_width(st),
        "rows": len(sb["rows"]),
        "top_bar_visible": visible,
        "picker_items": bar["picker_items"] if not controls["account_picker"]["hidden"] else None,
    }


def check_metrics_layout(st: dict[str, Any], where: str) -> None:
    """Métricas na barra lateral: 2ª linha só nas contas ativas da lista expandida, rodapé fixo
    com a memória do app só na expandida, nada truncado nem sobreposto (`parts_overlap`)."""
    sb = st["sidebar"]
    active = {acc["id"]: acc["is_active"] for g in st["sidebar_groups"] for acc in g["accounts"]}
    for r in sb["rows"]:
        if r["kind"] == "account":
            shows = r["ram_text"] is not None and r["session_text"] is not None
            check(shows == active[r["id"]], f"{where}: {r['title']} ativa={active[r['id']]} com RAM/tempo {r['ram_text']!r}/{r['session_text']!r}")
            height = r["frames"]["row"]["height"]
            check(height == (40 if active[r["id"]] else 28), f"{where}: {r['title']} com {height} pt de altura")
            if shows:
                for part in ("ram", "session"):
                    f, row_f = r["frames"][part], r["frames"]["row"]
                    check(f["y"] >= row_f["y"] - 0.5 and f["y"] + f["height"] <= row_f["y"] + row_f["height"] + 0.5, f"{where}: {part} fora da linha de {r['title']}")
        elif r["kind"] == "rail_account":
            check(r["ram_text"] is None and r["session_text"] is None, f"{where}: trilho com texto de métricas")
    strip = sb["app_memory"]
    check(strip["hidden"] == (sb["mode"] != "expanded"), f"{where}: rodapé da memória oculto={strip['hidden']} na barra {sb['mode']}")
    if sb["mode"] == "expanded":
        check(not strip["truncated"] and strip["frame"]["width"] == sb["width"], f"{where}: rodapé da memória {strip}")
        lst = sb["list_frame"]
        check(strip["frame"]["y"] + strip["frame"]["height"] <= lst["y"] + 0.5, f"{where}: rodapé da memória cobre a lista")


def check_game_area(st: dict[str, Any], where: str) -> None:
    """Em Foco, a WebView selecionada ocupa toda a largura fora da barra lateral."""
    if st["main_view_mode"] != "focus" or st["live_panel"]["open"]:
        return
    sel = st["selected_account_id"]
    frame = next(acc["webview_frame"] for g in st["sidebar_groups"] for acc in g["accounts"] if acc["id"] == sel)
    want = content_width(st) - st["sidebar"]["width"]
    check(abs(frame["width"] - want) < 1.0, f"{where}: jogo mede {frame['width']}, esperado {want}")


# ---------------------------------------------------------------------------
# Cenário A: 4 contas no Evolve + 2 no Trimps


def scenario_a(binary: Path, root: Path) -> dict[str, Any]:
    report: dict[str, Any] = {}
    with IdleHub(binary, root / "a") as app:
        app.cmd({"cmd": "cancel_new_tab"})
        evolve = [app.open(EVOLVE, LONG_GAME, name) for name in (LONG_ACCOUNT, "Farm 2", "Farm 3 — reserva", "Farm 4")]
        trimps = [app.open(TRIMPS, "Trimps", name) for name in ("Principal", "Alt com nome longo de teste")]
        st = app.cmd({"cmd": "set_view_mode", "mode": "focus"})["status"]
        groups = groups_by_name(st)
        g_evolve, g_trimps = groups[LONG_GAME]["id"], groups["Trimps"]["id"]
        baseline = instances(st)
        check(len(baseline) == 6, f"esperadas 6 WebViews, obtidas {baseline}")

        # O grupo atual segue a conta selecionada.
        check(st["selected_account_id"] == trimps[1] and st["sidebar"]["current_group_id"] == g_trimps, "a última conta aberta deveria definir o grupo atual")
        check(row(st, "group", g_trimps)["selected"] and not row(st, "group", g_evolve)["selected"], "cabeçalho do Trimps deveria estar marcado")
        check_shortcut_labels(st, trimps, "Foco/Trimps")
        st = check_numeric_navigation(app, trimps, "Foco/Trimps")
        report["focus_trimps_slots"] = [account_name(st, i) for i in trimps]

        # Cabeçalho do Evolve pelo ponteiro: foca a sessão mais recente desse grupo (Farm 4).
        st = app.click(f"group:{g_evolve}:select")
        check(st["selected_account_id"] == evolve[3], f"grupo Evolve deveria focar a mais recente (Farm 4), focou {st['selected_account_id']}")
        check(st["sidebar"]["current_group_id"] == g_evolve, "grupo atual deveria ser o Evolve")
        st = check_numeric_navigation(app, evolve, "Foco/Evolve")
        check(st["selected_account_id"] == evolve[3], "⌘4 deveria terminar em Farm 4")
        app.shortcut("2", "command")

        # Voltar ao Trimps lembra a última conta usada nele (⌘2 → Alt) — e ao Evolve, Farm 2.
        res = app.cmd({"cmd": "select_group", "group_id": g_trimps})
        check(res["status"]["selected_account_id"] == trimps[1], "Trimps deveria restaurar a última conta usada no grupo")
        res = app.cmd({"cmd": "select_group", "group_id": g_evolve})
        check(res["status"]["selected_account_id"] == evolve[1], "Evolve deveria restaurar Farm 2")
        check(instances(res["status"]) == baseline, "selecionar grupos recriou WebViews")
        report["group_selection"] = "passou"

        # Grade: numeração só do grupo atual, sem mudar o preenchimento da Grade.
        st = app.shortcut("g", "command")
        check(st["main_view_mode"] == "grid", "⌘G deveria abrir a Grade")
        check_shortcut_labels(st, evolve, "Grade/Evolve")
        st = check_numeric_navigation(app, evolve, "Grade/Evolve")
        app.cmd({"cmd": "select_group", "group_id": g_trimps})
        st = app.status()
        check(st["main_view_mode"] == "grid", "selecionar grupo saiu da Grade")
        check_shortcut_labels(st, trimps, "Grade/Trimps")
        st = check_numeric_navigation(app, trimps, "Grade/Trimps")
        report["grid_tiles_trimps"] = [(t["account_id"] in trimps, t["shortcut_label"]) for t in st["grid_tiles"]]
        check(instances(st) == baseline, "Grade/atalhos recriaram WebViews")
        app.cmd({"cmd": "set_view_mode", "mode": "focus"})

        # Estados da barra lateral pelo teclado.
        st = app.resize(WIDE)
        check(st["sidebar"]["mode"] == "expanded" and st["sidebar"]["width"] == 244, f"expandida larga deveria medir 244: {st['sidebar']['width']}")
        check_game_area(st, "expandida")
        st = app.shortcut("s", "command", "option")
        check(st["sidebar"]["mode"] == "compact" and st["sidebar"]["width"] == 56, f"⌥⌘S deveria compactar (56): {st['sidebar']['mode']} {st['sidebar']['width']}")
        check_game_area(st, "compacta")
        rail = [r for r in st["sidebar"]["rows"] if r["kind"] == "rail_account"]
        check([r["shortcut"] for r in rail if r["id"] in trimps] == ["⌘1", "⌘2"], f"trilho deveria numerar o Trimps: {rail}")
        st = app.shortcut("s", "command", "control")
        check(st["sidebar"]["mode"] == "hidden" and st["sidebar"]["width"] == 0, "⌃⌘S deveria ocultar")
        check(not st["sidebar"]["top_bar"]["controls"]["account_picker"]["hidden"], "seletor de conta deveria aparecer com a barra oculta")
        check_game_area(st, "oculta")
        st = app.shortcut("s", "command", "control")
        check(st["sidebar"]["mode"] == "compact", "⌃⌘S deveria restaurar o último estado visível (compacta)")
        st = app.shortcut("s", "command", "option")
        check(st["sidebar"]["mode"] == "expanded", "⌥⌘S deveria expandir")
        check(instances(st) == baseline, "alternar estados recriou WebViews")

        # E pelo ponteiro: barra superior, rodapé e trilho.
        st = app.click("top_bar.sidebar")
        check(st["sidebar"]["mode"] == "hidden", "botão da barra superior deveria ocultar")
        st = app.click("top_bar.sidebar")
        check(st["sidebar"]["mode"] == "expanded", "botão da barra superior deveria restaurar")
        st = app.click("sidebar.compact")
        check(st["sidebar"]["mode"] == "compact", "botão do rodapé deveria compactar")
        st = app.click(f"rail_group:{g_evolve}:select")
        check(st["sidebar"]["current_group_id"] == g_evolve, "monograma do trilho deveria selecionar o grupo")
        st = app.click("rail.expand")
        check(st["sidebar"]["mode"] == "expanded", "botão do trilho deveria expandir")
        check(instances(st) == baseline, "botões de estado recriaram WebViews")
        labels = {m["title"] for m in st["main_menu_shortcuts"] if m["key"] == "s"}
        check({"Ocultar barra lateral", "Compactar barra lateral"} <= labels, f"menu Visualizar sem os itens da barra lateral: {labels}")
        report["sidebar_states"] = "passou"

        # Pontos de entrada preservados.
        for control, field in (("top_bar.catalog", "showing_catalog"), ("top_bar.history", "showing_history")):
            st = app.click(control)
            check(st[field], f"{control} não abriu o painel")
            st = app.click(control)
            check(not st[field], f"{control} não fechou o painel")
        st = app.click("top_bar.live")
        check(st["live_panel"]["open"], "Lives não abriu")
        st = app.click("top_bar.live")
        check(not st["live_panel"]["open"], "Lives não fechou")
        st = app.click("sidebar.login")
        check(st["login_vault"]["showing_panel"], "Cofre não abriu pelo rodapé")
        app.cmd({"cmd": "close_login_panel"})
        st = app.click("top_bar.new_tab")
        check(st["main_view_mode"] == "new_tab", "Nova aba não abriu")
        app.cmd({"cmd": "cancel_new_tab"})
        report["entry_points"] = "passou"

        # Janela estreita com títulos longos, nos três estados e nos dois modos.
        layouts = {}
        for mode in ("focus", "grid"):
            app.cmd({"cmd": "set_view_mode", "mode": mode})
            for sidebar_mode in ("expanded", "compact", "hidden"):
                app.cmd({"cmd": "set_sidebar_mode", "mode": sidebar_mode})
                for size in (NARROW, WIDE):
                    st = app.resize(size)
                    key = f"{mode}/{sidebar_mode}/{size[0]}"
                    layouts[key] = check_layout(st, key)
                    check_game_area(st, key)
        check(layouts["focus/expanded/860"]["width"] == 220, "expandida estreita deveria medir 220")
        report["layouts"] = layouts
        app.cmd({"cmd": "set_view_mode", "mode": "focus"})
        app.cmd({"cmd": "set_sidebar_mode", "mode": "expanded"})

        # Cadeia de teclado na ordem visual.
        st = app.status()
        chain = st["sidebar"]["key_view_chain"]
        rows = [f"{r['kind']}:{r['id']}:select" for r in st["sidebar"]["rows"] if r["kind"] in ("group", "account") and "select" in r["frames"]]
        selects = [c for c in chain if c.endswith(":select")]
        check(selects == rows, f"cadeia de teclado fora da ordem da lista: {selects} ≠ {rows}")
        top = ["top_bar_sidebar_button", "top_bar_mode_control", "top_bar_catalog_button", "top_bar_history_button", "top_bar_live_button", "top_bar_add_button"]
        check(chain[: len(top)] == top, f"cadeia deveria começar pela barra superior: {chain}")
        check(chain[-2:] == ["sidebar_login_button", "sidebar_compact_button"], f"cadeia deveria terminar no rodapé: {chain}")
        report["key_view_chain"] = chain

        # Grupo sem sessões: selecionável, sem atalhos.
        for ident in trimps:
            app.cmd({"cmd": "close_session", "account_id": ident})
        app.cmd({"cmd": "select_group", "group_id": g_evolve})
        app.shortcut("3", "command")
        res = app.cmd({"cmd": "select_group", "group_id": g_trimps})
        st = res["status"]
        check(res["focused_account"] is None and st["selected_account_id"] == evolve[2], "grupo sem sessões não deveria mudar a conta em foco")
        check(st["sidebar"]["current_group_id"] == g_trimps and row(st, "group", g_trimps)["selected"], "grupo sem sessões deveria ficar selecionado")
        check_shortcut_labels(st, [], "Trimps sem sessões")
        check_numeric_navigation(app, [], "Trimps sem sessões")
        st = app.click(f"account:{evolve[0]}:select")
        check(st["sidebar"]["current_group_id"] == g_evolve, "selecionar conta do Evolve deveria trazer o grupo junto")
        report["empty_group"] = "passou"
    return report


# ---------------------------------------------------------------------------
# Cenário B: 2 + 2 sessões e restauração do estado


def scenario_b(binary: Path, root: Path) -> dict[str, Any]:
    report: dict[str, Any] = {}
    with IdleHub(binary, root / "b") as app:
        app.cmd({"cmd": "cancel_new_tab"})
        evolve = [app.open(EVOLVE, "Evolve Idle", n) for n in ("Main", "Farm")]
        trimps = [app.open(TRIMPS, "Trimps", n) for n in ("Principal", "Alt")]
        st = app.cmd({"cmd": "set_view_mode", "mode": "grid"})["status"]
        groups = groups_by_name(st)
        check(sorted(t["account_id"] for t in st["grid_tiles"]) == sorted(evolve + trimps), "Grade deveria mostrar as 4 sessões dos dois jogos")
        check_shortcut_labels(st, trimps, "2+2/Trimps")
        st = check_numeric_navigation(app, trimps, "2+2/Trimps")
        check(st["sidebar"]["current_group_id"] == groups["Trimps"]["id"], "⌘3/⌘4 vazios não deveriam mudar de jogo")
        app.cmd({"cmd": "select_group", "group_id": groups["Evolve Idle"]["id"]})
        st = check_numeric_navigation(app, evolve, "2+2/Evolve")
        report["grid_labels"] = {account_name(st, t["account_id"]): t["shortcut_label"] for t in st["grid_tiles"]}
        app.cmd({"cmd": "set_sidebar_mode", "mode": "compact"})
        app.shortcut("s", "command", "control")
    with IdleHub(binary, root / "b") as app:
        st = app.status()
        check(st["sidebar"]["mode"] == "hidden" and st["sidebar"]["last_visible"] == "compact", f"estado não restaurado: {st['sidebar']['mode']}/{st['sidebar']['last_visible']}")
        st = app.shortcut("s", "command", "control")
        check(st["sidebar"]["mode"] == "compact", "⌃⌘S após reiniciar deveria voltar à compacta")
        check(st["sidebar"]["current_group_id"] == groups["Evolve Idle"]["id"], "grupo atual deveria seguir a conta restaurada")
        report["restore"] = "passou"
    return report


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bin", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    binary = args.bin.resolve()
    root = Path(tempfile.mkdtemp(prefix="idlehub-275-"))
    result: dict[str, Any] = {"binary": str(binary), "passed": False}
    try:
        print("=== Cenário A: 4 contas no Evolve + 2 no Trimps ===")
        result["scenario_a"] = scenario_a(binary, root)
        print("  [OK] grupos, ⌘1–⌘4 em Foco e Grade, estados, entradas, janela estreita e teclado")
        print("=== Cenário B: 2 + 2 sessões e reinício ===")
        result["scenario_b"] = scenario_b(binary, root)
        print("  [OK] numeração só do grupo atual com a Grade cheia e estado restaurado")
        result["passed"] = True
    except Failure as err:
        result["error"] = str(err)
        print(f"  [FALHOU] {err}")
    finally:
        shutil.rmtree(root, ignore_errors=True)
        args.out.write_text(json.dumps(result, indent=2, ensure_ascii=False))
    return 0 if result["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
