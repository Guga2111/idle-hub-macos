#!/usr/bin/env python3
"""Valida a leitura de memória por aba (#279) no binário real `idle-hub`.

Mesmo isolamento da suíte #275 (`validate_sidebar_redesign.IdleHub`): `--state-dir` e socket
temporários, Keychain de teste, `--skip-activation-for-testing` e hub inalcançável.

Cenário A — quatro sessões do mesmo jogo:
  * cada aba tem o próprio WebContent; a leitura de cada uma é do PID que a WebView dela informa
    (`web_content_pid`) e bate com `footprint -p` e `top` do macOS;
  * 256 MiB alocados em uma aba aparecem só na leitura dela;
  * a RAM aparece no cabeçalho dos quadros (≥ 300 pt), no rodapé da conta selecionada e no valor
    acessível e na dica das contas (lista e trilho), em janela larga e estreita;
  * a memória medida do app conta cada processo medido uma vez e separa rede/GPU e o próprio
    app das abas;
  * fechar uma aba remove a leitura dela;
  * barra lateral (métricas): cada conta ativa mostra na 2ª linha a RAM (`short_label`, igual à
    leitura) e o tempo de sessão (coerente com a abertura registrada); contas encerradas não
    mostram nenhum dos dois; o rodapé fixo mostra a memória medida do app (`app_summary` na
    dica), e o app e a soma das abas batem com `footprint -p`; depois de mais de um minuto, o
    tempo já não é `< 1 min`.

Cenário B — outro grupo, encerramento e troca de processo:
  * duas sessões de outro jogo têm leituras próprias;
  * encerrar o WebContent de uma aba deixa a leitura indisponível (“RAM —”) e, depois da
    recuperação, a leitura segue o processo novo; o tempo de sessão não zera na reconexão.

Cenário C — amostragem só com leitura à vista:
  * Foco com barra oculta, janela minimizada ou oculta param o temporizador e as amostras;
    a volta faz uma amostra imediata.

Em todos: nenhuma WebView recriada nem recarregada pela medição (`webview_instance_id` e um
marcador só em RAM JS), e o custo de cada amostra é registrado.

Uso:
    python3 app/scripts/validate_tab_memory.py \\
        --bin app/target/release/idle-hub --out /tmp/validation_279.json [--shots DIR]
"""

from __future__ import annotations

import argparse
import json
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
from validate_focus_grid_frames import check_grid, check_identity, mark_ram, screenshot, wait_ready  # noqa: E402
from validate_sidebar_redesign import EVOLVE, NARROW, TRIMPS, WIDE, Failure, IdleHub, check, instances  # noqa: E402

MIB = 1024 * 1024
INTERVAL = 5.0


def session_label(secs: int) -> str:
    """Espelho de `recovery::format_session_elapsed`."""
    m = max(secs, 0) // 60
    if m == 0:
        return "< 1 min"
    if m < 60:
        return f"{m} min"
    if m < 1440:
        return f"{m // 60} h {m % 60:02d}"
    return f"{m // 1440} d {m // 60 % 24:02d}"


def mib_label(n: int) -> str:
    """Espelho de `memory::format_mib`."""
    return f"{round(n / MIB):,} MiB".replace(",", ".")


def front(app: IdleHub) -> None:
    """Põe a janela de teste na tela: coberta, ela não tem leitura à vista e não amostra.

    Com `--no-activate-for-testing` (padrão do `IdleHub`), o estado `visible` mostra a janela sem
    ativar o app, e ela pode ficar atrás das janelas de quem usa o Mac; o app então ignora só a
    cobertura ao decidir se há leitura à vista. Só a instância lançada sem a flag é ativada pelo
    System Events.
    """
    if app.no_activate:
        # A janela pode ficar atrás das de quem usa o Mac: o app ignora só a cobertura
        # (`window_occlusion_ignored_for_testing`); oculta ou minimizada continua pausando.
        app.cmd({"cmd": "window", "state": "visible"})
        st = app.status()
        check(st["window_visible"] and st["window_occlusion_ignored_for_testing"], f"janela de teste não ficou visível: {st['window_visible']}")
        return
    else:
        pid = app.status()["pid"]
        subprocess.run(["osascript", "-e", f'tell application "System Events" to set frontmost of (first process whose unix id is {pid}) to true'], capture_output=True)
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        st = app.status()
        if st.get("window_on_screen", st["window_visible"]):
            return
        time.sleep(0.2)
    raise Failure("janela de teste não apareceu na tela (coberta por outra janela?)")


