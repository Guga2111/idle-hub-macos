#!/usr/bin/env python3
"""Capturas de antes/depois das telas (Catálogo, Nova aba, cofre, Histórico, vínculo e painel
lateral) com o binário real `idle-hub`.

Estado isolado, como nas suítes de `app/scripts/`: `--state-dir` temporário, serviços de
Keychain só de teste, hub local (catálogo servido de `server/assets/catalog.json`, sem rede) ou
inalcançável, e `--no-activate-for-testing`: a janela aparece sem ativar o app nem tirar o foco
de quem usa o Mac. A captura é `screencapture -l <janela>`, que não traz a janela para a frente.

O tema escuro é o do sistema. O claro é forçado só no app com `NSRequiresAquaSystemAppearance`
no domínio `com.idlehub.macos`, apagado ao fim; o script recusa se o domínio já existir.

A página do canal da Twitch é um GET público (twitch.tv/alanzoka), sem login; os perfis
WebKit criados pela captura são apagados no fim.

Uso:
    python3 docs/design/2026-12-17-telas-painel/ferramentas/capturar.py \\
        --bin app/target/release/idle-hub --out docs/design/2026-12-17-telas-painel/depois
"""

from __future__ import annotations

import argparse
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[4]
sys.path.insert(0, str(ROOT / "app" / "scripts"))
from validate_accessibility_continuity import APP_DEFAULTS_DOMAIN, app_domain_exists  # noqa: E402
from validate_catalog import CatalogService, remove_validation_stores  # noqa: E402
from validate_focus_grid_frames import wait_ready  # noqa: E402
from validate_sidebar_redesign import EVOLVE, TRIMPS, WIDE, IdleHub, check  # noqa: E402
from validate_tab_memory import front  # noqa: E402

KEYCHAIN = "com.idlehub.macos.telas-painel-test"
TWITCH = "https://www.twitch.tv/alanzoka"
# Janela larga o bastante para o painel na largura padrão (920 pt) com a barra compacta.
PANEL_WINDOW = (1440, 860)


