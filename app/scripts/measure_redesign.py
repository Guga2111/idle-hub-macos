#!/usr/bin/env python3
"""Compara builds release do Idle Hub com Evolve Idle real (Oriens #278).

Execute no Mac com a sessão gráfica desbloqueada, permissões de Acessibilidade
e Gravação de Tela e sem interagir com a janela durante a coleta. Use builds de
dois SHAs, sem outras execuções do Idle Hub ou novos processos WebKit concorrentes.
"""

from __future__ import annotations

import argparse
import ctypes
import json
import runpy
import subprocess
import tempfile
import time
from collections import Counter
from pathlib import Path

from validate_focus_grid_frames import wait_ready
from validate_sidebar_redesign import EVOLVE, WIDE, IdleHub, check
from validate_tab_memory import cost, front


SETTLE = 8
SAMPLES = 12
ROLES = {"WebContent", "GPU", "Networking"}
WINDOW_BOUNDS = {"X": 80, "Y": 60, "Width": WIDE[0], "Height": WIDE[1]}


class WindowMoved(AssertionError):
    """A geometria da amostra deixou de ser comparável."""


# Como em #260: PIDs das vistas + diferença de processos WebKit antes da partida.
# RUSAGE_INFO_V2 tem 16 bytes de UUID e 18 contadores de 64 bits (sys/resource.h).
RUsageV2 = ctypes.c_uint64 * 20
lib = ctypes.CDLL("/usr/lib/libSystem.B.dylib", use_errno=True)
lib.proc_pid_rusage.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.c_void_p]


WINDOW_SWIFT = """
import Foundation
import CoreGraphics
let args = CommandLine.arguments
let pid = Int32(args[1])!
let wait = args.contains("wait")
let deadline = ProcessInfo.processInfo.systemUptime + 10
repeat {
    let windows = CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID)
        as? [[String: Any]] ?? []
    if let window = windows.first(where: {
        $0[kCGWindowOwnerPID as String] as? Int32 == pid &&
        $0[kCGWindowLayer as String] as? Int == 0
    }) {
        let result: [String: Any] = [
            "id": window[kCGWindowNumber as String]!,
            "bounds": window[kCGWindowBounds as String]!,
            "monotonic": ProcessInfo.processInfo.systemUptime
        ]
        print(String(decoding: try JSONSerialization.data(withJSONObject: result), as: UTF8.self))
        exit(0)
    }
    if wait { Thread.sleep(forTimeInterval: 0.010) }
} while wait && ProcessInfo.processInfo.systemUptime < deadline
print("null")
"""


def helpers(work: Path) -> tuple[Path, Path]:
    capture = Path(__file__).resolve().parents[2] / (
        "docs/design/2026-12-15-foco-grade/ferramentas/capturar_app_atual.py"
    )
    tools = []
    for name, source in (("window", WINDOW_SWIFT), ("ax", runpy.run_path(str(capture))["AX_SWIFT"])):
        src = work / f"{name}.swift"
        src.write_text(source)
        exe = work / name
        subprocess.run(["swiftc", "-O", str(src), "-o", str(exe)], check=True)
        tools.append(exe)
    return tools[0], tools[1]


def window(exe: Path, pid: int, wait: bool = False) -> dict | None:
    command = [str(exe), str(pid)] + (["wait"] if wait else [])
    return json.loads(subprocess.check_output(command))


def place_window(app: IdleHub, win: Path, ax: Path) -> None:
    front(app)
    pid = app.status()["pid"]
    for _ in range(4):
        current = window(win, pid)
        if current and current["bounds"] == WINDOW_BOUNDS:
            return
        bounds = WINDOW_BOUNDS
        subprocess.run([str(ax), str(pid), *map(str, bounds.values())], check=True)
        time.sleep(0.5)
    current = window(win, pid)
    if not current or current["bounds"] != WINDOW_BOUNDS:
        raise WindowMoved(f"janela {pid} não chegou à posição e ao tamanho do ensaio: {current}")


def processes() -> dict[int, str]:
    result = {}
    for row in subprocess.check_output(["ps", "-axo", "pid=,comm="], text=True).splitlines():
        pid, executable = row.strip().split(maxsplit=1)
        name = Path(executable).name
        if name.startswith("com.apple.WebKit."):
            role = name.removeprefix("com.apple.WebKit.")
            if role in ROLES:
                result[int(pid)] = role
    return result


def attributed(status: dict, baseline: dict[int, str], count: int) -> dict[int, str]:
    webkit = {pid: role for pid, role in processes().items() if pid not in baseline}
    accounts = [a for group in status["sidebar_groups"] for a in group["accounts"] if a["has_webview"]]
    content = {a["web_content_pid"] for a in accounts}
    check(len(accounts) == count and len(content) == count and 0 not in content,
          f"WebContent inesperado: {content} para {count} sessões")
    check(content == {p for p, role in webkit.items() if role == "WebContent"},
          f"WebContent diferencial {webkit} diverge das abas {content}")
    expected = Counter(WebContent=count, GPU=1, Networking=1) if count else Counter()
    check(Counter(webkit.values()) == expected, f"serviços WebKit inesperados: {webkit}")
    return {status["pid"]: "App", **webkit}


