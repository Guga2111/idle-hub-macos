#!/usr/bin/env python3
"""Suite reproduzível de validação para o protótipo WebKit do Idle Hub (#260).

Executa três blocos de medição sobre o binário Rust + AppKit + WebKit:
1. `isolation`: prova isolamento de cookies (HttpOnly + JS), localStorage e IndexedDB
   na mesma origem entre 4 perfis persistentes após alternar vistas e reiniciar o app.
2. `matrix`: mede CPU %, memória física (phys_footprint do app + processos WebKit
   associados), Energy Impact (`top` POWER) e idle wakeups para 0, 1 e 4 sessões nos
   estados visível/em foco, minimizado e sem janela (barra de menus), além de comparar
   políticas de agendamento (`none`, `throttle`, `suspend`) e carga `canvas`.
3. `real-game`: abre um jogo idle real via HTTPS (ex.: Evolve Idle / Trimps) em 1 e 4
   perfis isolados, valida persistência independente de save após reiniciar e mede
   consumo nos estados visível, minimizado e sem janela.
"""

from __future__ import annotations

import argparse
import ctypes
import json
import os
import re
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Any


LIB_SYSTEM = ctypes.CDLL("/usr/lib/libSystem.B.dylib")


class MachTimebaseInfo(ctypes.Structure):
    _fields_ = [("numer", ctypes.c_uint32), ("denom", ctypes.c_uint32)]


class RUsageInfoV4(ctypes.Structure):
    _fields_ = [
        ("ri_uuid", ctypes.c_uint8 * 16),
        ("ri_user_time", ctypes.c_uint64),
        ("ri_system_time", ctypes.c_uint64),
        ("ri_pkg_idle_wkups", ctypes.c_uint64),
        ("ri_interrupt_wkups", ctypes.c_uint64),
        ("ri_pageins", ctypes.c_uint64),
        ("ri_wired_size", ctypes.c_uint64),
        ("ri_resident_size", ctypes.c_uint64),
        ("ri_phys_footprint", ctypes.c_uint64),
        ("ri_proc_start_abstime", ctypes.c_uint64),
        ("ri_proc_exit_abstime", ctypes.c_uint64),
        ("ri_child_user_time", ctypes.c_uint64),
        ("ri_child_system_time", ctypes.c_uint64),
        ("ri_child_pkg_idle_wkups", ctypes.c_uint64),
        ("ri_child_interrupt_wkups", ctypes.c_uint64),
        ("ri_child_pageins", ctypes.c_uint64),
        ("ri_child_elapsed_abstime", ctypes.c_uint64),
        ("ri_diskio_bytesread", ctypes.c_uint64),
        ("ri_diskio_byteswritten", ctypes.c_uint64),
        ("ri_cpu_time_qos_default", ctypes.c_uint64),
        ("ri_cpu_time_qos_maintenance", ctypes.c_uint64),
        ("ri_cpu_time_qos_background", ctypes.c_uint64),
        ("ri_cpu_time_qos_utility", ctypes.c_uint64),
        ("ri_cpu_time_qos_legacy", ctypes.c_uint64),
        ("ri_cpu_time_qos_user_initiated", ctypes.c_uint64),
        ("ri_cpu_time_qos_user_interactive", ctypes.c_uint64),
        ("ri_billed_system_time", ctypes.c_uint64),
        ("ri_serviced_system_time", ctypes.c_uint64),
        ("ri_logical_writes", ctypes.c_uint64),
        ("ri_lifetime_max_phys_footprint", ctypes.c_uint64),
        ("ri_instructions", ctypes.c_uint64),
        ("ri_cycles", ctypes.c_uint64),
        ("ri_billed_energy", ctypes.c_uint64),
        ("ri_serviced_energy", ctypes.c_uint64),
        ("ri_interval_max_phys_footprint", ctypes.c_uint64),
        ("ri_runnable_time", ctypes.c_uint64),
    ]


_TIMEBASE = MachTimebaseInfo()
LIB_SYSTEM.mach_timebase_info(ctypes.byref(_TIMEBASE))
TICKS_TO_SECS = (_TIMEBASE.numer / _TIMEBASE.denom) / 1e9


@dataclass
class ProcSnapshot:
    pid: int
    role: str
    cpu_secs: float
    phys_footprint_mb: float
    rss_mb: float
    idle_wakeups: int
    interrupt_wakeups: int
    billed_energy: int