class Hub(IdleHub):
    """`IdleHub` das suítes com hub e vínculo configuráveis."""

    def __init__(self, binary: Path, state_dir: Path, hub_url: str, activation: bool = False):
        super().__init__(binary, state_dir, KEYCHAIN)
        self.hub_url = hub_url
        self.activation = activation

    def start(self) -> subprocess.Popen[str]:
        args = [
            str(self.binary),
            "--state-dir", str(self.state_dir),
            "--control-socket", str(self.sock),
            "--hub-url", self.hub_url,
            "--keychain-service", self.keychain_service,
            "--login-vault-service", self.keychain_service + "-login",
            "--no-activate-for-testing",
            "--scheduling-policy", "none",
            "--window-state", "visible",
            "--capture-browser-url-for-testing",
            # Nome fixo no vínculo: a captura não mostra o nome real deste Mac.
            "--device-name", "Mac de teste",
        ]
        if not self.activation:
            args.append("--skip-activation-for-testing")
        self.proc = subprocess.Popen(args, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
        return self.proc


def shot(app: Hub, out: Path, name: str, taken: list[str], settle: float = 1.2) -> None:
    front(app)
    time.sleep(settle)
    out.mkdir(parents=True, exist_ok=True)
    for _ in range(10):
        number = app.status()["window_number"]
        done = subprocess.run(["screencapture", "-x", "-o", "-l", str(number), str(out / f"{name}.png")], capture_output=True, text=True)
        if done.returncode == 0:
            taken.append(f"{name}.png")
            return
        time.sleep(0.5)
    raise RuntimeError(f"screencapture falhou em {name}: {done.stderr.strip()} (janela {number})")


def capture(binary: Path, root: Path, out: Path, theme: str, stores: set[str]) -> list[str]:
    taken: list[str] = []
    # Vínculo do Mac (primeiro uso): sem `--skip-activation-for-testing`, hub inalcançável.
    with Hub(binary, root / "vinculo", "http://127.0.0.1:9", activation=True) as app:
        app.resize(WIDE)
        shot(app, out, f"{theme}-vinculo", taken)

    service = CatalogService()
    try:
        with Hub(binary, root / "telas", service.url) as app:
            app.resize(WIDE)
            # Nova aba vazia e com o aviso de erro (URL sem HTTPS).
            app.cmd({"cmd": "open_new_tab_panel"})
            shot(app, out, f"{theme}-nova-aba", taken)
            app.raw({"cmd": "submit_new_tab", "url": "http://exemplo.com/"})
            shot(app, out, f"{theme}-nova-aba-erro", taken)
            app.raw({"cmd": "cancel_new_tab"})
            # Histórico sem contas (estados vazios).
            app.cmd({"cmd": "open_history_panel"})
            shot(app, out, f"{theme}-historico-vazio", taken)
            app.cmd({"cmd": "close_history_panel"})

            evolve = app.open(EVOLVE, "Evolve Idle", "Principal")
            trimps = app.open(TRIMPS, "Trimps", "Farm 2")
            for ident, url in ((evolve, EVOLVE), (trimps, TRIMPS)):
                wait_ready(app, ident, url)
                stores.add(next(a["data_store_uuid"] for g in app.status()["sidebar_groups"] for a in g["accounts"] if a["id"] == ident))

            app.cmd({"cmd": "open_catalog_panel"})
            deadline = time.monotonic() + 15
            while time.monotonic() < deadline and not app.status()["catalog"].get("games"):
                time.sleep(0.3)
            shot(app, out, f"{theme}-catalogo", taken)
            service.fail_with_503 = True
            app.cmd({"cmd": "refresh_catalog"})
            time.sleep(2.0)
            shot(app, out, f"{theme}-catalogo-indisponivel", taken)
            app.cmd({"cmd": "close_catalog_panel"})

            app.cmd({"cmd": "open_history_panel"})
            shot(app, out, f"{theme}-historico", taken)
            app.cmd({"cmd": "close_history_panel"})

            app.cmd({"cmd": "open_login_panel", "account_id": evolve})
            shot(app, out, f"{theme}-cofre", taken)
            app.cmd({"cmd": "close_login_panel"})

            # Painel lateral: vazio na janela padrão; página do canal na largura padrão.
            app.cmd({"cmd": "open_live_panel"})
            shot(app, out, f"{theme}-painel-vazio", taken)
            app.cmd({"cmd": "set_sidebar_mode", "mode": "compact"})
            app.resize(PANEL_WINDOW)
            reply = app.cmd({"cmd": "open_live_channel_page", "url": TWITCH})
            stores.add(reply["status"]["live_panel"]["data_store_uuid"])
            shot(app, out, f"{theme}-painel-canal", taken, settle=12.0)
            app.cmd({"cmd": "set_sidebar_mode", "mode": "expanded"})
    finally:
        service.stop()
    return taken


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bin", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--only-dark", action="store_true", help="não força o tema claro")
    args = parser.parse_args()
    binary = args.bin.resolve()
    system = subprocess.run(["defaults", "read", "-g", "AppleInterfaceStyle"], capture_output=True, text=True).stdout.strip()
    check(system == "Dark", "rode com o sistema em Dark Aqua: o tema claro é forçado só no app")
    check(not app_domain_exists(), f"o domínio {APP_DEFAULTS_DOMAIN} já existe neste Mac; nada foi capturado")
    stores: set[str] = set()
    try:
        with tempfile.TemporaryDirectory(prefix="ihtp-") as tmp:
            root = Path(tmp)
            print(capture(binary, root / "escuro", args.out, "escuro", stores))
            if not args.only_dark:
                subprocess.run(["defaults", "write", APP_DEFAULTS_DOMAIN, "NSRequiresAquaSystemAppearance", "-bool", "YES"], check=True)
                try:
                    print(capture(binary, root / "claro", args.out, "claro", stores))
                finally:
                    subprocess.run(["defaults", "delete", APP_DEFAULTS_DOMAIN], capture_output=True)
            check(not app_domain_exists(), f"domínio {APP_DEFAULTS_DOMAIN} não foi apagado")
    finally:
        print("perfis WebKit apagados:", remove_validation_stores(stores))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
