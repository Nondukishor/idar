"""Read-only macOS process sampler and offline lock trial report. See docs/mac-stability.md."""
import argparse
import csv
import json
import math
import os
import re
import subprocess
import sys
import time


def command(*args):
    return subprocess.check_output(args, text=True, env={**os.environ, "LC_ALL": "C"}).strip()


def process(pid):
    row = command("/bin/ps", "-p", str(pid), "-o", "lstart=", "-o", "time=", "-o", "rss=")
    birth, cpu, rss = row.rsplit(None, 2)
    seconds = 0.0
    for field in cpu.split(":"):
        seconds = seconds * 60 + float(field)
    return birth, seconds, int(rss)


def battery():
    status = command("/usr/bin/pmset", "-g", "batt")
    level = re.search(r"(\d+)%;", status)
    if level and "Battery Power" in status and "discharging" in status:
        return int(level[1])
    return None


def distribution(values):
    if not values:
        return {"n": 0}
    ordered = sorted(values)
    return {"n": len(values), **{
        "p" + str(p): ordered[math.ceil(p * len(values) / 100) - 1]
        for p in (50, 95, 99)
    }}


def sample(pid, seconds, interval):
    birth, initial, rss = process(pid)
    memory = [rss]
    start = time.monotonic()
    levels = [battery()]
    while True:
        time.sleep(max(0, min(interval, seconds - (time.monotonic() - start))))
        current, cpu, rss = process(pid)
        elapsed = time.monotonic() - start
        if current != birth or cpu < initial:
            raise ValueError("Process changed during sampling")
        memory.append(rss)
        levels.append(battery())
        if elapsed >= seconds:
            break
    return {
        "hardware": command("/usr/sbin/sysctl", "-n", "machdep.cpu.brand_string"),
        "macos": command("/usr/bin/sw_vers", "-productVersion"),
        "elapsed_seconds": round(elapsed, 3),
        "process_cpu_percent_one_core": round(100 * (cpu - initial) / elapsed, 3),
        "process_rss_mib": distribution([round(k / 1024, 3) for k in memory]),
        "peak_sampled_rss_mib": round(max(memory) / 1024, 3),
        "system_battery_points_used": None if None in levels else levels[0] - levels[-1],
    }


def report(rows, monitored_seconds, false_locks):
    if not math.isfinite(monitored_seconds) or monitored_seconds <= 0 or false_locks < 0:
        raise ValueError("Invalid exposure or false lock count")
    requests, confirmations, total = [], [], []
    missed = 0
    for row in rows:
        if len(row) != 2:
            raise ValueError("Expected two columns per trial")
        request, confirmation = row
        if not request and not confirmation:
            missed += 1
            continue
        latency = float(request)
        if not math.isfinite(latency) or latency < 0:
            raise ValueError("Invalid request duration")
        requests.append(latency)
        if confirmation:
            delay = float(confirmation)
            if not math.isfinite(delay) or delay < 0 or not math.isfinite(delay + latency):
                raise ValueError("Invalid confirmation duration")
            confirmations.append(delay)
            total.append(latency + delay)
    return {
        "monitored_seconds": monitored_seconds,
        "false_locks": false_locks,
        "false_locks_per_hour": false_locks * 3600 / monitored_seconds,
        "missing_requests": missed,
        "unconfirmed_requests": len(requests) - len(confirmations),
        "absence_to_request_ms": distribution(requests),
        "request_to_confirmation_ms": distribution(confirmations),
        "absence_to_confirmation_ms": distribution(total),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    actions = parser.add_subparsers(dest="action", required=True)
    live = actions.add_parser("sample")
    live.add_argument("pid", type=int)
    live.add_argument("--seconds", type=int, default=3600)
    live.add_argument("--interval", type=int, default=10)
    offline = actions.add_parser("report")
    offline.add_argument("csv")
    offline.add_argument("--monitored-seconds", type=float, required=True)
    offline.add_argument("--false-locks", type=int, required=True)
    args = parser.parse_args()
    if args.action == "sample":
        if sys.platform != "darwin" or min(args.pid, args.seconds, args.interval) <= 0:
            parser.error("Sampling requires macOS and positive PID, duration and interval")
        result = sample(args.pid, args.seconds, args.interval)
    else:
        with open(args.csv, newline="", encoding="utf-8") as source:
            rows = csv.reader(source, strict=True)
            if next(rows, None) != ["absence_to_request_ms", "request_to_confirmation_ms"]:
                parser.error("Unexpected trial header")
            result = report(rows, args.monitored_seconds, args.false_locks)
    print(json.dumps(result, indent=2, allow_nan=False))


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, csv.Error, subprocess.CalledProcessError) as error:
        sys.exit(f"Measurement failed ({type(error).__name__}). Check process and inputs.")
