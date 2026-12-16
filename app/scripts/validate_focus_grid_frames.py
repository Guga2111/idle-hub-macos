#!/usr/bin/env python3
"""Valida a moldura e os cabeçalhos dos quadros da Grade (#276) no binário real `idle-hub`.

Cada execução usa o mesmo isolamento da suíte #275 (`validate_sidebar_redesign.IdleHub`):
`--state-dir` e socket de controle temporários, serviços de Keychain exclusivos de teste,
`--skip-activation-for-testing` e o hub em `127.0.0.1:9` (inalcançável).

Cenário A — 1 a 4 sessões, misturando dois jogos (a Grade mostra todas):
  * barra lateral expandida, compacta e oculta, em 860×540 e 1240×780;
  * quadros, anéis de seleção e cabeçalhos dentro da área dos jogos e sem sobreposição;
    o cabeçalho termina onde a WebView começa e as peças dele não se cobrem;
  * cada cabeçalho identifica a conta, o jogo (nome e monograma) e a seleção (anel, ✓,
    valor acessível); ⌘N só nas contas do grupo atual e igual ao da barra lateral e do menu,
    inclusive com uma conta de outro jogo na Grade;
  * recolher a barra devolve a largura aos quadros;
  * as mesmas WebViews do começo ao fim: `webview_instance_id` e um marcador só em RAM JS.

Cenário B — Focar com 4 sessões, pelo ponteiro e pelo teclado:
  * clique real (NSEvent) no cabeçalho seleciona sem sair da Grade; duplo clique foca;
  * clique real no ⤢ foca;
  * os ⤢ entram na ordem de Tab depois da barra lateral, na ordem dos quadros; com o ⤢ em
    foco, Espaço foca a conta; ⌘N seguido de ⌘⌥1 também;
  * nada recria WebView.

Uso:
    python3 app/scripts/validate_focus_grid_frames.py \\
        --bin app/target/release/idle-hub --out /tmp/validation_276.json [--shots DIR]
"""

from __future__ import annotations

import argparse
import json
import secrets
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
from validate_sidebar_redesign import (  # noqa: E402
    EVOLVE,
    LONG_ACCOUNT,
    LONG_GAME,
    NARROW,
    TRIMPS,
    WIDE,
    Failure,
    IdleHub,
    account_name,
    check,
    check_shortcut_labels,
    instances,
    overlap,
)

SIDEBAR_MODES = ("expanded", "compact", "hidden")
EPS = 0.5


def inside(inner: dict[str, float], outer: dict[str, float]) -> bool:
    return (
        inner["x"] >= outer["x"] - EPS
        and inner["y"] >= outer["y"] - EPS
        and inner["x"] + inner["width"] <= outer["x"] + outer["width"] + EPS
        and inner["y"] + inner["height"] <= outer["y"] + outer["height"] + EPS
    )


def monogram(name: str) -> str:
    return "".join(c for c in name if c.isalnum())[:2].upper() or "?"


def group_of(st: dict[str, Any]) -> dict[str, dict[str, Any]]:
    return {acc["id"]: g for g in st["sidebar_groups"] for acc in g["accounts"]}


def wait_ready(app: IdleHub, account_id: str, url: str, timeout: float = 40.0) -> None:
    """Espera o jogo (não a página em branco inicial) terminar de carregar."""
    host = url.split("/")[2]
    script = "JSON.stringify({host: location.host, ready: document.readyState})"
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        res = app.raw({"cmd": "eval_js", "account_id": account_id, "script": script})
        val = res.get("data", {}).get("result") if res.get("ok") else None
        if isinstance(val, str):
            val = json.loads(val)
        if isinstance(val, dict) and val.get("host") == host and val.get("ready") == "complete":
            return
        time.sleep(0.4)
    raise Failure(f"página da conta {account_id} não carregou {url}")


def mark_ram(app: IdleHub, account_id: str) -> str:
    """Marcador só em RAM JS: some com qualquer recarga ou WebView nova."""
    nonce = secrets.token_hex(8)
    script = f"window.__ih276 = window.__ih276 || {json.dumps(nonce)}; window.__ih276"
    return app.cmd({"cmd": "eval_js", "account_id": account_id, "script": script})["result"]


def read_ram(app: IdleHub, account_id: str) -> str | None:
    script = "window.__ih276 || null"
    return app.cmd({"cmd": "eval_js", "account_id": account_id, "script": script})["result"]


def check_identity(app: IdleHub, base: dict[str, int], ram: dict[str, str], where: str) -> None:
    now = instances(app.status())
    for ident, inst in base.items():
        check(now.get(ident) == inst, f"{where}: WebView de {ident} trocou ({inst} → {now.get(ident)})")
    for ident, nonce in ram.items():
        check(read_ram(app, ident) == nonce, f"{where}: marcador em RAM de {ident} sumiu (recarregou)")


