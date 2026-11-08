#!/usr/bin/env python3
"""Measure a release player's resident memory; exit 1 if the sampled peak exceeds the budget."""
import argparse
import ctypes
import json
import hashlib
import os
from pathlib import Path
import platform
import subprocess
import time


def resident_bytes(pid):
    if platform.system() == "Windows":
        from ctypes import wintypes
        class Counters(ctypes.Structure):
            _fields_ = [("cb", wintypes.DWORD), ("PageFaultCount", wintypes.DWORD)] + [
                (name, ctypes.c_size_t) for name in (
                    "PeakWorkingSetSize", "WorkingSetSize", "QuotaPeakPagedPoolUsage",
                    "QuotaPagedPoolUsage", "QuotaPeakNonPagedPoolUsage", "QuotaNonPagedPoolUsage",
                    "PagefileUsage", "PeakPagefileUsage", "PrivateUsage")]
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel.OpenProcess.restype = wintypes.HANDLE
        kernel.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
        kernel.CloseHandle.argtypes = [wintypes.HANDLE]
        psapi = ctypes.WinDLL("psapi", use_last_error=True)
        psapi.GetProcessMemoryInfo.argtypes = [wintypes.HANDLE, ctypes.POINTER(Counters), wintypes.DWORD]
        handle = kernel.OpenProcess(0x0400 | 0x0010, False, pid)
        if not handle:
            raise ctypes.WinError(ctypes.get_last_error())
        try:
            counters = Counters()
            counters.cb = ctypes.sizeof(counters)
            if not psapi.GetProcessMemoryInfo(handle, ctypes.byref(counters), counters.cb):
                raise ctypes.WinError(ctypes.get_last_error())
            return counters.WorkingSetSize
        finally:
            kernel.CloseHandle(handle)
    if platform.system() == "Linux":
        pages = int(Path(f"/proc/{pid}/statm").read_text().split()[1])
        return pages * os.sysconf("SC_PAGE_SIZE")
    return int(subprocess.check_output(["ps", "-o", "rss=", "-p", str(pid)], text=True).strip()) * 1024


def cpu_seconds(pid):
    """Cumulative process CPU time, excluding the measurement subprocesses."""
    if platform.system() == "Linux":
        fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
        return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")
    if platform.system() == "Darwin":
        value = subprocess.check_output(["ps", "-o", "time=", "-p", str(pid)], text=True).strip()
        total = 0.0
        for part in value.split(":"):
            total = total * 60 + float(part)
        return total
    return None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("location", help="Folder for idle measurement, or an audio file for playback")
    parser.add_argument("--binary", default="target/release/didi2.exe" if os.name == "nt" else "target/release/didi2")
    parser.add_argument("--seconds", type=float, default=15)
    parser.add_argument("--warmup", type=float, default=3)
    parser.add_argument("--limit-mb", type=float, default=30, help="Decimal MB, not MiB")
    args = parser.parse_args()
    if args.seconds <= args.warmup or args.warmup < 0:
        parser.error("seconds must exceed warmup, and warmup must be nonnegative")
    command = [str(Path(args.binary).resolve()), args.location, "--no-session", "--quit-after", str(int(args.seconds) + 3)]
    binary = Path(args.binary).resolve()
    binary_hash = hashlib.sha256(binary.read_bytes()).hexdigest()
    samples = []
    steady = []
    cpu_start = None
    cpu_end = None
    cpu_started_at = None
    cpu_finished_at = None
    started = time.monotonic()
    process = subprocess.Popen(command, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    try:
        while time.monotonic() - started < args.seconds:
            if process.poll() is not None:
                raise RuntimeError(f"Player exited early ({process.returncode}): {process.stderr.read()}")
            value = resident_bytes(process.pid)
            samples.append(value)
            if time.monotonic() - started >= args.warmup:
                steady.append(value)
                if cpu_started_at is None:
                    cpu_start = cpu_seconds(process.pid)
                    cpu_started_at = time.monotonic()
            time.sleep(0.2)
        cpu_end = cpu_seconds(process.pid)
        cpu_finished_at = time.monotonic()
    finally:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
        errors = process.stderr.read()
        process.stderr.close()
    peak = max(samples)
    result = {
        "platform": platform.platform(), "location": args.location,
        "binary": str(binary), "binary_bytes": binary.stat().st_size, "binary_sha256": binary_hash,
        "seconds": args.seconds, "warmup_seconds": args.warmup, "sample_interval_seconds": 0.2,
        "metric": "resident set / Windows working set", "unit": "decimal MB (1,000,000 bytes)",
        "samples": len(samples), "sampled_peak_mb": round(peak / 1e6, 2),
        "steady_min_mb": round(min(steady) / 1e6, 2), "steady_max_mb": round(max(steady) / 1e6, 2),
        "steady_mean_mb": round(sum(steady) / len(steady) / 1e6, 2),
        "steady_cpu_percent_one_core": round((cpu_end - cpu_start) / (cpu_finished_at - cpu_started_at) * 100, 2) if cpu_start is not None and cpu_end is not None else None,
        "budget_mb": args.limit_mb, "passes": peak < args.limit_mb * 1e6,
    }
    if errors:
        result["stderr"] = errors
    print(json.dumps(result, indent=2))
    return 0 if result["passes"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