def accounts(st: dict[str, Any]) -> dict[str, dict[str, Any]]:
    return {acc["id"]: acc for g in st["sidebar_groups"] for acc in g["accounts"]}


def readings(st: dict[str, Any]) -> dict[str, dict[str, Any]]:
    return st["memory"]["tabs"]


def wait_sample(app: IdleHub, cond, where: str, timeout: float = 3 * INTERVAL, fresh: bool = True) -> dict[str, Any]:
    """Espera uma amostra (nova, com `fresh`) que satisfaça `cond`."""
    start = app.status()["memory"]["sampling"]["samples"] if fresh else -1
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        st = app.status()
        if st["memory"]["sampling"]["samples"] > start and cond(st):
            return st
        time.sleep(0.3)
    st = app.status()
    raise Failure(f"{where}: amostra esperada não chegou ({json.dumps(st['memory'], ensure_ascii=False)[:600]})")


def macos_reading(pid: int) -> dict[str, float | None]:
    """`footprint -p` e coluna MEM do `top`, em MiB (as duas usam unidades de 1024)."""
    out: dict[str, float | None] = {"footprint_mib": None, "top_mib": None, "rss_mib": None}
    fp = subprocess.run(["footprint", "-p", str(pid)], capture_output=True, text=True).stdout
    m = re.search(r"Footprint:\s*([\d.]+)\s*(KB|MB|GB)", fp)
    if m:
        out["footprint_mib"] = float(m.group(1)) * {"KB": 1 / 1024, "MB": 1, "GB": 1024}[m.group(2)]
    top = subprocess.run(["top", "-l", "1", "-stats", "pid,mem", "-pid", str(pid)], capture_output=True, text=True).stdout
    m = re.search(rf"^{pid}\s+([\d.]+)([KMG])", top, re.M)
    if m:
        out["top_mib"] = float(m.group(1)) * {"K": 1 / 1024, "M": 1, "G": 1024}[m.group(2)]
    rss = subprocess.run(["ps", "-o", "rss=", "-p", str(pid)], capture_output=True, text=True).stdout.strip()
    if rss:
        out["rss_mib"] = int(rss) / 1024
    return out