def wait_status(app: IdleHub, cond, where: str, timeout: float = 5.0) -> dict[str, Any]:
    deadline = time.monotonic() + timeout
    st = app.status()
    while not cond(st) and time.monotonic() < deadline:
        time.sleep(0.15)
        st = app.status()
    check(cond(st), f"{where}: estado esperado não chegou (modo {st['main_view_mode']}, seleção {st['selected_account_id']})")
    return st


def check_grid(st: dict[str, Any], expected_ids: list[str], where: str) -> dict[str, Any]:
    """Moldura, cabeçalhos, identificação e ausência de sobreposição na Grade."""
    check(st["main_view_mode"] == "grid", f"{where}: fora da Grade")
    tiles = st["grid_tiles"]
    check(sorted(t["account_id"] for t in tiles) == sorted(expected_ids), f"{where}: quadros {[t['account_id'] for t in tiles]} ≠ {expected_ids}")
    area = st["grid_area"]
    area_box = {"x": 0.0, "y": 0.0, "width": area["width"], "height": area["height"]}
    groups = group_of(st)
    shortcut_ids = st["sidebar"]["shortcut_account_ids"]
    selected = st["selected_account_id"]

    for i, t in enumerate(tiles):
        name = account_name(st, t["account_id"])
        label = f"{where}/quadro {i + 1} ({name})"
        check(not t["hidden"], f"{label}: oculto")
        tile, web, header, ring = t["tile_frame"], t["webview_frame"], t["header_frame"], t["ring_frame"]
        check(inside(tile, area_box), f"{label}: quadro fora da área dos jogos")
        check(inside(ring, area_box), f"{label}: anel fora da área dos jogos")
        check(web is not None and inside(web, tile), f"{label}: WebView fora do quadro")
        check(inside(header, tile), f"{label}: cabeçalho fora do quadro")
        check(abs(header["y"] - (web["y"] + web["height"])) <= EPS, f"{label}: cabeçalho não encosta na WebView")
        check(not overlap(header, web), f"{label}: cabeçalho cobre a WebView")
        check(header["height"] >= 26.0, f"{label}: cabeçalho com {header['height']} pt")

        parts = {k: v for k, v in t["header_parts"].items() if v is not None}
        local = {"x": 0.0, "y": 0.0, "width": header["width"], "height": header["height"]}
        for part, frame in parts.items():
            check(inside(frame, local), f"{label}: {part} fora do cabeçalho")
        drawn = [p for p in parts if p != "select"]
        for a_i, a in enumerate(drawn):
            for b in drawn[a_i + 1:]:
                check(not overlap(parts[a], parts[b]), f"{label}: {a} cobre {b}")
        check(not overlap(parts["select"], parts["focus"]), f"{label}: alvo do cabeçalho cobre o ⤢")
        check(parts["focus"]["width"] >= 28.0 - EPS, f"{label}: alvo do ⤢ com {parts['focus']['width']} pt")

        group = groups[t["account_id"]]
        check(t["name_text"] == name, f"{label}: nome {t['name_text']!r}")
        check(t["monogram_text"] == monogram(group["name"]), f"{label}: monograma {t['monogram_text']!r}")
        if t["game_text"] is not None:
            check(t["game_text"] == group["name"], f"{label}: jogo {t['game_text']!r}")
        is_sel = t["account_id"] == selected
        check(t["selected"] == is_sel, f"{label}: seleção divergente")
        check(t["ring_visible"] == is_sel, f"{label}: anel {'ausente' if is_sel else 'sobrando'}")
        check(("mark" in parts) == is_sel, f"{label}: ✓ {'ausente' if is_sel else 'sobrando'}")
        check(t["accessibility_label"] == f"Quadro {i + 1}: {name}", f"{label}: rótulo acessível {t['accessibility_label']!r}")
        check(t["accessibility_value"].endswith(", selecionado") == is_sel, f"{label}: valor acessível {t['accessibility_value']!r}")
        check(t["focus_accessibility_label"] == f"Focar {name}", f"{label}: ⤢ {t['focus_accessibility_label']!r}")
        want = f"⌘{shortcut_ids.index(t['account_id']) + 1}" if t["account_id"] in shortcut_ids else None
        check(t["shortcut_label"] == want, f"{label}: ⌘N {t['shortcut_label']!r}, esperado {want!r}")

    for a_i, a in enumerate(tiles):
        for b in tiles[a_i + 1:]:
            check(not overlap(a["tile_frame"], b["tile_frame"]), f"{where}: quadros {a['slot_index'] + 1} e {b['slot_index'] + 1} se sobrepõem")
            for x, y in ((a, b), (b, a)):
                if x["ring_visible"]:
                    check(not overlap(x["ring_frame"], y["tile_frame"]), f"{where}: anel do quadro {x['slot_index'] + 1} cobre o {y['slot_index'] + 1}")
    check_shortcut_labels(st, shortcut_ids, where)
    widths = sorted({round(t["tile_frame"]["width"]) for t in tiles})
    return {
        "tiles": len(tiles),
        "tile_widths": widths,
        "game_names_visible": sum(t["game_text"] is not None for t in tiles),
        "shortcut_labels": [t["shortcut_label"] for t in tiles],
    }


