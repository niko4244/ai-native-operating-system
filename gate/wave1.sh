#!/usr/bin/env bash
# Wave 1 gate. Owner: Verifier. Builders must not edit this file.
#
# What it does:
#   1. Starts the wave 1 image in QEMU.
#   2. Reads the serial console until the prompt `os> `.
#   3. Sends `gate-run isolation` and checks two PASS lines.
#   4. Sends `gate-run ipc` and checks four PASS lines. The digest is
#      recomputed here and must match.
#   5. Checks the log for FAIL lines and kernel panics.
#   6. Sends `poweroff` and checks that QEMU exits with code 0.
#
# Trust note: in wave 1 the kernel is the trusted base. The verifier
# programs (/gate/isolation and /gate/ipc) are built into the image from
# gate/tests/ and must not be changed by the builder.
#
# Expected console output (see contracts/HAL.md, PROCESS.md, IPC.md):
#   OS boot ok
#   os> gate-run isolation
#   PASS gate.isolation.own
#   PASS gate.isolation.deny
#   os> gate-run ipc
#   PASS gate.ipc.recv 10000
#   PASS gate.ipc.order
#   PASS gate.ipc.no-loss
#   PASS gate.ipc.digest 512cf050
#   os> poweroff
#
# Exit codes: 0 = pass, 1 = fail, 2 = blocked (tool or image missing).
#
# Environment overrides:
#   OS_IMAGE          image path            (default: build/wave1.img)
#   QEMU              QEMU binary           (default: qemu-system-x86_64)
#   GATE_LOG_DIR      log folder            (default: build/gate)
#   BOOT_TIMEOUT      seconds to boot       (default: 30)
#   RUN_TIMEOUT       seconds per command   (default: 60)
#   SHUTDOWN_TIMEOUT  seconds for poweroff  (default: 10)

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
IMAGE="${OS_IMAGE:-$ROOT/build/wave1.img}"
QEMU_BIN="${QEMU:-qemu-system-x86_64}"
LOG_DIR="${GATE_LOG_DIR:-$ROOT/build/gate}"
LOG="$LOG_DIR/wave1.log"

mkdir -p "$LOG_DIR"

if ! command -v python3 >/dev/null 2>&1; then
  echo "WAVE 1 GATE BLOCKED: python3 is needed to drive the serial console." >&2
  exit 2
fi

if [ ! -f "$IMAGE" ]; then
  echo "WAVE 1 GATE BLOCKED: no boot image at $IMAGE." >&2
  echo "Build it first in wave 1 (scripts/build-image.sh, see contracts/HAL.md)." >&2
  exit 2
fi

if ! command -v "$QEMU_BIN" >/dev/null 2>&1; then
  echo "WAVE 1 GATE BLOCKED: $QEMU_BIN not found in PATH." >&2
  exit 2
fi

export GATE_IMAGE="$IMAGE"
export GATE_QEMU="$QEMU_BIN"
export GATE_LOG="$LOG"
export GATE_BOOT_TIMEOUT="${BOOT_TIMEOUT:-30}"
export GATE_RUN_TIMEOUT="${RUN_TIMEOUT:-60}"
export GATE_SHUTDOWN_TIMEOUT="${SHUTDOWN_TIMEOUT:-10}"

python3 - <<'PY'
import os
import re
import select
import subprocess
import sys
import time

IMAGE = os.environ["GATE_IMAGE"]
QEMU = os.environ["GATE_QEMU"]
LOG_PATH = os.environ["GATE_LOG"]
BOOT_TIMEOUT = float(os.environ["GATE_BOOT_TIMEOUT"])
RUN_TIMEOUT = float(os.environ["GATE_RUN_TIMEOUT"])
SHUTDOWN_TIMEOUT = float(os.environ["GATE_SHUTDOWN_TIMEOUT"])

COUNT = 10000
MULT = 1103515245
ADD = 12345


def expected_digest():
    h = 0
    for i in range(COUNT):
        h ^= (i * MULT + ADD) & 0x7FFFFFFF
    return "%08x" % h


class Console:
    def __init__(self, proc, log_path):
        self.proc = proc
        self.fd = proc.stdout.fileno()
        self.log = open(log_path, "w", encoding="utf-8", errors="replace")
        self.text = ""
        self.closed = False

    def pump(self, seconds):
        ready, _, _ = select.select([self.fd], [], [], seconds)
        if not ready:
            return
        chunk = os.read(self.fd, 4096)
        if not chunk:
            self.closed = True
            return
        data = chunk.decode("utf-8", errors="replace")
        self.text += data
        self.log.write(data)
        self.log.flush()

    def wait_for(self, pattern, timeout, start=0):
        regex = re.compile(pattern)
        deadline = time.monotonic() + timeout
        while True:
            m = regex.search(self.text, start)
            if m:
                return m
            if self.closed or time.monotonic() >= deadline:
                return None
            left = deadline - time.monotonic()
            self.pump(min(0.2, max(0.0, left)))

    def close(self):
        try:
            self.log.flush()
            self.log.close()
        except OSError:
            pass