def check_tab_readings(st: dict[str, Any], ids: list[str], where: str) -> dict[str, Any]:
    """Cada aba ativa: leitura exclusiva do PID que a WebView dela informa, em todas as superfícies."""
    accs = accounts(st)
    tabs = readings(st)
    check(sorted(tabs) == sorted(ids), f"{where}: leituras para {sorted(tabs)} ≠ abas {sorted(ids)}")
    pids = [accs[i]["web_content_pid"] for i in ids]
    check(len(set(pids)) == len(pids) and all(p > 0 for p in pids), f"{where}: PIDs {pids}")
    rows = {(r["kind"], r["id"]): r for r in st["sidebar"]["rows"]}
    tiles = {t["account_id"]: t for t in st["grid_tiles"] if not t["hidden"]}
    out = {}
    for ident in ids:
        r = tabs[ident]
        reading = r["reading"]
        name = accs[ident]["account_name"]
        check(reading and reading["kind"] == "exclusive", f"{where}/{name}: leitura {reading}")
        check(reading["pid"] == accs[ident]["web_content_pid"], f"{where}/{name}: PID {reading['pid']} ≠ WebView {accs[ident]['web_content_pid']}")
        check(r["detail"].startswith(r["label"] + " — "), f"{where}/{name}: rótulo {r['label']!r} / {r['detail']!r}")
        acc = accs[ident]
        check(acc["session_opened_at"] is not None and acc["session_elapsed_secs"] >= 0, f"{where}/{name}: sessão sem abertura {acc}")
        # O texto é da última amostra (≤ 5 s + tolerância antes do status).
        recent = {session_label(acc["session_elapsed_secs"] - lag) for lag in range(0, int(INTERVAL) + 3)}
        for kind in ("account", "rail_account"):
            row = rows.get((kind, ident))
            if row is None:
                continue
            check(row["accessibility_value"] and r["spoken"] in row["accessibility_value"], f"{where}/{name}: valor acessível {row['accessibility_value']!r}")
            check("sessão aberta há" in row["accessibility_value"], f"{where}/{name}: valor acessível sem tempo de sessão {row['accessibility_value']!r}")
            check(row["tooltip"] and r["label"] in row["tooltip"] and "Sessão: " in row["tooltip"], f"{where}/{name}: dica {row['tooltip']!r}")
            if kind == "account":
                # Expandida: RAM e tempo à vista, sem passar o mouse.
                check(row["ram_text"] == r["label"], f"{where}/{name}: RAM na linha {row['ram_text']!r} ≠ {r['label']!r}")
                check(row["session_text"] in recent, f"{where}/{name}: tempo na linha {row['session_text']!r} ∉ {recent}")
            else:
                check(row["ram_text"] is None and row["session_text"] is None, f"{where}/{name}: trilho com texto de métricas {row}")
        tile = tiles.get(ident)
        if tile is not None:
            check(r["spoken"] in tile["select_accessibility_value"], f"{where}/{name}: quadro {tile['select_accessibility_value']!r}")
            check(r["spoken"] in tile["accessibility_value"], f"{where}/{name}: grupo do quadro {tile['accessibility_value']!r}")
            if tile["tile_frame"]["width"] >= 300 and tile["tag_text"] is None:
                check(tile["ram_text"] == r["tile_label"], f"{where}/{name}: RAM no cabeçalho {tile['ram_text']!r} ≠ {r['tile_label']!r}")
            if tile["tile_frame"]["width"] < 300:
                check(tile["ram_text"] is None, f"{where}/{name}: RAM em quadro de {tile['tile_frame']['width']} pt")
        out[name] = {"pid": reading["pid"], "mib": r["mib"], "label": r["label"]}
    sel = st["selected_account_id"]
    if sel in tabs and st["sidebar"]["mode"] == "expanded":
        detail = st["sidebar"]["footer_detail"]
        check(tabs[sel]["label"] in detail, f"{where}: rodapé {detail!r} sem {tabs[sel]['label']!r}")
    app_mem = st["memory"]["app"]
    tab_sum = sum(tabs[i]["reading"]["bytes"] for i in ids)
    check(app_mem["tabs_bytes"] == tab_sum, f"{where}: total das abas {app_mem['tabs_bytes']} ≠ soma {tab_sum}")
    check(app_mem["total_bytes"] == app_mem["app_bytes"] + app_mem["tabs_bytes"] + app_mem["live_panel_bytes"] + app_mem["shared_services_bytes"], f"{where}: total {app_mem}")
    check(app_mem["app_bytes"] > 0 and app_mem["shared_services_bytes"] > 0, f"{where}: app ou serviços sem medição {app_mem}")
    check_app_memory_strip(st, where)
    return out