def screenshot(st: dict[str, Any], shots: Path | None, name: str) -> None:
    if shots is None or st.get("window_number") is None:
        return
    shots.mkdir(parents=True, exist_ok=True)
    time.sleep(1.2)
    subprocess.run(["screencapture", "-x", "-o", "-l", str(st["window_number"]), str(shots / f"{name}.png")], check=False)


# ---------------------------------------------------------------------------
# Cenário A: 1 a 4 sessões × barra lateral × tamanho da janela


def scenario_a(binary: Path, root: Path, shots: Path | None) -> dict[str, Any]:
    report: dict[str, Any] = {"layouts": {}}
    plan = [
        (EVOLVE, LONG_GAME, LONG_ACCOUNT),
        (TRIMPS, "Trimps", "Principal"),
        (EVOLVE, LONG_GAME, "Farm 2"),
        (TRIMPS, "Trimps", "Alt com nome longo de teste"),
    ]
    with IdleHub(binary, root / "a") as app:
        app.cmd({"cmd": "cancel_new_tab"})
        opened: list[str] = []
        base: dict[str, int] = {}
        ram: dict[str, str] = {}
        for count, (url, game, account) in enumerate(plan, start=1):
            ident = app.open(url, game, account)
            opened.append(ident)
            wait_ready(app, ident, url)
            ram[ident] = mark_ram(app, ident)
            base = instances(app.status())
            check(len(base) == count, f"{count} sessões: {len(base)} WebViews")
            app.cmd({"cmd": "set_view_mode", "mode": "grid"})
            for size in (NARROW, WIDE):
                app.resize(size)
                widths: dict[str, float] = {}
                for mode in SIDEBAR_MODES:
                    app.cmd({"cmd": "set_sidebar_mode", "mode": mode})
                    # Conta do outro jogo selecionada a cada passo: o ⌘N acompanha o grupo atual.
                    for target in (opened[0], opened[-1]):
                        app.cmd({"cmd": "select_account", "account_id": target})
                        where = f"{count} sessões/{size[0]}×{size[1]}/{mode}/sel {account_name(app.status(), target)}"
                        st = app.status()
                        summary = check_grid(st, opened, where)
                    widths[mode] = sum(t["tile_frame"]["width"] for t in st["grid_tiles"])
                    report["layouts"][f"{count}/{size[0]}x{size[1]}/{mode}"] = summary
                    if shots is not None and count in (2, 4):
                        screenshot(st, shots, f"grade-{count}-{mode}-{size[0]}")
                # Recolher a barra devolve a largura aos quadros.
                check(widths["compact"] > widths["expanded"] and widths["hidden"] > widths["compact"], f"{count} sessões/{size}: larguras {widths}")
                app.cmd({"cmd": "set_sidebar_mode", "mode": "expanded"})
            # Foco ↔ Grade sem recriar nada.
            app.cmd({"cmd": "set_view_mode", "mode": "focus"})
            app.cmd({"cmd": "set_view_mode", "mode": "grid"})
            check_identity(app, base, ram, f"{count} sessões")
        report["webviews"] = {account_name(app.status(), k): v for k, v in base.items()}
        report["ram_markers"] = len(ram)
    return report


# ---------------------------------------------------------------------------
# Cenário B: Focar pelo ponteiro e pelo teclado