def footprint(pid: int) -> int:
    data = RUsageV2()
    if lib.proc_pid_rusage(pid, 2, ctypes.byref(data)) != 0:
        raise OSError(ctypes.get_errno(), f"proc_pid_rusage falhou para PID {pid}")
    return data[9]  # ri_phys_footprint, em bytes.


def read_top(path: Path, pids: set[int]) -> list[dict[int, dict]]:
    rows = []
    for block in path.read_text().split("Processes:")[2:]:
        sample = {}
        for line in block.splitlines():
            parts = line.split()
            if len(parts) == 4 and parts[0].isdigit():
                pid, cpu, power, wakeups = parts
                sample[int(pid)] = {
                    "cpu_pct": float(cpu.rstrip("+-")),
                    "power": float(power.rstrip("+-")),
                    "idle_wakeups": int(wakeups.rstrip("+-")),
                }
        check(set(sample) == pids, f"top não encontrou todos os PIDs: {sample}")
        rows.append(sample)
    check(len(rows) == SAMPLES, f"top retornou {len(rows)} de {SAMPLES} amostras")
    return rows


def sample(pids: dict[int, str], top_path: Path) -> list[dict]:
    command = ["/usr/bin/top", "-c", "d", "-l", str(SAMPLES + 1), "-s", "1", "-stats", "pid,cpu,power,idlew"]
    for pid in pids:
        command.extend(["-pid", str(pid)])
    with top_path.open("w") as output:
        top = subprocess.Popen(command, stdout=output)
        start = time.monotonic()
        snapshots = []
        try:
            for i in range(1, SAMPLES + 1):
                time.sleep(max(0, start + i - time.monotonic()))
                snapshots.append({pid: footprint(pid) for pid in pids})
            check(top.wait(timeout=10) == 0, "top falhou")
        finally:
            if top.poll() is None:
                top.kill()
                top.wait()
    top_rows = read_top(top_path, set(pids))
    return [
        {pid: {"phys_bytes": memory[pid], **row[pid]} for pid in pids}
        for memory, row in zip(snapshots, top_rows, strict=True)
    ]


def game_status(app: IdleHub, ids: list[str]) -> list[dict]:
    script = """JSON.stringify({title: document.title, ready: document.readyState,
                save_bytes: (localStorage.getItem('evolved') || '').length,
                viewport: [innerWidth, innerHeight], visibility: document.visibilityState})"""
    games = []
    for ident in ids:
        value = app.cmd({"cmd": "eval_js", "account_id": ident, "script": script})["result"]
        games.append(json.loads(value) if isinstance(value, str) else value)
    check(all("Evolve" in g["title"] and g["ready"] == "complete" for g in games), f"jogo inesperado: {games}")
    return games


def scenario(app: IdleHub, name: str, ids: list[str], mode: str, visibility: str, sidebar: str,
             baseline: dict[int, str], win: Path, ax: Path, dest: Path, shots: bool) -> dict:
    print(f"{dest.name}/{name}", flush=True)
    app.cmd({"cmd": "set_view_mode", "mode": mode})
    if "memory" in app.status():
        app.cmd({"cmd": "set_sidebar_mode", "mode": sidebar})
    if visibility == "hidden" and app.status()["window_state"] == "minimized":
        # Exercita recolher uma janela aberta, como no botão de fechar do AppKit.
        app.cmd({"cmd": "window", "state": "visible"})
        place_window(app, win, ax)
    if app.status()["window_state"] != visibility:
        if visibility == "hidden":
            app.cmd({"cmd": "trigger_window_close_button"})
        else:
            app.cmd({"cmd": "window", "state": visibility})
    if visibility == "visible":
        place_window(app, win, ax)
    time.sleep(SETTLE)
    before = app.status()
    cg_window = window(win, before["pid"])
    visible_count = (len(ids) if mode == "grid" else min(1, len(ids))) if visibility == "visible" else 0
    check(before["window_state"] == visibility and len(before["visible_webview_account_ids"]) == visible_count,
          f"layout/visibilidade divergente em {name}: {before['window_state']}/{before['visible_webview_account_ids']}")
    if (cg_window and cg_window["bounds"]) != (WINDOW_BOUNDS if visibility == "visible" else None):
        raise WindowMoved(f"geometria no WindowServer: {cg_window}; estado esperado: {visibility}")
    pids = attributed(before, baseline, len(ids))
    games_before = game_status(app, ids)
    sampler_before = cost(before) if "memory" in before else None
    snapshots = sample(pids, dest / f"{name}.top.txt")
    after = app.status()
    end_window = window(win, after["pid"])
    if (end_window and end_window["bounds"]) != (cg_window and cg_window["bounds"]):
        raise WindowMoved(f"janela moveu ou redimensionou durante a coleta: {cg_window} → {end_window}")
    check(attributed(after, baseline, len(ids)) == pids, "atribuição mudou durante a coleta")
    check(after["window_state"] == visibility and after["visible_webview_account_ids"] == before["visible_webview_account_ids"],
          "visibilidade mudou durante a coleta")
    games_after = game_status(app, ids)
    sampler_after = cost(after) if "memory" in after else None
    if sampler_before is not None:
        running = bool(ids and visibility == "visible" and (sidebar != "hidden" or mode == "grid"))
        if visibility == "visible" and (
            not (before["window_on_screen"] and after["window_on_screen"])
            or sampler_before["starts"] != sampler_after["starts"]
            or sampler_before["stops"] != sampler_after["stops"]
        ):
            raise WindowMoved(f"janela coberta durante a coleta de {name}")
        start_running = before["memory"]["sampling"]["running"]
        end_running = after["memory"]["sampling"]["running"]
        check(start_running == running == end_running,
              f"temporizador em {name}: esperado {running}, observado {start_running} → {end_running}")
        ticks = sampler_after["samples"] - sampler_before["samples"]
        check(ticks >= 1 if running else ticks == 0, f"{ticks} amostras do indicador em {name}")
    if shots and cg_window:
        subprocess.run(["screencapture", "-x", "-o", "-l", str(cg_window["id"]), str(dest / f"{name}.png")], check=True)
    return {
        "sessions": len(ids), "mode": mode, "window_state": visibility,
        "sidebar": sidebar, "window_bounds": cg_window["bounds"] if cg_window else None,
        "pids": pids, "before_indicator": sampler_before, "after_indicator": sampler_after,
        "before_games": games_before, "after_games": games_after, "samples": snapshots,
    }