def check_app_memory_strip(st: dict[str, Any], where: str) -> None:
    """Rodapé fixo: total medido do app, com a origem na dica e na ajuda acessível."""
    strip = st["sidebar"]["app_memory"]
    app_mem = st["memory"]["app"]
    check(strip["hidden"] == (st["sidebar"]["mode"] != "expanded"), f"{where}: rodapé da memória oculto={strip['hidden']} na barra {st['sidebar']['mode']}")
    check(strip["text"] == mib_label(app_mem["total_bytes"]), f"{where}: total {strip['text']!r} ≠ {mib_label(app_mem['total_bytes'])}")
    check(strip["tooltip"] == st["memory"]["app_summary"] and strip["tooltip"].startswith("Memória medida do Idle Hub: ") and "soma dos processos medidos" in strip["tooltip"], f"{where}: dica do total {strip['tooltip']!r}")
    check(strip["accessibility_label"] == "Memória do Idle Hub" and strip["accessibility_help"] == strip["tooltip"], f"{where}: total acessível {strip}")
    check(not strip["truncated"], f"{where}: total truncado {strip}")


def compare_with_macos(st: dict[str, Any], ids: list[str]) -> list[dict[str, Any]]:
    rows = []
    accs = accounts(st)
    for ident in ids:
        r = readings(st)[ident]
        pid = r["reading"]["pid"]
        mac = macos_reading(pid)
        ours = r["reading"]["bytes"] / MIB
        ref = mac["footprint_mib"]
        check(ref is not None, f"footprint -p {pid} sem leitura")
        # A amostra e o `footprint` não são simultâneos: tolera a variação de alguns segundos.
        tol = max(16.0, 0.10 * ref)
        check(abs(ours - ref) <= tol, f"{accs[ident]['account_name']}: Idle Hub {ours:.1f} MiB vs footprint {ref:.1f} MiB")
        rows.append({"account": accs[ident]["account_name"], "pid": pid, "idle_hub_mib": round(ours, 1), **{k: (round(v, 1) if v is not None else None) for k, v in mac.items()}})
    # O próprio app (parcela do total do rodapé) também bate com `footprint`.
    app_pid = st["pid"]
    mac = macos_reading(app_pid)
    ours = st["memory"]["app"]["app_bytes"] / MIB
    ref = mac["footprint_mib"]
    check(ref is not None and abs(ours - ref) <= max(16.0, 0.10 * ref), f"app: Idle Hub {ours:.1f} MiB vs footprint {ref}")
    rows.append({"account": "(app Idle Hub)", "pid": app_pid, "idle_hub_mib": round(ours, 1), **{k: (round(v, 1) if v is not None else None) for k, v in mac.items()}})
    tabs_ref = sum(r["footprint_mib"] for r in rows[:-1])
    tabs_ours = st["memory"]["app"]["tabs_bytes"] / MIB
    check(abs(tabs_ours - tabs_ref) <= max(32.0, 0.10 * tabs_ref), f"abas: Idle Hub {tabs_ours:.1f} MiB vs footprint {tabs_ref:.1f} MiB")
    return rows


def cost(st: dict[str, Any]) -> dict[str, Any]:
    s = st["memory"]["sampling"]
    return {k: s[k] for k in ("samples", "processes_measured", "last_sample_micros", "mean_sample_micros", "max_sample_micros", "last_apply_micros", "starts", "stops")}


# ---------------------------------------------------------------------------