def scenario_b(binary: Path, root: Path, shots: Path | None) -> dict[str, Any]:
    report: dict[str, Any] = {}
    with IdleHub(binary, root / "b") as app:
        app.cmd({"cmd": "cancel_new_tab"})
        urls = [EVOLVE, EVOLVE, TRIMPS, TRIMPS]
        ids = [app.open(EVOLVE, "Evolve Idle", n) for n in ("Main", "Farm")]
        ids += [app.open(TRIMPS, "Trimps", n) for n in ("Principal", "Alt")]
        ram = {}
        for ident, url in zip(ids, urls):
            wait_ready(app, ident, url)
            ram[ident] = mark_ram(app, ident)
        base = instances(app.status())
        for size, mode in ((WIDE, "expanded"), (NARROW, "compact")):
            where = f"{size[0]}×{size[1]}/{mode}"
            app.resize(size)
            app.cmd({"cmd": "set_sidebar_mode", "mode": mode})
            st = app.cmd({"cmd": "set_view_mode", "mode": "grid"})["status"]
            slots = [t["account_id"] for t in st["grid_tiles"]]
            check(len(slots) == 4, f"{where}: {len(slots)} quadros")

            # Ponteiro: clique seleciona sem sair da Grade; duplo clique foca.
            app.cmd({"cmd": "pointer_click", "control": "grid:2:select"})
            st = wait_status(app, lambda s: s["selected_account_id"] == slots[2], f"{where}: clique no cabeçalho 3")
            check(st["main_view_mode"] == "grid", f"{where}: clique simples saiu da Grade")
            check(st["first_responder"] == f"webview:{slots[2]}", f"{where}: teclado não foi para o jogo ({st['first_responder']})")
            check_grid(st, slots, f"{where}/após clique")
            app.cmd({"cmd": "pointer_click", "control": "grid:1:select", "click_count": 2})
            st = wait_status(app, lambda s: s["main_view_mode"] == "game" and s["selected_account_id"] == slots[1], f"{where}: duplo clique no cabeçalho 2")
            check(st["visible_webview_account_ids"] == [slots[1]], f"{where}: Foco mostra {st['visible_webview_account_ids']}")

            app.cmd({"cmd": "set_view_mode", "mode": "grid"})
            app.cmd({"cmd": "pointer_click", "control": "grid:3:focus"})
            wait_status(app, lambda s: s["main_view_mode"] == "game" and s["selected_account_id"] == slots[3], f"{where}: clique no ⤢ 4")

            # Teclado: ⤢ na ordem de Tab, Espaço com o ⤢ em foco e ⌘N + ⌘⌥1.
            st = app.cmd({"cmd": "set_view_mode", "mode": "grid"})["status"]
            chain = st["sidebar"]["key_view_chain"]
            focus_stops = [c for c in chain if c.startswith("grid:")]
            check(focus_stops == [f"grid:{i}:focus" for i in range(4)], f"{where}: ⤢ na ordem de Tab {focus_stops}")
            check(chain.index("grid:0:focus") > max(i for i, c in enumerate(chain) if not c.startswith("grid:")), f"{where}: ⤢ antes da barra lateral na ordem de Tab")
            check(not any(c.endswith(":select") and c.startswith("grid:") for c in chain), f"{where}: cabeçalho do quadro recebe foco")
            res = app.cmd({"cmd": "focus_control", "control": "grid:0:focus"})
            check(res["accepted"] and res["first_responder"] == "grid:0:focus", f"{where}: ⤢ 1 não recebeu foco: {res}")
            app.cmd({"cmd": "post_key", "key": " "})
            wait_status(app, lambda s: s["main_view_mode"] == "game" and s["selected_account_id"] == slots[0], f"{where}: Espaço no ⤢ 1")

            st = app.cmd({"cmd": "set_view_mode", "mode": "grid"})["status"]
            group_ids = st["sidebar"]["shortcut_account_ids"]
            app.cmd({"cmd": "post_key", "key": "2", "modifiers": ["command"]})
            st = wait_status(app, lambda s: s["selected_account_id"] == group_ids[1], f"{where}: ⌘2")
            check(st["main_view_mode"] == "grid", f"{where}: ⌘2 saiu da Grade")
            app.cmd({"cmd": "post_key", "key": "1", "modifiers": ["command", "option"]})
            wait_status(app, lambda s: s["main_view_mode"] == "game" and s["selected_account_id"] == group_ids[1], f"{where}: ⌘⌥1 após ⌘2")
            check_identity(app, base, ram, where)
            report[where] = "passou"
        app.resize(WIDE)
        app.cmd({"cmd": "set_sidebar_mode", "mode": "expanded"})
        st = app.cmd({"cmd": "set_view_mode", "mode": "grid"})["status"]
        screenshot(st, shots, "grade-4-misturada-1240")
    return report


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bin", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--shots", type=Path, help="diretório para capturas da janela")
    args = parser.parse_args()
    binary = args.bin.resolve()
    root = Path(tempfile.mkdtemp(prefix="idlehub-276-"))
    result: dict[str, Any] = {"binary": str(binary), "passed": False}
    try:
        print("=== Cenário A: 1 a 4 sessões × barra lateral × janela ===")
        result["scenario_a"] = scenario_a(binary, root, args.shots)
        print(f"  [OK] {len(result['scenario_a']['layouts'])} combinações sem sobreposição, identificação e WebViews preservadas")
        print("=== Cenário B: Focar pelo ponteiro e pelo teclado ===")
        result["scenario_b"] = scenario_b(binary, root, args.shots)
        print("  [OK] clique, duplo clique, ⤢, Tab/Espaço e ⌘N + ⌘⌥1")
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
