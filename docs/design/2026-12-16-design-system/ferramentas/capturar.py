#!/usr/bin/env python3
"""Capturas de antes/depois do design system com o binário real `idle-hub`.

Reaproveita os auxiliares das suítes de `app/scripts/`: `--state-dir` e socket temporários,
serviços de Keychain só de teste, `--skip-activation-for-testing` e o hub em `127.0.0.1:9`
(inalcançável). Nada do estado real do app é lido ou gravado.

Perfis: Evolve com nome longo (3 contas, uma encerrada) e Trimps (1 conta). Para cada tema,
captura Foco e Grade, janela larga (1240 × 780) e estreita (860 × 540), barra lateral
expandida e compacta.

O tema do sistema dá uma das aparências. A outra (Aqua, quando o sistema está em Dark Aqua)
é forçada só no app com `NSRequiresAquaSystemAppearance` no domínio `com.idlehub.macos`,
apagada ao fim; o script recusa se o domínio já existir. A aparência global não muda.

Uso:
    python3 docs/design/2026-12-16-design-system/ferramentas/capturar.py \\
        --bin app/target/release/idle-hub --out docs/design/2026-12-16-design-system/depois
"""

from __future__ import annotations

import argparse
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]
sys.path.insert(0, str(ROOT / "app" / "scripts"))
from validate_accessibility_continuity import APP_DEFAULTS_DOMAIN, app_domain_exists  # noqa: E402
from validate_focus_grid_frames import screenshot, wait_ready  # noqa: E402
from validate_sidebar_redesign import (  # noqa: E402
    EVOLVE, LONG_ACCOUNT, LONG_GAME, NARROW, TRIMPS, WIDE, IdleHub, check,
)
from validate_tab_memory import front  # noqa: E402

PLAN = [
    ("foco-expandida-larga", "focus", "expanded", WIDE),
    ("foco-compacta-larga", "focus", "compact", WIDE),
    ("grade-expandida-larga", "grid", "expanded", WIDE),
    ("foco-expandida-estreita", "focus", "expanded", NARROW),
    ("grade-compacta-estreita", "grid", "compact", NARROW),
]


def capture(binary: Path, root: Path, out: Path, theme: str) -> list[str]:
    taken = []
    with IdleHub(binary, root, "com.idlehub.macos.design-system-test") as app:
        main = app.open(EVOLVE, LONG_GAME, LONG_ACCOUNT)
        farm = app.open(EVOLVE, LONG_GAME, "Farm 2")
        spare = app.open(EVOLVE, LONG_GAME, "Farm 3 — reserva")
        trimps = app.open(TRIMPS, "Trimps", "Principal")
        for ident, url in ((main, EVOLVE), (farm, EVOLVE), (spare, EVOLVE), (trimps, TRIMPS)):
            wait_ready(app, ident, url)
        app.cmd({"cmd": "close_session", "account_id": spare})
        app.cmd({"cmd": "select_account", "account_id": farm})
        time.sleep(6.0)
        for name, view, sidebar, size in PLAN:
            app.cmd({"cmd": "set_view_mode", "mode": view})
            app.cmd({"cmd": "set_sidebar_mode", "mode": sidebar})
            app.resize(size)
            front(app)
            screenshot(app.status(), out, f"{theme}-{name}")
            taken.append(f"{theme}-{name}.png")
        app.cmd({"cmd": "set_sidebar_mode", "mode": "expanded"})
    return taken


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bin", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    binary = args.bin.resolve()
    system = subprocess.run(["defaults", "read", "-g", "AppleInterfaceStyle"], capture_output=True, text=True).stdout.strip()
    check(system == "Dark", "rode com o sistema em Dark Aqua: o tema claro é forçado só no app")
    check(not app_domain_exists(), f"o domínio {APP_DEFAULTS_DOMAIN} já existe neste Mac; nada foi capturado")
    with tempfile.TemporaryDirectory(prefix="ihds-") as tmp:
        root = Path(tmp)
        print(capture(binary, root / "escuro", args.out, "escuro"))
        subprocess.run(["defaults", "write", APP_DEFAULTS_DOMAIN, "NSRequiresAquaSystemAppearance", "-bool", "YES"], check=True)
        try:
            print(capture(binary, root / "claro", args.out, "claro"))
        finally:
            subprocess.run(["defaults", "delete", APP_DEFAULTS_DOMAIN], capture_output=True)
        check(not app_domain_exists(), f"domínio {APP_DEFAULTS_DOMAIN} não foi apagado")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