def read_rusage(pid: int, role: str) -> ProcSnapshot | None:
    info = RUsageInfoV4()
    rc = LIB_SYSTEM.proc_pid_rusage(int(pid), 4, ctypes.byref(info))
    if rc != 0:
        return None
    cpu_secs = (info.ri_user_time + info.ri_system_time) * TICKS_TO_SECS
    return ProcSnapshot(
        pid=pid,
        role=role,
        cpu_secs=cpu_secs,
        phys_footprint_mb=info.ri_phys_footprint / (1024 * 1024),
        rss_mb=info.ri_resident_size / (1024 * 1024),
        idle_wakeups=int(info.ri_pkg_idle_wkups),
        interrupt_wakeups=int(info.ri_interrupt_wkups),
        billed_energy=int(info.ri_billed_energy),
    )


def list_webkit_processes() -> dict[int, str]:
    """Lista processos com.apple.WebKit.* ativos no usuário atual."""
    proc = subprocess.run(
        ["ps", "-axo", "pid=,comm="],
        capture_output=True,
        text=True,
        check=False,
    )
    found: dict[int, str] = {}
    for line in proc.stdout.splitlines():
        parts = line.strip().split(None, 1)
        if len(parts) != 2:
            continue
        pid_s, comm = parts
        if "com.apple.WebKit." not in comm:
            continue
        try:
            pid = int(pid_s)
        except ValueError:
            continue
        if "WebContent" in comm:
            role = "WebContent"
        elif "Networking" in comm:
            role = "Networking"
        elif "GPU" in comm:
            role = "GPU"
        else:
            role = os.path.basename(comm)
        found[pid] = role
    return found


def send_control(sock_path: Path, payload: dict[str, Any], timeout: float = 12.0) -> dict[str, Any]:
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


def wait_for_control(sock_path: Path, timeout: float = 20.0) -> dict[str, Any]:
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


def sample_top_power(pids: list[int], duration_secs: int) -> dict[int, dict[str, float]]:
    """Coleta POWER (Energy Impact), %CPU e IDLEW/s via `top -l` sem root."""
    if not pids:
        return {}
    samples = max(duration_secs + 1, 3)
    cmd = [
        "/usr/bin/top",
        "-l",
        str(samples),
        "-s",
        "1",
        "-stats",
        "pid,command,cpu,mem,power,idlew",
    ]
    for pid in pids:
        cmd.extend(["-pid", str(pid)])

    proc = subprocess.run(cmd, capture_output=True, text=True, check=False)
    blocks = proc.stdout.split("Processes:")
    # Descarta o cabeçalho vazio e a primeira amostra (baseline cumulativa do top)
    per_pid: dict[int, dict[str, list[float]]] = {
        pid: {"cpu": [], "power": []} for pid in pids
    }
    row_re = re.compile(r"^\s*(\d+)\s+(.+?)\s+(\d+(?:\.\d+)?)\s+(\S+)\s+(\d+(?:\.\d+)?)\s+(\d+)")
    for block in blocks[2:]:
        in_table = False
        for line in block.splitlines():
            if line.strip().startswith("PID"):
                in_table = True
                continue
            if not in_table:
                continue
            match = row_re.match(line)
            if not match:
                continue
            pid = int(match.group(1))
            if pid not in per_pid:
                continue
            cpu_val = float(match.group(3))
            power_val = float(match.group(5))
            per_pid[pid]["cpu"].append(cpu_val)
            per_pid[pid]["power"].append(power_val)

    summary: dict[int, dict[str, float]] = {}
    for pid, vals in per_pid.items():
        cpus = vals["cpu"]
        powers = vals["power"]
        summary[pid] = {
            "top_cpu_avg": round(sum(cpus) / len(cpus), 3) if cpus else 0.0,
            "top_power_avg": round(sum(powers) / len(powers), 3) if powers else 0.0,
            "top_power_max": round(max(powers), 3) if powers else 0.0,
            "samples": len(powers),
        }
    return summary