def scenario_a(binary: Path, root: Path, shots: Path | None) -> dict[str, Any]:
    report: dict[str, Any] = {}
    with IdleHub(binary, root / "a") as app:
        app.cmd({"cmd": "cancel_new_tab"})
        front(app)
        app.resize(WIDE)
        ids = [app.open(EVOLVE, "Evolve", f"Farm {n}") for n in range(1, 5)]
        ram = {}
        for ident in ids:
            wait_ready(app, ident, EVOLVE)
            ram[ident] = mark_ram(app, ident)
        base = instances(app.status())
        app.cmd({"cmd": "set_view_mode", "mode": "grid"})
        st = wait_sample(app, lambda s: all(readings(s).get(i, {}).get("reading", {}) and readings(s)[i]["reading"]["kind"] == "exclusive" for i in ids), "4 sessões")
        report["wide_expanded"] = check_tab_readings(st, ids, "4 sessões/1240/expandida")
        check_grid(st, ids, "4 sessões/1240/expandida")
        report["macos_comparison"] = compare_with_macos(st, ids)
        screenshot(st, shots, "grade-4-ram-1240")

        # 256 MiB numa aba aparecem só nela.
        before = {i: readings(st)[i]["reading"]["bytes"] for i in ids}
        target = ids[2]
        app.cmd({"cmd": "eval_js", "account_id": target, "script": "window.__ih279 = new Uint8Array(256*1024*1024); for (let i = 0; i < __ih279.length; i += 4096) __ih279[i] = 1; __ih279.length"})
        st = wait_sample(app, lambda s: readings(s)[target]["reading"]["bytes"] - before[target] > 200 * MIB, "alocação de 256 MiB")
        deltas = {accounts(st)[i]["account_name"]: round((readings(st)[i]["reading"]["bytes"] - before[i]) / MIB, 1) for i in ids}
        for i in ids:
            if i != target:
                check(abs(readings(st)[i]["reading"]["bytes"] - before[i]) < 64 * MIB, f"alocação vazou para outra aba: {deltas}")
        report["allocation_delta_mib"] = deltas
        check_tab_readings(st, ids, "após alocação")

        # Janela estreita, barra expandida e compacta.
        for size, mode in ((NARROW, "expanded"), (NARROW, "compact"), (WIDE, "compact")):
            app.resize(size)
            app.cmd({"cmd": "set_sidebar_mode", "mode": mode})
            st = wait_sample(app, lambda s: True, f"{size[0]}/{mode}")
            where = f"4 sessões/{size[0]}/{mode}"
            report[f"{size[0]}_{mode}"] = check_tab_readings(st, ids, where)
            check_grid(st, ids, where)
            if mode == "expanded":
                check(not st["sidebar"]["footer_detail_truncated"] or "RAM" in st["sidebar"]["footer_detail"], f"{where}: rodapé {st['sidebar']['footer_detail']!r}")
                report[f"{size[0]}_footer"] = st["sidebar"]["footer_detail"]
            screenshot(st, shots, f"grade-4-ram-{mode}-{size[0]}")
        app.resize(WIDE)
        app.cmd({"cmd": "set_sidebar_mode", "mode": "expanded"})
        st = app.cmd({"cmd": "set_view_mode", "mode": "focus"})["status"]
        screenshot(st, shots, "foco-ram-rodape-1240")
        report["focus_footer"] = st["sidebar"]["footer_detail"]
        report["focus_footer_tooltip"] = st["sidebar"]["footer_detail_tooltip"]
        report["total_tooltip"] = st["sidebar"]["app_memory"]["tooltip"]
        example = next(r for r in st["sidebar"]["rows"] if r["kind"] == "account")
        report["row_example"] = {k: example[k] for k in ("accessibility_value", "ram_text", "session_text", "tooltip")}
        report["app_memory_strip"] = st["sidebar"]["app_memory"]

        # Passado mais de um minuto da abertura, o tempo da linha anda sem refazer a lista.
        first = accounts(st)[ids[0]]
        wait = 62 - first["session_elapsed_secs"]
        if wait > 0:
            time.sleep(wait)
        st = wait_sample(app, lambda s: True, "tempo de sessão após 1 min")
        row = next(r for r in st["sidebar"]["rows"] if r["kind"] == "account" and r["id"] == ids[0])
        check(row["session_text"] != "< 1 min" and row["session_text"].endswith(" min"), f"tempo de sessão não andou: {row['session_text']!r}")
        check_tab_readings(st, ids, "após 1 min")
        report["session_after_1_min"] = {"elapsed_secs": accounts(st)[ids[0]]["session_elapsed_secs"], "row": row["session_text"]}

        # Fechar uma aba remove a leitura dela.
        closed = ids[1]
        app.cmd({"cmd": "close_session", "account_id": closed})
        rest = [i for i in ids if i != closed]
        st = app.status()
        check(closed not in readings(st), "leitura da aba fechada continua no status")
        st = wait_sample(app, lambda s: closed not in readings(s), "após fechar")
        check_tab_readings(st, rest, "após fechar uma aba")
        row = next(r for r in st["sidebar"]["rows"] if r["kind"] == "account" and r["id"] == closed)
        check("RAM" not in (row["tooltip"] or "") and "memória" not in (row["accessibility_value"] or ""), f"conta encerrada ainda com RAM: {row}")
        check(row["ram_text"] is None and row["session_text"] is None and "sessão aberta" not in (row["accessibility_value"] or ""), f"conta encerrada com métricas: {row}")
        check(accounts(st)[closed]["session_opened_at"] is None, "conta encerrada ainda com abertura de sessão")
        check_identity(app, {k: v for k, v in base.items() if k != closed}, {k: v for k, v in ram.items() if k != closed}, "cenário A")
        report["cost"] = cost(st)
    return report


