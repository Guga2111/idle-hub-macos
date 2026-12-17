#!/usr/bin/env python3
"""Acessibilidade, retorno de foco e aparência do redesign (#277), no binário real `idle-hub`.

Cada execução usa `--state-dir` e socket temporários, serviços de Keychain só de teste,
`--skip-activation-for-testing` e o hub em `127.0.0.1:9` (inalcançável), como as suítes
#275/#276/#279, cujos auxiliares reaproveita.

Cenário A — retorno do foco do teclado (Evolve 2 contas + Trimps 1):
  * ⌘Y/⌘K/⌘T e Esc (equivalente de tecla) devolvem o foco ao jogo selecionado;
  * Espaço numa linha seleciona a conta e leva o foco ao jogo;
  * ⌃⌘S e ⌥⌘S com o foco na lista passam o foco ao controle equivalente visível;
  * ⌘⇧W na sessão em foco passa o foco ao jogo que fica; ⌘N e ⌘⌥1 focam o jogo;
  * clique no cabeçalho de um quadro da Grade foca o jogo daquele quadro.

Cenário B — Esc de teclado real (System Events, `key code 53`) no campo de URL da Nova aba.
  Ativa o app: roda por último, só com `--real-screen`. As demais instâncias usam
  `--no-activate-for-testing` e não tiram o foco de quem está usando o Mac.
  O Esc sintético (`post_key`) não chega ao editor de campo como o real; por isso este passo
  usa um evento de hardware, só depois de confirmar que a janela de teste é a da frente. Sem a
  frente garantida, o passo é registrado como pulado, nunca como aprovado.

Cenário C — árvore de acessibilidade real (System Events), como o VoiceOver a recebe, com a
  barra expandida e compacta, em Foco e em Grade: todo botão tem rótulo; contas e grupos
  expõem `AXValueDescription` (estado, ⌘N, RAM, tempo de sessão) e `AXSelected` coerentes com
  a seleção. Sem ativar o app, só roda se a janela estiver no Space em uso; senão fica
  registrado como pulado (nunca aprovado), e `--real-screen` o repete no fim, com a janela ativa.

Com `--shots`, captura a janela em Dark Aqua e em Aqua (barra expandida/compacta/oculta,
Foco/Grade, janela larga/estreita). A Aqua é forçada só no app com a chave
`NSRequiresAquaSystemAppearance` no domínio `com.idlehub.macos`, apagada ao fim. O script recusa
rodar a captura Aqua se o domínio já existir, para não tocar nas preferências do app real.
A aparência global do macOS não muda.

Requer acesso de Acessibilidade para o terminal (System Events) e a janela visível na tela.

Uso:
    python3 app/scripts/validate_accessibility_continuity.py \\
        --bin app/target/release/idle-hub --out /tmp/validation_277.json [--shots DIR]
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
from validate_focus_grid_frames import screenshot, wait_ready  # noqa: E402
from validate_sidebar_redesign import EVOLVE, NARROW, TRIMPS, WIDE, Failure, IdleHub, check  # noqa: E402
from validate_tab_memory import front  # noqa: E402

APP_DEFAULTS_DOMAIN = "com.idlehub.macos"
LABELED_ROLES = {"AXButton", "AXRadioButton", "AXCheckBox", "AXPopUpButton", "AXRadioGroup"}

# Lê a árvore AX por índices (`UI element i of …`): referências por título falham com “—”.
AX_DUMP = r'''
on clean(v)
  if v is missing value then return ""
  set t to v as text
  set AppleScript's text item delimiters to {linefeed, return, tab}
  set parts to text items of t
  set AppleScript's text item delimiters to " ⏎ "
  return parts as text
end clean

on attr(e, n)
  tell application "System Events"
    try
      return my clean(value of attribute n of e)
    on error
      return ""
    end try
  end tell
end attr

on walk(e, depth, acc)
  if depth > 14 then return
  tell application "System Events" to set r to role of e
  if r is "AXWebArea" then return
  set end of acc to r & tab & my attr(e, "AXDescription") & tab & my attr(e, "AXTitle") & tab & my attr(e, "AXValueDescription") & tab & my attr(e, "AXSelected") & tab & my attr(e, "AXHelp") & tab & my attr(e, "AXSubrole")
  tell application "System Events" to set n to count UI elements of e
  repeat with i from 1 to n
    tell application "System Events" to set k to a reference to UI element i of e
    my walk(k, depth + 1, acc)
  end repeat
end walk

on run argv
  set thePid to (item 1 of argv) as integer
  set acc to {}
  tell application "System Events" to set w to a reference to window 1 of (first process whose unix id is thePid)
  my walk(w, 0, acc)
  set AppleScript's text item delimiters to linefeed
  return acc as text
end run
'''
AX_FIELDS = ("role", "description", "title", "value_description", "selected", "help", "subrole")
# Botões padrão da janela: o AppKit os identifica pelo subrole, sem AXDescription.
WINDOW_BUTTONS = {"AXCloseButton", "AXMinimizeButton", "AXZoomButton", "AXFullScreenButton"}


def osascript(*lines: str, args: tuple[str, ...] = ()) -> subprocess.CompletedProcess[str]:
    cmd = ["osascript"]
    for line in lines:
        cmd += ["-e", line]
    return subprocess.run(cmd + list(args), capture_output=True, text=True, timeout=300)


def frontmost_pid() -> int | None:
    res = osascript('tell application "System Events" to get unix id of first process whose frontmost is true')
    return int(res.stdout.strip()) if res.returncode == 0 and res.stdout.strip().isdigit() else None


def ax_tree(pid: int) -> list[dict[str, str]]:
    res = osascript(AX_DUMP, args=(str(pid),))
    check(res.returncode == 0, f"System Events não leu a árvore AX (dê acesso de Acessibilidade ao terminal): {res.stderr.strip()}")
    return [dict(zip(AX_FIELDS, (line.split("\t") + [""] * 7)[:7])) for line in res.stdout.splitlines()]


def open_sessions(app: IdleHub) -> dict[str, str]:
    ids = {
        "A": app.open(EVOLVE, "Evolve", "Teste A"),
        "B": app.open(EVOLVE, "Evolve", "Teste B"),
        "C": app.open(TRIMPS, "Trimps", "Teste C"),
    }
    for name, ident in ids.items():
        wait_ready(app, ident, TRIMPS if name == "C" else EVOLVE)
    app.resize(WIDE)
    front(app)
    app.cmd({"cmd": "select_account", "account_id": ids["A"]})
    return ids


# ---------------------------------------------------------------------------
# Cenário A: retorno do foco do teclado


def scenario_focus(binary: Path, root: Path) -> list[dict[str, Any]]:
    steps: list[dict[str, Any]] = []
    with IdleHub(binary, root) as app:
        ids = open_sessions(app)
        names = {v: k for k, v in ids.items()}

        def expect(step: str, want: str) -> None:
            time.sleep(0.5)
            st = app.status()
            got = st["first_responder"]
            readable = got
            for ident, name in names.items():
                readable = readable.replace(ident, name)
            steps.append({"step": step, "first_responder": readable, "view": st["main_view_mode"], "sidebar": st["sidebar"]["mode"]})
            want_readable = want
            for ident, name in names.items():
                want_readable = want_readable.replace(ident, name)
            check(got == want, f"{step}: foco em {readable}, esperado {want_readable}")

        def key(k: str, *mods: str) -> None:
            app.cmd({"cmd": "post_key", "key": k, "modifiers": list(mods)})

        def esc() -> None:
            app.cmd({"cmd": "trigger_shortcut", "key": "\u001b", "modifiers": []})

        web = lambda name: f"webview:{ids[name]}"  # noqa: E731
        expect("selecionar A", web("A"))
        key("y", "command")
        expect("⌘Y abre Histórico", "history_close_button")
        key("\u001b")
        expect("Esc fecha Histórico", web("A"))
        key("k", "command")
        expect("⌘K abre Catálogo", "catalog_close_button")
        key("\u001b")
        expect("Esc fecha Catálogo", web("A"))
        key("t", "command")
        expect("⌘T abre Nova aba", "url_field")
        esc()
        expect("Esc fecha Nova aba", web("A"))

        app.cmd({"cmd": "focus_control", "control": f"account:{ids['B']}:select"})
        expect("teclado na linha de B", f"account:{ids['B']}:select")
        key(" ")
        expect("Espaço seleciona B", web("B"))
        app.cmd({"cmd": "focus_control", "control": f"account:{ids['B']}:select"})
        key("s", "control", "command")
        expect("⌃⌘S oculta com foco na lista", "top_bar_sidebar_button")
        key("s", "control", "command")
        expect("⌃⌘S mostra a barra", "top_bar_sidebar_button")
        app.cmd({"cmd": "focus_control", "control": f"account:{ids['B']}:select"})
        key("s", "option", "command")
        expect("⌥⌘S compacta com foco na lista", "rail_expand_button")
        key("s", "option", "command")
        expect("⌥⌘S expande", "sidebar_compact_button")

        key("2", "command")
        expect("⌘2 foca B", web("B"))
        key("W", "command", "shift")
        expect("⌘⇧W encerra B", web("A"))
        key("1", "command")
        expect("⌘1 foca A", web("A"))

        key("2", "command", "option")
        expect("⌘⌥2 Grade", web("A"))
        st = app.status()
        other = next(t for t in st["grid_tiles"] if not t["hidden"] and t["account_id"] == ids["C"])
        app.cmd({"cmd": "pointer_click", "control": f"grid:{other['slot_index']}:select"})
        expect("clique no cabeçalho do quadro de C", web("C"))
        key("1", "command", "option")
        expect("⌘⌥1 volta ao Foco", web("C"))
        app.cmd({"cmd": "pointer_click", "control": f"account:{ids['A']}:select"})
        expect("clique na linha de A", web("A"))
    return steps


# ---------------------------------------------------------------------------
# Cenário B: Esc de teclado real no campo de texto


def scenario_hardware_esc(binary: Path, root: Path) -> dict[str, Any]:
    # Ativa o app (teclado real): sem `--no-activate-for-testing`, curto e no fim, com `--real-screen`.
    with IdleHub(binary, root, no_activate=False) as app:
        ident = app.open(TRIMPS, "Trimps", "Teste")
        wait_ready(app, ident, TRIMPS)
        app.cmd({"cmd": "select_account", "account_id": ident})
        app.cmd({"cmd": "open_new_tab_panel"})
        front(app)
        time.sleep(0.6)
        st = app.status()
        check(st["main_view_mode"] == "new_tab" and st["first_responder"] == "url_field", f"Nova aba sem foco no campo: {st['first_responder']}")
        if frontmost_pid() != st["pid"]:
            return {"skipped": "a janela de teste não ficou na frente; o Esc real não foi enviado"}
        osascript('tell application "System Events" to key code 53')
        time.sleep(0.8)
        st = app.status()
        check(st["main_view_mode"] == "game", f"Esc real não fechou a Nova aba ({st['main_view_mode']})")
        check(st["first_responder"] == f"webview:{ident}", f"Esc real deixou o foco em {st['first_responder']}")
        return {"view_after": st["main_view_mode"], "first_responder_after": "webview:<conta>"}


# ---------------------------------------------------------------------------
# Cenário C: árvore de acessibilidade real


def ax_window_count(pid: int) -> int:
    res = osascript(f'tell application "System Events" to count windows of (first process whose unix id is {pid})')
    return int(res.stdout.strip() or 0) if res.returncode == 0 else 0


def scenario_ax(binary: Path, root: Path, activate: bool = False) -> dict[str, Any]:
    report: dict[str, Any] = {}
    with IdleHub(binary, root, no_activate=not activate) as app:
        ids = open_sessions(app)
        time.sleep(6.5)  # primeira amostra de RAM
        pid = app.status()["pid"]
        front(app)
        if not activate and ax_window_count(pid) == 0:
            # Sem ativar, a janela fica no Space em que foi criada; se quem usa o Mac está em
            # outro (por exemplo, um app em tela cheia), o System Events não a enxerga.
            return {"skipped": "a janela de teste não está no Space em uso e o app não pode ser ativado; rode com --real-screen"}
        for sidebar in ("expanded", "compact"):
            app.cmd({"cmd": "set_sidebar_mode", "mode": sidebar})
            for view in ("focus", "grid"):
                app.cmd({"cmd": "set_view_mode", "mode": view})
                front(app)
                time.sleep(1.0)
                where = f"{sidebar}/{view}"
                st = app.status()
                tree = ax_tree(pid)
                unlabeled = [
                    n for n in tree
                    if n["role"] in LABELED_ROLES and n["subrole"] not in WINDOW_BUTTONS and not (n["description"] or n["title"])
                ]
                check(not unlabeled, f"{where}: controles sem rótulo {unlabeled}")
                buttons = {}
                for n in tree:
                    if n["role"] == "AXButton":
                        buttons.setdefault(n["description"], []).append(n)
                selected = st["selected_account_id"]
                # Linhas (expandida) e trilho (compacta): cada conta, com estado e RAM no valor.
                accounts = {"Teste A": ids["A"], "Teste B": ids["B"], "Teste C": ids["C"]}
                game = {"Teste A": "Evolve", "Teste B": "Evolve", "Teste C": "Trimps"}
                for name, ident in accounts.items():
                    label = name if sidebar == "expanded" else f"{name}, {game[name]}"
                    node = buttons.get(label, [None])[0]
                    check(node is not None, f"{where}: conta {label!r} fora da árvore AX")
                    vd = node["value_description"]
                    check(vd.startswith("ativa") and "memória" in vd and "MiB" in vd and "sessão aberta há" in vd, f"{where}/{label}: valor acessível {vd!r}")
                    check(node["selected"] == ("true" if ident == selected else "false"), f"{where}/{label}: AXSelected {node['selected']!r}")
                for group, count in (("Evolve", "2 de 4 contas ativas"), ("Trimps", "1 de 4 contas ativas")):
                    node = buttons.get(group, [None])[0]
                    check(node is not None and node["value_description"] == count, f"{where}: grupo {group} {node}")
                if view == "grid":
                    for name in accounts:
                        tile = [n for n in buttons.get(f"{name}, {game[name]}", []) if "Duplo clique" in n["help"]]
                        check(tile, f"{where}: cabeçalho do quadro de {name} fora da árvore AX")
                        check(f"Focar {name}" in buttons, f"{where}: ⤢ de {name} fora da árvore AX")
                report[where] = [{k: v for k, v in n.items() if v} for n in tree if n["role"] in LABELED_ROLES]
    return report


# ---------------------------------------------------------------------------
# Capturas em Dark Aqua e Aqua


def capture(binary: Path, root: Path, shots: Path, tag: str) -> list[str]:
    taken = []
    with IdleHub(binary, root) as app:
        open_sessions(app)
        time.sleep(6.5)
        plan = [
            ("foco-expandida-larga", "focus", "expanded", WIDE),
            ("grade-expandida-larga", "grid", "expanded", WIDE),
            ("grade-compacta-estreita", "grid", "compact", NARROW),
            ("foco-expandida-estreita", "focus", "expanded", NARROW),
            ("foco-oculta-estreita", "focus", "hidden", NARROW),
        ]
        for name, view, sidebar, size in plan:
            app.cmd({"cmd": "set_view_mode", "mode": view})
            app.cmd({"cmd": "set_sidebar_mode", "mode": sidebar})
            app.resize(size)
            front(app)
            screenshot(app.status(), shots, f"{tag}-{name}")
            taken.append(f"{tag}-{name}.png")
        app.cmd({"cmd": "set_sidebar_mode", "mode": "expanded"})
    return taken


def app_domain_exists() -> bool:
    return subprocess.run(["defaults", "read", APP_DEFAULTS_DOMAIN], capture_output=True).returncode == 0


def capture_both(binary: Path, root: Path, shots: Path) -> dict[str, Any]:
    system = subprocess.run(["defaults", "read", "-g", "AppleInterfaceStyle"], capture_output=True, text=True).stdout.strip()
    out: dict[str, Any] = {"system_appearance": system or "Light"}
    out["system"] = capture(binary, root / "sys", shots, "escuro" if system == "Dark" else "claro")
    if system == "Dark":
        if app_domain_exists():
            out["aqua"] = f"pulado: o domínio {APP_DEFAULTS_DOMAIN} já existe neste Mac"
            return out
        subprocess.run(["defaults", "write", APP_DEFAULTS_DOMAIN, "NSRequiresAquaSystemAppearance", "-bool", "YES"], check=True)
        try:
            out["aqua"] = capture(binary, root / "aqua", shots, "claro")
        finally:
            subprocess.run(["defaults", "delete", APP_DEFAULTS_DOMAIN], capture_output=True)
        check(not app_domain_exists(), f"domínio {APP_DEFAULTS_DOMAIN} não foi apagado")
    else:
        out["aqua"] = "o sistema já está em Aqua; Dark Aqua exige mudar a aparência do sistema (manual)"
    return out


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bin", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--shots", type=Path, help="diretório para capturas em Dark Aqua e Aqua")
    parser.add_argument("--real-screen", action="store_true", help="roda no fim, ativando o app por alguns segundos, o Esc de teclado real e (se a janela não estava no Space em uso) a árvore AX")
    args = parser.parse_args()
    binary = args.bin.resolve()
    report: dict[str, Any] = {"binary": str(binary)}
    try:
        with tempfile.TemporaryDirectory(prefix="ih277-") as tmp:
            root = Path(tmp)
            print("=== Cenário A: retorno do foco do teclado ===")
            report["focus"] = scenario_focus(binary, root / "a")
            print(f"  [OK] {len(report['focus'])} passos com o foco onde devia")
            print("=== Cenário C: árvore de acessibilidade real ===")
            report["accessibility"] = scenario_ax(binary, root / "c")
            if "skipped" in report["accessibility"]:
                print(f"  [PULADO] {report['accessibility']['skipped']}")
            else:
                print(f"  [OK] rótulos, valores e seleção em {len(report['accessibility'])} combinações")
            if args.shots:
                print("=== Capturas: Dark Aqua e Aqua ===")
                report["appearance"] = capture_both(binary, root / "d", args.shots)
                print(f"  [OK] {report['appearance']}")
            # Por último, numa execução curta e só a pedido: os únicos passos que ativam o app.
            if args.real_screen and "skipped" in report["accessibility"]:
                print("=== Cenário C (com a janela ativa) ===")
                report["accessibility"] = scenario_ax(binary, root / "c2", activate=True)
                print(f"  [OK] rótulos, valores e seleção em {len(report['accessibility'])} combinações")
            print("=== Cenário B: Esc de teclado real na Nova aba ===")
            if args.real_screen:
                report["hardware_esc"] = scenario_hardware_esc(binary, root / "b")
            else:
                report["hardware_esc"] = {"skipped": "exige ativar o app e o teclado real; rode com --real-screen"}
            print(f"  [{'PULADO' if 'skipped' in report['hardware_esc'] else 'OK'}] {report['hardware_esc']}")
    except Failure as err:
        report["failure"] = str(err)
        args.out.write_text(json.dumps(report, indent=2, ensure_ascii=False))
        print(f"FALHOU: {err}", file=sys.stderr)
        return 1
    report["passed_all"] = True
    args.out.write_text(json.dumps(report, indent=2, ensure_ascii=False))
    print(f"Validação #277 concluída. Relatório em {args.out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