def main():
    results = []

    def record(ok, name, detail=""):
        results.append(ok)
        tag = "ok" if ok else "FAIL"
        line = "  [%s] %s" % (tag, name)
        if detail:
            line += " (%s)" % detail
        print(line, flush=True)

    cmd = [
        QEMU,
        "-m", "256M",
        "-smp", "2",
        "-display", "none",
        "-monitor", "none",
        "-no-reboot",
        "-serial", "stdio",
        "-drive", "format=raw,file=%s,if=ide,index=0,media=disk" % IMAGE,
    ]
    proc = subprocess.Popen(
        cmd,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        bufsize=0,
    )
    con = Console(proc, LOG_PATH)
    pos = 0

    def send(line):
        proc.stdin.write(line.encode("ascii") + b"\r")
        proc.stdin.flush()

    def run_command(line, timeout):
        nonlocal pos
        send(line)
        seg_start = pos
        m = con.wait_for(r"os> ", timeout, start=seg_start)
        if m is None:
            return None
        pos = m.end()
        return con.text[seg_start:m.start()]

    def line_in(seg, pattern):
        return re.search(r"(?m)^" + pattern + r"\r?$", seg) is not None

    ok = True
    try:
        print("wave 1 gate: starting QEMU with %s" % IMAGE, flush=True)

        # 1. Boot
        m = con.wait_for(r"OS boot ok", BOOT_TIMEOUT)
        if m is None:
            record(False, "boot: prints 'OS boot ok'", "timeout")
            ok = False
        else:
            record(True, "boot: prints 'OS boot ok'")
            m = con.wait_for(r"os> ", BOOT_TIMEOUT, start=m.end())
            if m is None:
                record(False, "boot: prints prompt 'os> '", "timeout")
                ok = False
            else:
                pos = m.end()
                record(True, "boot: prints prompt 'os> '")

        # 2. Isolation
        if ok:
            seg = run_command("gate-run isolation", RUN_TIMEOUT)
            if seg is None:
                record(False, "isolation: command finishes", "timeout")
                ok = False
            else:
                record(True, "isolation: command finishes")
                for name in ("gate.isolation.own", "gate.isolation.deny"):
                    good = line_in(seg, r"PASS " + re.escape(name))
                    record(good, "isolation: PASS " + name)
                    ok = ok and good

        # 3. IPC
        if ok:
            seg = run_command("gate-run ipc", RUN_TIMEOUT)
            if seg is None:
                record(False, "ipc: command finishes", "timeout")
                ok = False
            else:
                record(True, "ipc: command finishes")
                for pat, label in (
                    (r"PASS gate\.ipc\.recv 10000", "ipc: PASS gate.ipc.recv 10000"),
                    (r"PASS gate\.ipc\.order", "ipc: PASS gate.ipc.order"),
                    (r"PASS gate\.ipc\.no-loss", "ipc: PASS gate.ipc.no-loss"),
                ):
                    good = line_in(seg, pat)
                    record(good, label)
                    ok = ok and good

                want = expected_digest()
                m = re.search(r"(?m)^PASS gate\.ipc\.digest ([0-9a-f]{8})\r?$", seg)
                if m is None:
                    record(False, "ipc: PASS gate.ipc.digest", "line missing")
                    ok = False
                else:
                    got = m.group(1)
                    good = got == want
                    detail = "" if good else "got %s, expected %s" % (got, want)
                    record(good, "ipc: digest matches expected %s" % want, detail)
                    ok = ok and good

        # 4. Log scan (whole run so far)
        bad_fail = re.search(r"(?m)^FAIL gate\.", con.text)
        if bad_fail:
            record(False, "no 'FAIL gate.' lines", "found one")
            ok = False
        else:
            record(True, "no 'FAIL gate.' lines")

        bad_panic = re.search(r"(?i)panic", con.text)
        if bad_panic:
            record(False, "no kernel panic", "found 'panic' in the log")
            ok = False
        else:
            record(True, "no kernel panic")

        # 5. Poweroff
        if proc.poll() is not None:
            record(False, "poweroff: QEMU exits with code 0", "QEMU stopped early")
            ok = False
        else:
            try:
                send("poweroff")
            except BrokenPipeError:
                pass
            deadline = time.monotonic() + SHUTDOWN_TIMEOUT
            while proc.poll() is None and time.monotonic() < deadline:
                if not con.closed:
                    left = deadline - time.monotonic()
                    if left <= 0:
                        break
                    con.pump(min(0.1, left))
                    continue
                time.sleep(0.05)
            if proc.poll() is None:
                record(False, "poweroff: QEMU exits with code 0", "timeout")
                ok = False
            else:
                good = proc.returncode == 0
                record(good, "poweroff: QEMU exits with code 0",
                       "exit code %s" % proc.returncode)
                ok = ok and good

        # Drain any last output into the log.
        while not con.closed:
            before = len(con.text)
            con.pump(0.1)
            if len(con.text) == before:
                break
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()
        con.close()

    passed = sum(1 for r in results if r)
    total = len(results)
    if ok:
        print("WAVE 1 GATE PASS (%d/%d checks). Log: %s" % (passed, total, LOG_PATH))
        return 0
    print("WAVE 1 GATE FAIL (%d/%d checks). Log: %s" % (passed, total, LOG_PATH),
          file=sys.stderr)
    tail = []
    try:
        with open(LOG_PATH, "r", encoding="utf-8", errors="replace") as f:
            tail = f.read().splitlines()[-15:]
    except OSError:
        pass
    if tail:
        print("--- last log lines ---", file=sys.stderr)
        for line in tail:
            print(line, file=sys.stderr)
    return 1


if __name__ == "__main__":
    sys.exit(main())
PY