def scenario_b(binary: Path, root: Path, shots: Path | None) -> dict[str, Any]:
    report: dict[str, Any] = {}
    with IdleHub(binary, root / "b") as app:
        app.cmd({"cmd": "cancel_new_tab"})
        front(app)
        app.resize(WIDE)
        evolve = [app.open(EVOLVE, "Evolve", f"Main {n}") for n in (1, 2)]
        trimps = [app.open(TRIMPS, "Trimps", f"Alt {n}") for n in (1, 2)]
        for ident, url in zip(evolve + trimps, [EVOLVE, EVOLVE, TRIMPS, TRIMPS]):
            wait_ready(app, ident, url)
        app.cmd({"cmd": "set_view_mode", "mode": "grid"})
        app.cmd({"cmd": "select_account", "account_id": trimps[0]})
        st = wait_sample(app, lambda s: all(readings(s).get(i, {}).get("reading") for i in evolve + trimps), "dois grupos")
        report["two_groups"] = check_tab_readings(st, evolve + trimps, "dois grupos")
        screenshot(st, shots, "grade-dois-grupos-ram")

        # Encerrar o processo: leitura indisponível, depois o processo novo.
        victim = trimps[1]
        old_pid = accounts(st)[victim]["web_content_pid"]
        opened = accounts(st)[victim]["session_opened_at"]
        app.cmd({"cmd": "terminate_web_content", "account_id": victim})
        st = wait_sample(app, lambda s: readings(s)[victim]["reading"] and readings(s)[victim]["reading"]["kind"] == "unavailable", "processo encerrado", timeout=10, fresh=False)
        report["after_kill"] = {"label": readings(st)[victim]["label"], "detail": readings(st)[victim]["detail"], "spoken": readings(st)[victim]["spoken"]}
        check(readings(st)[victim]["label"] == "RAM —", f"leitura após encerrar: {readings(st)[victim]}")
        tile = next((t for t in st["grid_tiles"] if t["account_id"] == victim), None)
        if tile is not None:
            check("indisponível" in tile["select_accessibility_value"], f"quadro após encerrar: {tile['select_accessibility_value']!r}")
        wait_ready(app, victim, TRIMPS, timeout=60)
        st = wait_sample(app, lambda s: (readings(s)[victim]["reading"] or {}).get("kind") == "exclusive", "processo novo", timeout=30)
        new_pid = readings(st)[victim]["reading"]["pid"]
        check(new_pid != old_pid and new_pid == accounts(st)[victim]["web_content_pid"], f"PID {old_pid} → {new_pid}")
        report["process_swap"] = {"old_pid": old_pid, "new_pid": new_pid}
        check(accounts(st)[victim]["session_opened_at"] == opened, f"reconexão zerou o tempo de sessão: {opened} → {accounts(st)[victim]['session_opened_at']}")
        report["session_kept_after_reconnect"] = {"opened_at": opened, "session_label": accounts(st)[victim]["session_label"]}
        check_tab_readings(st, evolve + trimps, "após troca de processo")
        report["cost"] = cost(st)
    return report