def trial(binary: Path, count: int, work: Path, dest: Path, win: Path, ax: Path, shots: bool) -> None:
    dest.mkdir(parents=True)
    baseline = processes()
    app = IdleHub(binary, work, "com.idlehub.macos.redesign278-test")
    ids = []
    try:
        started = time.monotonic()
        proc = app.start()
        first = window(win, proc.pid, wait=True)
        check(first is not None, "a janela inicial não apareceu")
        st = app.status()
        check(st["active_webviews_count"] == 0 and st["skip_activation_for_testing"], "estado inicial não isolado")
        launch_ms = round((first["monotonic"] - started) * 1000, 2)
        app.cmd({"cmd": "cancel_new_tab"})
        st = app.status()
        for i in range(count):
            ids.append(app.open(EVOLVE, "Evolve Idle", f"Teste {i + 1}"))
        for ident in ids:
            wait_ready(app, ident, EVOLVE)
        if ids:
            app.cmd({"cmd": "select_account", "account_id": ids[0]})
        phases = [("foco", "focus", "visible", "expanded")]
        if count:
            phases += [
                ("grade", "grid", "visible", "expanded"),
                ("minimizada", "grid", "minimized", "expanded"),
                ("barra-de-menus", "grid", "hidden", "expanded"),
            ]
        if count == 4 and "memory" in st:
            # ABBA no próprio build, com as mesmas sessões ainda abertas.
            phases += [
                ("ram-visivel-a", "focus", "visible", "expanded"),
                ("ram-oculta-a", "focus", "visible", "hidden"),
                ("ram-oculta-b", "focus", "visible", "hidden"),
                ("ram-visivel-b", "focus", "visible", "expanded"),
                ("ram-trilho", "focus", "visible", "compact"),
            ]
        result = {"binary": str(binary), "git_sha": st["git_sha"], "launch_ms": launch_ms, "scenarios": {}}
        for name, mode, visibility, sidebar in phases:
            for attempt in range(3):
                try:
                    result["scenarios"][name] = scenario(app, name, ids, mode, visibility, sidebar,
                                                         baseline, win, ax, dest, shots)
                    break
                except WindowMoved as exc:
                    if attempt == 2:
                        raise
                    print(f"  repetindo: {exc}", flush=True)
            (dest / "samples.json").write_text(json.dumps(result, indent=2) + "\n")
    finally:
        try:
            for ident in ids:
                app.cmd({"cmd": "delete_account", "account_id": ident})
        finally:
            app.__exit__()


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", type=Path, required=True)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--counts", type=int, choices=(0, 1, 4), nargs="+", default=[0, 1, 4])
    parser.add_argument("--only-build", choices=("base", "redesign"), help="repete só a revisão informada")
    parser.add_argument("--pass-number", type=int, choices=(1, 2), required=True,
                        help="1 mede base → redesign; 2 inverte a ordem")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="ih278-", dir="/tmp") as tmp:
        work = Path(tmp)
        win, ax = helpers(work)
        builds = [("base", args.base.resolve()), ("redesign", args.candidate.resolve())]
        if args.pass_number == 2:
            builds.reverse()
        for label, binary in builds:
            if args.only_build and label != args.only_build:
                continue
            for count in args.counts:
                name = f"p{args.pass_number}-{label}-{count}"
                trial(binary, count, work / name, args.out / name, win, ax, shots=args.pass_number == 1)
                time.sleep(3)


if __name__ == "__main__":
    main()