class PrototypeProcess:
    def __init__(self, binary: Path, args: list[str], sock_path: Path):
        self.binary = binary
        self.args = args
        self.sock_path = sock_path
        self.baseline_webkit_pids: dict[int, str] = {}
        self.proc: subprocess.Popen[str] | None = None

    def __enter__(self) -> "PrototypeProcess":
        if self.sock_path.exists():
            self.sock_path.unlink()
        self.baseline_webkit_pids = list_webkit_processes()
        cmd = [str(self.binary), "--control-socket", str(self.sock_path), *self.args]
        self.proc = subprocess.Popen(
            cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        wait_for_control(self.sock_path, timeout=25.0)
        return self

    @property
    def pid(self) -> int:
        assert self.proc is not None
        return self.proc.pid

    def status(self) -> dict[str, Any]:
        resp = send_control(self.sock_path, {"cmd": "status"})
        if not resp.get("ok"):
            raise RuntimeError(f"Erro em status: {resp}")
        return resp["data"]

    def cmd(self, payload: dict[str, Any]) -> dict[str, Any]:
        resp = send_control(self.sock_path, payload)
        if not resp.get("ok"):
            raise RuntimeError(f"Erro em {payload}: {resp}")
        return resp["data"]

    def associated_processes(self, status_data: dict[str, Any] | None = None) -> dict[int, str]:
        """Retorna {pid: role} para o app e todos os processos WebKit associados a ele."""
        if status_data is None:
            status_data = self.status()

        associated: dict[int, str] = {self.pid: "App"}
        # 1. PIDs WebContent reportados diretamente pelas WKWebViews via _webProcessIdentifier
        for sess in status_data.get("sessions", []):
            wpid = int(sess.get("web_content_pid", 0) or 0)
            if wpid > 0:
                associated[wpid] = "WebContent"

        # 2. Processos WebKit recém-criados após o início deste app (Networking, GPU, WebContent extra)
        current_webkit = list_webkit_processes()
        for pid, role in current_webkit.items():
            if pid not in self.baseline_webkit_pids:
                associated.setdefault(pid, role)

        return associated

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        if self.proc is not None and self.proc.poll() is None:
            try:
                send_control(self.sock_path, {"cmd": "quit"}, timeout=3.0)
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
        # Aguarda processos WebKit encerrarem completamente antes do próximo cenário
        time.sleep(1.5)


def measure_window_state(
    app: PrototypeProcess,
    state: str,
    settle_secs: float = 6.0,
    sample_secs: int = 12,
    collect_probe_ticks: bool = True,
) -> dict[str, Any]:
    app.cmd({"cmd": "window", "state": state})
    time.sleep(settle_secs)

    status_start = app.status()
    pids_map = app.associated_processes(status_start)

    before_rusage: dict[int, ProcSnapshot] = {}
    for pid, role in pids_map.items():
        snap = read_rusage(pid, role)
        if snap is not None:
            before_rusage[pid] = snap

    t0 = time.monotonic()
    top_stats = sample_top_power(sorted(pids_map.keys()), duration_secs=sample_secs)
    elapsed = time.monotonic() - t0

    status_end = app.status()
    after_pids_map = app.associated_processes(status_end)
    pids_map.update(after_pids_map)

    after_rusage: dict[int, ProcSnapshot] = {}
    for pid, role in pids_map.items():
        snap = read_rusage(pid, role)
        if snap is not None:
            after_rusage[pid] = snap

    proc_rows: list[dict[str, Any]] = []
    app_cpu = 0.0
    app_mem_mb = 0.0
    app_power = 0.0
    app_idlew_s = 0.0

    wk_cpu = 0.0
    wk_mem_mb = 0.0
    wk_power = 0.0
    wk_idlew_s = 0.0
    wk_counts: dict[str, int] = {}

    for pid, role in sorted(pids_map.items()):
        after = after_rusage.get(pid)
        if after is None:
            continue
        before = before_rusage.get(pid)
        if before is not None and elapsed > 0:
            cpu_pct = max(0.0, (after.cpu_secs - before.cpu_secs) / elapsed * 100.0)
            idlew_s = max(0.0, (after.idle_wakeups - before.idle_wakeups) / elapsed)
            intw_s = max(0.0, (after.interrupt_wakeups - before.interrupt_wakeups) / elapsed)
        else:
            cpu_pct = top_stats.get(pid, {}).get("top_cpu_avg", 0.0)
            idlew_s = 0.0
            intw_s = 0.0

        tstat = top_stats.get(pid, {})
        power_avg = float(tstat.get("top_power_avg", 0.0))

        proc_rows.append(
            {
                "pid": pid,
                "role": role,
                "cpu_pct_rusage": round(cpu_pct, 3),
                "cpu_pct_top": tstat.get("top_cpu_avg", 0.0),
                "phys_footprint_mb": round(after.phys_footprint_mb, 2),
                "rss_mb": round(after.rss_mb, 2),
                "power_avg": round(power_avg, 3),
                "power_max": tstat.get("top_power_max", 0.0),
                "idle_wakeups_per_sec": round(idlew_s, 2),
                "interrupt_wakeups_per_sec": round(intw_s, 2),
            }
        )

        if role == "App":
            app_cpu += cpu_pct
            app_mem_mb += after.phys_footprint_mb
            app_power += power_avg
            app_idlew_s += idlew_s
        else:
            wk_cpu += cpu_pct
            wk_mem_mb += after.phys_footprint_mb
            wk_power += power_avg
            wk_idlew_s += idlew_s
            wk_counts[role] = wk_counts.get(role, 0) + 1

    # Calcula avanço real dos timers JS durante a janela de medição
    js_progress: dict[str, Any] = {}
    if collect_probe_ticks:
        s0 = status_start.get("telemetry", {}).get("sessions", {})
        s1 = status_end.get("telemetry", {}).get("sessions", {})
        for slot_id, end_t in s1.items():
            start_t = s0.get(slot_id, {})
            d_interval = int(end_t.get("interval_ticks", 0)) - int(start_t.get("interval_ticks", 0))
            d_worker = int(end_t.get("worker_ticks", 0)) - int(start_t.get("worker_ticks", 0))
            d_raf = int(end_t.get("raf_ticks", 0)) - int(start_t.get("raf_ticks", 0))
            js_progress[slot_id] = {
                "delta_interval_ticks": d_interval,
                "interval_hz": round(d_interval / elapsed, 3) if elapsed > 0 else 0.0,
                "delta_worker_ticks": d_worker,
                "worker_hz": round(d_worker / elapsed, 3) if elapsed > 0 else 0.0,
                "delta_raf_ticks": d_raf,
                "raf_fps": round(d_raf / elapsed, 2) if elapsed > 0 else 0.0,
                "recent_interval_ms": round(float(end_t.get("recent_interval_ms", 0.0)), 1),
                "recent_worker_ms": round(float(end_t.get("recent_worker_ms", 0.0)), 1),
                "visibility_state": end_t.get("visibility_state"),
                "document_hidden": end_t.get("document_hidden"),
            }

    return {
        "window_state": state,
        "elapsed_secs": round(elapsed, 2),
        "app": {
            "cpu_pct": round(app_cpu, 2),
            "phys_footprint_mb": round(app_mem_mb, 2),
            "power_avg": round(app_power, 2),
            "idle_wakeups_per_sec": round(app_idlew_s, 2),
        },
        "webkit": {
            "process_counts": wk_counts,
            "cpu_pct": round(wk_cpu, 2),
            "phys_footprint_mb": round(wk_mem_mb, 2),
            "power_avg": round(wk_power, 2),
            "idle_wakeups_per_sec": round(wk_idlew_s, 2),
        },
        "total": {
            "cpu_pct": round(app_cpu + wk_cpu, 2),
            "phys_footprint_mb": round(app_mem_mb + wk_mem_mb, 2),
            "power_avg": round(app_power + wk_power, 2),
            "idle_wakeups_per_sec": round(app_idlew_s + wk_idlew_s, 2),
        },
        "processes": proc_rows,
        "js_progress": js_progress,
    }


def wait_for_probe_isolation(app: PrototypeProcess, expected_slots: int, timeout: float = 25.0) -> dict[str, Any]:
    deadline = time.monotonic() + timeout
    last_status: dict[str, Any] = {}
    while time.monotonic() < deadline:
        last_status = app.status()
        telem = last_status.get("telemetry", {})
        sessions = telem.get("sessions", {})
        iso = telem.get("isolation", {})
        if len(sessions) == expected_slots and iso.get("passed") and all(
            s.get("beacon_count", 0) >= 2 for s in sessions.values()
        ):
            return last_status
        time.sleep(0.5)
    return last_status


def run_isolation_suite(binary: Path, port: int) -> dict[str, Any]:
    print("\n=== [SUITE 1] Validação de isolamento de 4 perfis na mesma origem ===")
    state_dir = Path(tempfile.mkdtemp(prefix="idle-hub-iso-"))
    sock_path = Path(f"/tmp/ih-iso-{os.getpid()}.sock")

    try:
        # Run 1: Seed 4 profiles on same origin, then switch across all views
        print("-> Execução 1 (seed=1): abrindo 4 perfis persistentes na mesma origem...")
        with PrototypeProcess(
            binary,
            [
                "--sessions",
                "4",
                "--port",
                str(port),
                "--state-dir",
                str(state_dir),
                "--window-state",
                "visible",
            ],
            sock_path,
        ) as app1:
            seed_status = wait_for_probe_isolation(app1, expected_slots=4, timeout=25.0)
            boot1 = seed_status["telemetry"]["boot_id"]
            print(
                f"   boot1={boot1} isolation_passed={seed_status['telemetry']['isolation']['passed']}"
            )

            # Alterna por todas as 4 vistas + grade 2x2 + volta para conta-1
            switch_log: list[dict[str, Any]] = []
            for action in [
                {"cmd": "switch", "slot": 1},
                {"cmd": "switch", "slot": 2},
                {"cmd": "switch", "slot": 3},
                {"cmd": "grid"},
                {"cmd": "switch", "slot": 0},
            ]:
                app1.cmd(action)
                time.sleep(2.2)
                st = app1.status()
                switch_log.append(
                    {
                        "action": action,
                        "isolation_passed": st["telemetry"]["isolation"]["passed"],
                        "errors": st["telemetry"]["isolation"]["errors"],
                    }
                )
            after_switch_status = app1.status()
            print(
                f"   Após alternar vistas: isolation_passed={after_switch_status['telemetry']['isolation']['passed']}"
            )

        # Inspeciona diretórios persistidos pelo WebKit no disco
        webkit_dir = Path.home() / "Library" / "WebKit" / "com.idlehub.webkit-probe"
        persisted_profiles = json.loads((state_dir / "profiles.json").read_text())
        expected_uuids = [p["data_store_uuid"].upper() for p in persisted_profiles["profiles"]]
        webkit_dirs_found = []
        if webkit_dir.exists():
            for p in webkit_dir.rglob("*"):
                if p.is_dir() and p.name.upper() in expected_uuids:
                    webkit_dirs_found.append(str(p))

        # Run 2: Restart app completely in --verify-only mode (ZERO writes!)
        print("-> Execução 2 (--verify-only, após reinício completo do app): verificando persistência...")
        with PrototypeProcess(
            binary,
            [
                "--sessions",
                "4",
                "--port",
                str(port),
                "--state-dir",
                str(state_dir),
                "--verify-only",
                "--window-state",
                "visible",
            ],
            sock_path,
        ) as app2:
            verify_status = wait_for_probe_isolation(app2, expected_slots=4, timeout=25.0)
            boot2 = verify_status["telemetry"]["boot_id"]
            # Alterna vistas novamente após reinício para garantir que nada se mistura
            for slot in [2, 3, 1, 0]:
                app2.cmd({"cmd": "switch", "slot": slot})
                time.sleep(1.5)
            after_restart_switch = app2.status()

        sessions_after = after_restart_switch["telemetry"]["sessions"]
        boot_origin_preserved = all(
            s.get("local_storage_boot_origin") == boot1
            and s.get("indexed_db_boot_origin") == boot1
            for s in sessions_after.values()
        )
        passed_all = (
            bool(seed_status["telemetry"]["isolation"]["passed"])
            and bool(after_switch_status["telemetry"]["isolation"]["passed"])
            and bool(verify_status["telemetry"]["isolation"]["passed"])
            and bool(after_restart_switch["telemetry"]["isolation"]["passed"])
            and (boot1 != boot2)
            and boot_origin_preserved
        )

        print(
            f"   boot2={boot2} boot_origin_preserved={boot_origin_preserved} PASSED_ALL={passed_all}"
        )
        return {
            "passed_all": passed_all,
            "boot1": boot1,
            "boot2": boot2,
            "boot_origin_preserved_across_restart": boot_origin_preserved,
            "probe_origin": seed_status["probe_origin"],
            "profiles": persisted_profiles["profiles"],
            "webkit_uuid_dirs_found": sorted(set(webkit_dirs_found)),
            "run1_seed": seed_status,
            "run1_view_switches": switch_log,
            "run1_after_switch": after_switch_status,
            "run2_verify_only": verify_status,
            "run2_after_restart_switches": after_restart_switch,
        }
    finally:
        shutil.rmtree(state_dir, ignore_errors=True)


def run_matrix_suite(binary: Path, port: int, sample_secs: int) -> dict[str, Any]:
    print("\n=== [SUITE 2] Matriz de consumo (0, 1, 4 sessões × visível, minimizado, sem janela) ===")
    state_dir = Path(tempfile.mkdtemp(prefix="idle-hub-matrix-"))
    sock_path = Path(f"/tmp/ih-mat-{os.getpid()}.sock")
    results: dict[str, Any] = {"scenarios": [], "policy_comparison": [], "canvas_4_sessions": []}

    try:
        # 1. Matriz principal: 0, 1 e 4 sessões com policy=none e prevent_app_nap=true
        for session_count in [0, 1, 4]:
            print(f"\n-> Medindo {session_count} sessão(ões) (workload=standard, policy=none, appNap=off)...")
            with PrototypeProcess(
                binary,
                [
                    "--sessions",
                    str(session_count),
                    "--port",
                    str(port),
                    "--state-dir",
                    str(state_dir),
                    "--scheduling-policy",
                    "none",
                    "--workload",
                    "standard",
                    "--window-state",
                    "visible",
                ],
                sock_path,
            ) as app:
                if session_count > 0:
                    wait_for_probe_isolation(app, expected_slots=session_count, timeout=20.0)
                else:
                    time.sleep(3.0)

                states_out = []
                for wstate in ["visible", "minimized", "hidden"]:
                    m = measure_window_state(
                        app,
                        state=wstate,
                        settle_secs=5.0,
                        sample_secs=sample_secs,
                        collect_probe_ticks=(session_count > 0),
                    )
                    print(
                        f"   [{session_count}s · {wstate:9s}] CPU={m['total']['cpu_pct']:5.2f}% "
                        f"(app={m['app']['cpu_pct']:.2f}%, wk={m['webkit']['cpu_pct']:.2f}%) | "
                        f"MEM={m['total']['phys_footprint_mb']:6.1f}MiB "
                        f"(app={m['app']['phys_footprint_mb']:.1f}, wk={m['webkit']['phys_footprint_mb']:.1f}) | "
                        f"POWER={m['total']['power_avg']:5.2f} | IDLEW={m['total']['idle_wakeups_per_sec']:5.1f}/s"
                    )
                    states_out.append(m)

                results["scenarios"].append(
                    {
                        "sessions": session_count,
                        "scheduling_policy": "none",
                        "prevent_app_nap": True,
                        "workload": "standard",
                        "states": states_out,
                    }
                )

        # 2. Comparação de políticas de agendamento em segundo plano (4 sessões, estado hidden)
        for policy, allow_nap in [("throttle", False), ("suspend", True)]:
            print(
                f"\n-> Comparação de política em 4 sessões (hidden): policy={policy}, allow_app_nap={allow_nap}..."
            )
            extra_args = [
                "--sessions",
                "4",
                "--port",
                str(port),
                "--state-dir",
                str(state_dir),
                "--scheduling-policy",
                policy,
                "--workload",
                "standard",
                "--window-state",
                "visible",
            ]
            if allow_nap:
                extra_args.append("--allow-app-nap")

            with PrototypeProcess(binary, extra_args, sock_path) as app:
                wait_for_probe_isolation(app, expected_slots=4, timeout=20.0)
                # Dá um pouco mais de tempo no estado hidden para a suspensão do WebKit atuar
                m = measure_window_state(
                    app,
                    state="hidden",
                    settle_secs=8.0,
                    sample_secs=sample_secs,
                    collect_probe_ticks=True,
                )
                print(
                    f"   [4s · hidden · policy={policy:8s}] CPU={m['total']['cpu_pct']:5.2f}% | "
                    f"MEM={m['total']['phys_footprint_mb']:6.1f}MiB | POWER={m['total']['power_avg']:5.2f}"
                )
                results["policy_comparison"].append(
                    {
                        "sessions": 4,
                        "scheduling_policy": policy,
                        "prevent_app_nap": not allow_nap,
                        "measurement": m,
                    }
                )

        # 3. Workload com Canvas 2D animado (4 sessões × visible, minimized, hidden)
        print("\n-> Medindo 4 sessões com workload=canvas (simulação de jogo com Canvas 2D)...")
        with PrototypeProcess(
            binary,
            [
                "--sessions",
                "4",
                "--port",
                str(port),
                "--state-dir",
                str(state_dir),
                "--scheduling-policy",
                "none",
                "--workload",
                "canvas",
                "--window-state",
                "visible",
            ],
            sock_path,
        ) as app:
            wait_for_probe_isolation(app, expected_slots=4, timeout=20.0)
            app.cmd({"cmd": "grid"})
            for wstate in ["visible", "minimized", "hidden"]:
                m = measure_window_state(
                    app,
                    state=wstate,
                    settle_secs=5.0,
                    sample_secs=sample_secs,
                    collect_probe_ticks=True,
                )
                print(
                    f"   [4s canvas · {wstate:9s}] CPU={m['total']['cpu_pct']:5.2f}% | "
                    f"MEM={m['total']['phys_footprint_mb']:6.1f}MiB | POWER={m['total']['power_avg']:5.2f}"
                )
                results["canvas_4_sessions"].append(m)

        return results
    finally:
        shutil.rmtree(state_dir, ignore_errors=True)


def run_real_game_suite(binary: Path, url: str, sample_secs: int) -> dict[str, Any]:
    print(f"\n=== [SUITE 3] Teste com jogo real multi-conta: {url} ===")
    state_dir = Path(tempfile.mkdtemp(prefix="idle-hub-realgame-"))
    sock_path = Path(f"/tmp/ih-rg-{os.getpid()}.sock")

    try:
        # Parte A: 1 sessão do jogo real (visível, minimizado, sem janela)
        print("-> Parte A: 1 sessão do jogo real...")
        one_session_states = []
        with PrototypeProcess(
            binary,
            [
                "--sessions",
                "1",
                "--url",
                url,
                "--state-dir",
                str(state_dir),
                "--scheduling-policy",
                "none",
                "--window-state",
                "visible",
            ],
            sock_path,
        ) as app1:
            time.sleep(10.0)
            title_info = app1.cmd(
                {
                    "cmd": "eval_js",
                    "slot": 0,
                    "script": "JSON.stringify({title: document.title, href: location.href, readyState: document.readyState, lsKeys: Object.keys(localStorage)})",
                }
            )
            print(f"   Sessão 1 carregada: {title_info}")
            for wstate in ["visible", "minimized", "hidden"]:
                m = measure_window_state(
                    app1,
                    state=wstate,
                    settle_secs=5.0,
                    sample_secs=sample_secs,
                    collect_probe_ticks=False,
                )
                print(
                    f"   [real 1s · {wstate:9s}] CPU={m['total']['cpu_pct']:5.2f}% | "
                    f"MEM={m['total']['phys_footprint_mb']:6.1f}MiB | POWER={m['total']['power_avg']:5.2f}"
                )
                one_session_states.append(m)

        # Parte B: 4 sessões isoladas do jogo real — grava estado distinto por conta, alterna vistas, mede consumo e reinicia!
        print("-> Parte B: 4 sessões isoladas do jogo real + verificação de estado independente após reinício...")
        four_session_states = []
        per_slot_before_restart: list[dict[str, Any]] = []
        bg_progress_check: dict[str, Any] = {}

        with PrototypeProcess(
            binary,
            [
                "--sessions",
                "4",
                "--url",
                url,
                "--state-dir",
                str(state_dir),
                "--scheduling-policy",
                "none",
                "--window-state",
                "visible",
            ],
            sock_path,
        ) as app4:
            time.sleep(12.0)

            # Marca cada perfil de forma distinta no jogo (e testa cliques/interação nativa no jogo)
            for slot in range(4):
                app4.cmd({"cmd": "switch", "slot": slot})
                time.sleep(1.5)
                # Interage de forma distinta em cada perfil (ex.: Evolve Idle gera RNA ao clicar no botão principal #evolve / RNA)
                clicks = (slot + 1) * 3
                res = app4.cmd(
                    {
                        "cmd": "eval_js",
                        "slot": slot,
                        "script": f"""(() => {{
                            localStorage.setItem('idle_hub_account_marker', 'conta-{slot + 1}');
                            // Se for Evolve Idle, clica no botão de evoluir/criar RNA N vezes distintas
                            let clicked = 0;
                            const btn = document.querySelector('#evolution .button, .action .button, button');
                            if (btn) {{
                                for (let i = 0; i < {clicks}; i++) {{ btn.click(); clicked++; }}
                            }}
                            const evolvedSave = localStorage.getItem('evolved');
                            return JSON.stringify({{
                                slot: {slot},
                                title: document.title,
                                href: location.href,
                                clicked,
                                marker: localStorage.getItem('idle_hub_account_marker'),
                                lsKeyCount: localStorage.length,
                                lsKeys: Object.keys(localStorage).slice(0, 12),
                                evolvedSaveLen: evolvedSave ? evolvedSave.length : 0,
                                evolvedSample: evolvedSave ? evolvedSave.slice(0, 32) : null
                            }});
                        }})()""",
                    }
                )
                per_slot_before_restart.append(res["result"])
                print(f"   Perfil {slot + 1} antes do reinício: {res['result']}")

            # Aguarda o autosave do jogo gravar no localStorage de cada perfil
            time.sleep(4.0)

            for wstate in ["visible", "minimized", "hidden"]:
                m = measure_window_state(
                    app4,
                    state=wstate,
                    settle_secs=5.0,
                    sample_secs=sample_secs,
                    collect_probe_ticks=False,
                )
                print(
                    f"   [real 4s · {wstate:9s}] CPU={m['total']['cpu_pct']:5.2f}% | "
                    f"MEM={m['total']['phys_footprint_mb']:6.1f}MiB | POWER={m['total']['power_avg']:5.2f}"
                )
                four_session_states.append(m)

            # Checa se o jogo avançou em segundo plano (hidden) lendo snapshot de estado
            bg_snap = app4.cmd(
                {
                    "cmd": "eval_js",
                    "slot": 0,
                    "script": """JSON.stringify({
                        visibilityState: document.visibilityState,
                        hidden: document.hidden,
                        lsKeyCount: localStorage.length,
                        evolvedSaveLen: (localStorage.getItem('evolved') || '').length,
                        bodyPreview: (document.body.innerText || '').slice(0, 220)
                    })""",
                }
            )
            bg_progress_check = bg_snap["result"]

        # Parte C: Reinicia o app com o mesmo state_dir e confirma que os 4 perfis do jogo real permanecem isolados
        print("-> Parte C: reiniciando o app e validando isolamento dos 4 perfis do jogo real...")
        per_slot_after_restart: list[dict[str, Any]] = []
        with PrototypeProcess(
            binary,
            [
                "--sessions",
                "4",
                "--url",
                url,
                "--state-dir",
                str(state_dir),
                "--scheduling-policy",
                "none",
                "--window-state",
                "visible",
            ],
            sock_path,
        ) as app4_restarted:
            time.sleep(10.0)
            for slot in range(4):
                app4_restarted.cmd({"cmd": "switch", "slot": slot})
                time.sleep(1.2)
                res = app4_restarted.cmd(
                    {
                        "cmd": "eval_js",
                        "slot": slot,
                        "script": f"""(() => {{
                            const evolvedSave = localStorage.getItem('evolved');
                            return JSON.stringify({{
                                slot: {slot},
                                title: document.title,
                                marker: localStorage.getItem('idle_hub_account_marker'),
                                lsKeyCount: localStorage.length,
                                lsKeys: Object.keys(localStorage).slice(0, 12),
                                evolvedSaveLen: evolvedSave ? evolvedSave.length : 0,
                                evolvedSample: evolvedSave ? evolvedSave.slice(0, 32) : null
                            }});
                        }})()""",
                    }
                )
                per_slot_after_restart.append(res["result"])
                print(f"   Perfil {slot + 1} após reinício: {res['result']}")

        markers_after = [entry.get("marker") for entry in per_slot_after_restart]
        real_game_isolation_passed = markers_after == ["conta-1", "conta-2", "conta-3", "conta-4"]
        print(f"   Isolamento pós-reinício no jogo real: {real_game_isolation_passed} ({markers_after})")

        return {
            "url": url,
            "one_session_title": title_info,
            "one_session_states": one_session_states,
            "four_session_states": four_session_states,
            "per_slot_before_restart": per_slot_before_restart,
            "per_slot_after_restart": per_slot_after_restart,
            "bg_progress_check": bg_progress_check,
            "real_game_isolation_passed": real_game_isolation_passed,
        }
    finally:
        shutil.rmtree(state_dir, ignore_errors=True)


def collect_host_info() -> dict[str, Any]:
    def out(cmd: list[str]) -> str:
        return subprocess.run(cmd, capture_output=True, text=True, check=False).stdout.strip()

    mem_bytes = int(out(["sysctl", "-n", "hw.memsize"]) or "0")
    return {
        "macos_version": out(["sw_vers", "-productVersion"]),
        "macos_build": out(["sw_vers", "-buildVersion"]),
        "arch": out(["uname", "-m"]),
        "cpu": out(["sysctl", "-n", "machdep.cpu.brand_string"]),
        "ncpu": int(out(["sysctl", "-n", "hw.ncpu"]) or "0"),
        "perf_cores": int(out(["sysctl", "-n", "hw.perflevel0.physicalcpu"]) or "0"),
        "eff_cores": int(out(["sysctl", "-n", "hw.perflevel1.physicalcpu"]) or "0"),
        "ram_gb": round(mem_bytes / (1024**3), 1),
        "timestamp_iso": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="Medição e validação do protótipo WebKit (#260)")
    parser.add_argument(
        "suite",
        choices=["isolation", "matrix", "real-game", "all"],
        help="Suite a executar",
    )
    parser.add_argument("--bin", required=True, type=Path, help="Caminho do binário idle-hub-webkit-probe")
    parser.add_argument("--port", type=int, default=47821, help="Porta fixa do servidor local de sonda")
    parser.add_argument("--sample-secs", type=int, default=12, help="Duração de amostragem por estado (s)")
    parser.add_argument(
        "--url",
        default="https://pmotschmann.github.io/Evolve/",
        help="URL HTTPS do jogo real para a suite real-game",
    )
    parser.add_argument("--out", required=True, type=Path, help="Arquivo JSON de saída")
    args = parser.parse_args()

    if not args.bin.exists():
        print(f"Binário não encontrado: {args.bin}", file=sys.stderr)
        return 2

    payload: dict[str, Any] = {"host": collect_host_info()}

    if args.suite in ("isolation", "all"):
        payload["isolation"] = run_isolation_suite(args.bin, args.port)
    if args.suite in ("matrix", "all"):
        payload["matrix"] = run_matrix_suite(args.bin, args.port, args.sample_secs)
    if args.suite in ("real-game", "all"):
        payload["real_game"] = run_real_game_suite(args.bin, args.url, args.sample_secs)

    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(payload, indent=2, ensure_ascii=False))
    print(f"\nResultados salvos em {args.out}")
    return 0


if __name__ == "__main__":
    signal.signal(signal.SIGINT, signal.default_int_handler)
    raise SystemExit(main())