def scenario_c(binary: Path, root: Path) -> dict[str, Any]:
    report: dict[str, Any] = {}
    with IdleHub(binary, root / "c") as app:
        app.cmd({"cmd": "cancel_new_tab"})
        front(app)
        ident = app.open(EVOLVE, "Evolve", "Solo")
        wait_ready(app, ident, EVOLVE)
        app.cmd({"cmd": "set_view_mode", "mode": "focus"})
        wait_sample(app, lambda s: s["memory"]["sampling"]["running"], "barra expandida")

        def paused(where: str) -> None:
            time.sleep(0.5)
            st = app.status()
            check(not st["memory"]["sampling"]["running"], f"{where}: amostragem continua")
            n = st["memory"]["sampling"]["samples"]
            time.sleep(INTERVAL + 2.5)
            st = app.status()
            check(st["memory"]["sampling"]["samples"] == n, f"{where}: {st['memory']['sampling']['samples'] - n} amostra(s) fora de vista")
            report[where] = "parada"

        def resumed(where: str, *actions: dict[str, Any]) -> None:
            n = app.status()["memory"]["sampling"]["samples"]
            started = time.monotonic()
            for action in actions:
                app.cmd(action)
            if any(a.get("state") == "visible" for a in actions):
                front(app)
            st = app.status()
            while not (st["memory"]["sampling"]["running"] and st["memory"]["sampling"]["samples"] > n):
                check(time.monotonic() - started < 3, f"{where}: amostragem não voltou ({st['memory']['sampling']})")
                time.sleep(0.1)
                st = app.status()
            report[where] = f"amostra em {time.monotonic() - started:.2f} s (antes do intervalo de {INTERVAL:.0f} s)"

        app.cmd({"cmd": "set_sidebar_mode", "mode": "hidden"})
        paused("foco + barra oculta")
        # Sem amostras, a linha (fora de vista) não é reescrita: nada de trabalho escondido.
        st = app.status()
        report["hidden_sidebar_samples_frozen"] = st["memory"]["sampling"]["samples"]
        resumed("grade + barra oculta", {"cmd": "set_view_mode", "mode": "grid"})
        app.cmd({"cmd": "set_sidebar_mode", "mode": "expanded"})
        app.cmd({"cmd": "window", "state": "minimized"})
        paused("janela minimizada")
        resumed("janela de volta", {"cmd": "window", "state": "visible"})
        app.cmd({"cmd": "window", "state": "hidden"})
        paused("janela oculta na barra de menus")
        resumed("janela visível", {"cmd": "window", "state": "visible"})
        report["cost"] = cost(app.status())
    return report


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bin", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--shots", type=Path, help="diretório para capturas da janela")
    args = parser.parse_args()
    binary = args.bin.resolve()
    root = Path(tempfile.mkdtemp(prefix="idlehub-279-"))
    result: dict[str, Any] = {"binary": str(binary), "passed": False}
    try:
        print("=== Cenário A: quatro sessões do mesmo jogo ===")
        result["scenario_a"] = scenario_a(binary, root, args.shots)
        print("  [OK] leituras por PID, comparação com footprint/top, alocação isolada, janela e barra, métricas na barra lateral, fechar aba")
        print("=== Cenário B: outro grupo, encerramento e troca de processo ===")
        result["scenario_b"] = scenario_b(binary, root, args.shots)
        print("  [OK] dois grupos, RAM — após encerrar, leitura segue o processo novo")
        print("=== Cenário C: amostragem só com leitura à vista ===")
        result["scenario_c"] = scenario_c(binary, root)
        print("  [OK] para fora de vista e volta com amostra imediata")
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
