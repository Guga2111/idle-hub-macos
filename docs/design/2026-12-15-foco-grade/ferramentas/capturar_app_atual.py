#!/usr/bin/env python3
"""Captura a interface atual do Idle Hub (#272) com perfis de teste isolados.

Executa o binário real `idle-hub` com `--state-dir` temporário, serviços de Keychain
exclusivos de teste e servidor do hub inalcançável (`127.0.0.1:9`), abre contas reais de
Evolve Idle e Trimps pelo socket de controle e grava capturas PNG da janela em tamanhos
fixos (larga 1240x780 e estreita 860x540, o mínimo da janela).

Requer permissões de Gravação de Tela e Acessibilidade para o terminal (o redimensionamento
usa a API AX). Os helpers Swift `winid` e `ax` são compilados num diretório temporário.

Uso:
    python3 docs/design/2026-12-15-foco-grade/ferramentas/capturar_app_atual.py \
        --bin app/target/release/idle-hub \
        --out docs/design/2026-12-15-foco-grade/atual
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
WIDE = (1240, 780)
NARROW = (860, 540)

WINID_SWIFT = r"""
import CoreGraphics
import Foundation
let pid = Int32(CommandLine.arguments[1])!
let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
for w in list where (w[kCGWindowOwnerPID as String] as? Int32) == pid && (w[kCGWindowLayer as String] as? Int) == 0 {
  print(w[kCGWindowNumber as String]!)
}
"""

AX_SWIFT = r"""
import ApplicationServices
import Foundation
let a = CommandLine.arguments
let app = AXUIElementCreateApplication(Int32(a[1])!)
var value: CFTypeRef?
guard AXUIElementCopyAttributeValue(app, kAXWindowsAttribute as CFString, &value) == .success,
      let wins = value as? [AXUIElement], let win = wins.first else { exit(2) }
var p = CGPoint(x: Double(a[2])!, y: Double(a[3])!)
var s = CGSize(width: Double(a[4])!, height: Double(a[5])!)
_ = AXUIElementSetAttributeValue(win, kAXPositionAttribute as CFString, AXValueCreate(.cgPoint, &p)!)
_ = AXUIElementSetAttributeValue(win, kAXSizeAttribute as CFString, AXValueCreate(.cgSize, &s)!)
"""


def build_helpers(work: Path) -> tuple[Path, Path]:
    out = []
    for name, src in (("winid", WINID_SWIFT), ("ax", AX_SWIFT)):
        swift = work / f"{name}.swift"
        swift.write_text(src)
        exe = work / name
        subprocess.run(["swiftc", "-O", str(swift), "-o", str(exe)], check=True)
        out.append(exe)
    return out[0], out[1]


class App:
    def __init__(self, binary: Path, work: Path):
        self.state = Path(tempfile.mkdtemp(prefix="state-", dir=work))
        self.sock = self.state / "ctl.sock"
        self.proc = subprocess.Popen(
            [
                str(binary),
                "--state-dir", str(self.state),
                "--control-socket", str(self.sock),
                "--hub-url", "http://127.0.0.1:9",
                "--keychain-service", "com.idlehub.macos.redesign272-test",
                "--login-vault-service", "com.idlehub.macos.redesign272-test-login",
                "--skip-activation-for-testing",
                "--window-state", "visible",
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        deadline = time.monotonic() + 25
        while time.monotonic() < deadline:
            try:
                if self.cmd({"cmd": "status"}).get("ok"):
                    return
            except OSError:
                pass
            time.sleep(0.25)
        raise RuntimeError("socket de controle não respondeu")

    def cmd(self, payload: dict[str, Any]) -> dict[str, Any]:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
            s.settimeout(30)
            s.connect(str(self.sock))
            s.sendall((json.dumps(payload) + "\n").encode())
            buf = b""
            while b"\n" not in buf:
                chunk = s.recv(65536)
                if not chunk:
                    break
                buf += chunk
        return json.loads(buf.decode().strip())

    def ok(self, payload: dict[str, Any]) -> dict[str, Any]:
        res = self.cmd(payload)
        if not res.get("ok"):
            raise RuntimeError(f"{payload['cmd']} falhou: {res}")
        return res.get("data", res)

    def open(self, url: str, game: str, account: str) -> str:
        data = self.ok({"cmd": "submit_new_tab", "url": url, "game_name": game, "account_name": account})
        return data["account"]["id"]

    def close(self) -> None:
        try:
            self.cmd({"cmd": "trigger_shortcut", "key": "q", "modifiers": ["command"]})
            self.proc.wait(timeout=15)
        except Exception:
            self.proc.kill()
        shutil.rmtree(self.state, ignore_errors=True)


def capture(app: App, winid: Path, ax: Path, size: tuple[int, int], dest: Path, settle: float = 1.5) -> None:
    subprocess.run([str(ax), str(app.proc.pid), "80", "60", str(size[0]), str(size[1])], check=True)
    time.sleep(settle)
    wid = subprocess.run([str(winid), str(app.proc.pid)], capture_output=True, text=True, check=True).stdout.split()[0]
    subprocess.run(["screencapture", "-x", "-o", f"-l{wid}", str(dest)], check=True)
    print(f"  [OK] {dest.name} ({size[0]}x{size[1]})")


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--bin", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--load-secs", type=float, default=8.0)
    args = ap.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="idlehub-272-"))
    winid, ax = build_helpers(work)

    app = App(args.bin.resolve(), work)
    try:
        app.ok({"cmd": "cancel_new_tab"})
        capture(app, winid, ax, WIDE, args.out / "01-vazio-larga.png")
        capture(app, winid, ax, NARROW, args.out / "02-vazio-estreita.png")

        long_game = "Evolve Idle — Universo de teste com nome longo"
        evolve = [
            app.open(EVOLVE, long_game, "Conta principal com nome bem longo para truncar"),
            app.open(EVOLVE, long_game, "Farm 2"),
            app.open(EVOLVE, long_game, "Farm 3 — reserva"),
            app.open(EVOLVE, long_game, "Farm 4"),
        ]
        app.ok({"cmd": "select_account", "account_id": evolve[0]})
        app.ok({"cmd": "set_view_mode", "mode": "focus"})
        time.sleep(args.load_secs)
        capture(app, winid, ax, WIDE, args.out / "03-foco-4-contas-larga.png")
        capture(app, winid, ax, NARROW, args.out / "04-foco-4-contas-estreita.png")

        app.ok({"cmd": "set_view_mode", "mode": "grid"})
        capture(app, winid, ax, WIDE, args.out / "05-grade-4-larga.png", settle=3.0)
        capture(app, winid, ax, NARROW, args.out / "06-grade-4-estreita.png", settle=3.0)

        trimps = [app.open(TRIMPS, "Trimps", "Principal"), app.open(TRIMPS, "Trimps", "Alt com nome longo")]
        app.ok({"cmd": "select_account", "account_id": trimps[0]})
        app.ok({"cmd": "set_view_mode", "mode": "grid"})
        time.sleep(args.load_secs)
        capture(app, winid, ax, WIDE, args.out / "07-grade-2-larga.png", settle=3.0)
        capture(app, winid, ax, NARROW, args.out / "08-grade-2-estreita.png", settle=3.0)
    finally:
        app.close()
        shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main()
