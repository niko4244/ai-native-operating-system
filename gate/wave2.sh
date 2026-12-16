#!/usr/bin/env bash
# Wave 2 gate. Owner: Verifier. Builders must not edit this file.
#
# Devices: one virtio-blk disk with a fresh 8 MiB FS image, and two virtio-net
# NICs on one QEMU hub.
#
# Phase 1 (normal boot):
#   gate-run cap        -> cap.deny, cap.grant, cap.revoke, cap.restrict + DENY log
#   gate-run fs         -> fs.write, fs.cow, fs.snapshot, fs.checksum
#   gate-run net        -> net.roundtrip
#   gate-run fs-stress  -> wait for gate.stress.ready, wait 0.4 s, kill QEMU
# Phase 2 (reboot on the same FS disk):
#   gate-run fs-recover -> fs.recover.mount, .data, .verify
#   poweroff            -> QEMU exits with code 0
#
# Exit codes: 0 = pass, 1 = fail, 2 = blocked (tool missing).
#
# Environment overrides:
#   OS_IMAGE          boot image      (default: build/wave1.img)
#   FS_IMAGE          FS disk image   (default: build/gate/wave2-fs.img)
#   QEMU              QEMU binary     (default: qemu-system-x86_64)
#   GATE_LOG_DIR      log folder      (default: build/gate)
#   BOOT_TIMEOUT      seconds         (default: 30)
#   RUN_TIMEOUT       seconds         (default: 60)
#   SHUTDOWN_TIMEOUT  seconds         (default: 10)

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
IMAGE="${OS_IMAGE:-$ROOT/build/wave1.img}"
FS_IMAGE="${FS_IMAGE:-$ROOT/build/gate/wave2-fs.img}"
QEMU_BIN="${QEMU:-qemu-system-x86_64}"
LOG_DIR="${GATE_LOG_DIR:-$ROOT/build/gate}"
FS_SIZE=$((8 * 1024 * 1024))

mkdir -p "$LOG_DIR" "$(dirname "$FS_IMAGE")"

if ! command -v python3 >/dev/null 2>&1; then
  echo "WAVE 2 GATE BLOCKED: python3 is needed to drive the serial console." >&2
  exit 2
fi

if [ ! -f "$IMAGE" ]; then
  echo "WAVE 2 GATE BLOCKED: no boot image at $IMAGE." >&2
  exit 2
fi

if ! command -v "$QEMU_BIN" >/dev/null 2>&1; then
  echo "WAVE 2 GATE BLOCKED: $QEMU_BIN not found in PATH." >&2
  exit 2
fi

# Fresh zeroed FS disk for every gate run.
python3 - "$FS_IMAGE" "$FS_SIZE" <<'PY'
import sys
path, size = sys.argv[1], int(sys.argv[2])
with open(path, "wb") as f:
    f.truncate(size)
PY

export GATE_IMAGE="$IMAGE"
export GATE_FS_IMAGE="$FS_IMAGE"
export GATE_QEMU="$QEMU_BIN"
export GATE_LOG_DIR="$LOG_DIR"
export GATE_BOOT_TIMEOUT="${BOOT_TIMEOUT:-30}"
export GATE_RUN_TIMEOUT="${RUN_TIMEOUT:-60}"
export GATE_SHUTDOWN_TIMEOUT="${SHUTDOWN_TIMEOUT:-10}"

python3 - <<'PY'
import os
import re
import select
import signal
import subprocess
import sys
import time

IMAGE = os.environ["GATE_IMAGE"]
FS_IMAGE = os.environ["GATE_FS_IMAGE"]
QEMU = os.environ["GATE_QEMU"]
LOG_DIR = os.environ["GATE_LOG_DIR"]
BOOT_TIMEOUT = float(os.environ["GATE_BOOT_TIMEOUT"])
RUN_TIMEOUT = float(os.environ["GATE_RUN_TIMEOUT"])
SHUTDOWN_TIMEOUT = float(os.environ["GATE_SHUTDOWN_TIMEOUT"])

LOG1 = os.path.join(LOG_DIR, "wave2-phase1.log")
LOG2 = os.path.join(LOG_DIR, "wave2-phase2.log")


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


class Run:
    def __init__(self, log_path):
        cmd = [
            QEMU,
            "-m", "256M",
            "-smp", "2",
            "-display", "none",
            "-monitor", "none",
            "-no-reboot",
            "-serial", "stdio",
            "-drive", "format=raw,file=%s,if=ide,index=0,media=disk" % IMAGE,
            "-nic", "none",
            "-drive", "if=none,id=fsdisk,format=raw,file=%s" % FS_IMAGE,
            "-device", "virtio-blk-pci,drive=fsdisk,disable-modern=on",
            "-netdev", "hubport,id=n0,hubid=0",
            "-netdev", "hubport,id=n1,hubid=0",
            "-device", "virtio-net-pci,netdev=n0,romfile=,disable-modern=on",
            "-device", "virtio-net-pci,netdev=n1,romfile=,disable-modern=on",
        ]
        self.proc = subprocess.Popen(
            cmd,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            bufsize=0,
        )
        self.con = Console(self.proc, log_path)
        self.pos = 0

    def boot(self):
        m = self.con.wait_for(r"OS boot ok", BOOT_TIMEOUT)
        if m is None:
            return False
        m = self.con.wait_for(r"os> ", BOOT_TIMEOUT, start=m.end())
        if m is None:
            return False
        self.pos = m.end()
        return True

    def send(self, line):
        self.proc.stdin.write(line.encode("ascii") + b"\r")
        self.proc.stdin.flush()

    def run_command(self, line, timeout):
        self.send(line)
        seg_start = self.pos
        m = self.con.wait_for(r"os> ", timeout, start=seg_start)
        if m is None:
            return None
        self.pos = m.end()
        return self.con.text[seg_start:m.start()]

    def kill(self):
        if self.proc.poll() is None:
            self.proc.kill()
            self.proc.wait()

    def close(self):
        self.kill()
        self.con.close()


def line_in(seg, pattern):
    return re.search(r"(?m)^" + pattern + r"\r?$", seg) is not None


def main():
    results = []

    def record(ok, name, detail=""):
        results.append(ok)
        tag = "ok" if ok else "FAIL"
        line = "  [%s] %s" % (tag, name)
        if detail:
            line += " (%s)" % detail
        print(line, flush=True)

    def fail_hard(reason, con):
        record(False, reason)
        print("--- last log lines ---", file=sys.stderr)
        for ln in con.text.splitlines()[-15:]:
            print(ln, file=sys.stderr)
        return 1

    # ------------------------------------------------------------------
    # Phase 1
    # ------------------------------------------------------------------
    print("wave 2 gate: phase 1 (capability, fs, net, crash stress)", flush=True)
    run1 = Run(LOG1)
    try:
        if not run1.boot():
            return fail_hard("phase 1: boot fails", run1.con)
        record(True, "phase 1: boot and prompt")

        seg = run1.run_command("gate-run cap", RUN_TIMEOUT)
        if seg is None:
            return fail_hard("cap: command finishes", run1.con)
        record(True, "cap: command finishes")
        for pat, label in (
            (r"PASS gate\.cap\.deny", "cap: PASS gate.cap.deny"),
            (r"PASS gate\.cap\.grant", "cap: PASS gate.cap.grant"),
            (r"PASS gate\.cap\.revoke", "cap: PASS gate.cap.revoke"),
            (r"PASS gate\.cap\.restrict", "cap: PASS gate.cap.restrict"),
        ):
            ok = line_in(seg, pat)
            record(ok, label)
            if not ok:
                return fail_hard(label, run1.con)
        deny = re.search(
            r"(?m)^DENY domain=\d+ right=[a-z_]+ object=[A-Za-z]+ call=[a-z_]+\r?$", seg
        )
        if deny is None:
            return fail_hard("cap: DENY log line", run1.con)
        record(True, "cap: DENY log line")

        seg = run1.run_command("gate-run api", RUN_TIMEOUT)
        if seg is None:
            return fail_hard("api: command finishes", run1.con)
        record(True, "api: command finishes")
        for pat, label in (
            (r"PASS gate\.api\.rights", "api: PASS gate.api.rights"),
            (r"PASS gate\.api\.rights_bad", "api: PASS gate.api.rights_bad"),
            (r"PASS gate\.api\.mem_map", "api: PASS gate.api.mem_map"),
            (r"PASS gate\.api\.mem_unmap", "api: PASS gate.api.mem_unmap"),
            (r"PASS gate\.api\.mem_rights", "api: PASS gate.api.mem_rights"),
            (r"PASS gate\.api\.close", "api: PASS gate.api.close"),
            (r"PASS gate\.api\.try_send", "api: PASS gate.api.try_send"),
            (r"PASS gate\.api\.capacity", "api: PASS gate.api.capacity"),
            (r"PASS gate\.api\.ipc_close", "api: PASS gate.api.ipc_close"),
            (r"PASS gate\.api\.generation", "api: PASS gate.api.generation"),
            (r"PASS gate\.api\.amplification", "api: PASS gate.api.amplification"),
            (r"PASS gate\.api\.no_such_domain", "api: PASS gate.api.no_such_domain"),
            (r"PASS gate\.api\.revoke_denied", "api: PASS gate.api.revoke_denied"),
            (r"PASS gate\.api\.attach", "api: PASS gate.api.attach"),
            (r"PASS gate\.api\.attach_use", "api: PASS gate.api.attach_use"),
            (r"PASS gate\.api\.kill", "api: PASS gate.api.kill"),
        ):
            ok = line_in(seg, pat)
            record(ok, label)
            if not ok:
                return fail_hard(label, run1.con)

        seg = run1.run_command("gate-run fs", RUN_TIMEOUT)
        if seg is None:
            return fail_hard("fs: command finishes", run1.con)
        record(True, "fs: command finishes")
        for pat, label in (
            (r"PASS gate\.fs\.write", "fs: PASS gate.fs.write"),
            (r"PASS gate\.fs\.cow", "fs: PASS gate.fs.cow"),
            (r"PASS gate\.fs\.snapshot", "fs: PASS gate.fs.snapshot"),
            (r"PASS gate\.fs\.checksum", "fs: PASS gate.fs.checksum"),
            (r"PASS gate\.fs\.repair", "fs: PASS gate.fs.repair"),
            (r"PASS gate\.fs\.snapshot_after_corrupt", "fs: PASS gate.fs.snapshot_after_corrupt"),
            (r"PASS gate\.fs\.bad_name", "fs: PASS gate.fs.bad_name"),
            (r"PASS gate\.fs\.bad_data", "fs: PASS gate.fs.bad_data"),
            (r"PASS gate\.fs\.bad_snapshot", "fs: PASS gate.fs.bad_snapshot"),
            (r"PASS gate\.fs\.denied", "fs: PASS gate.fs.denied"),
        ):
            ok = line_in(seg, pat)
            record(ok, label)
            if not ok:
                return fail_hard(label, run1.con)

        seg = run1.run_command("gate-run net", RUN_TIMEOUT)
        if seg is None:
            return fail_hard("net: command finishes", run1.con)
        for pat, label in (
            (r"PASS gate\.net\.roundtrip", "net: PASS gate.net.roundtrip"),
            (r"PASS gate\.net\.empty", "net: PASS gate.net.empty"),
            (r"PASS gate\.net\.mac", "net: PASS gate.net.mac"),
            (r"PASS gate\.net\.deny", "net: PASS gate.net.deny"),
        ):
            ok = line_in(seg, pat)
            record(ok, label)
            if not ok:
                return fail_hard(label, run1.con)

        # Crash stress: start the writer, wait for its marker, then kill QEMU.
        run1.send("gate-run fs-stress")
        stress_start = run1.pos
        ready = run1.con.wait_for(r"gate\.stress\.ready", RUN_TIMEOUT, start=stress_start)
        if ready is None:
            return fail_hard("stress: ready marker", run1.con)
        record(True, "stress: ready marker")
        time.sleep(0.4)
        alive = run1.proc.poll() is None
        run1.kill()
        record(alive, "stress: QEMU killed during stress", "QEMU had already exited" if not alive else "")
        if not alive:
            return 1

        if line_in(run1.con.text, r"FAIL gate\."):
            return fail_hard("phase 1: no FAIL gate lines", run1.con)
        if re.search(r"(?i)panic", run1.con.text):
            return fail_hard("phase 1: no panic in log", run1.con)
        record(True, "phase 1: no FAIL gate lines or panic")
    finally:
        run1.close()

    # ------------------------------------------------------------------
    # Phase 2: reboot on the same FS disk and check recovery
    # ------------------------------------------------------------------
    print("wave 2 gate: phase 2 (recovery after forced stop)", flush=True)
    run2 = Run(LOG2)
    try:
        if not run2.boot():
            return fail_hard("phase 2: boot fails", run2.con)
        record(True, "phase 2: boot and prompt")

        seg = run2.run_command("gate-run fs-recover", RUN_TIMEOUT)
        if seg is None:
            return fail_hard("recover: command finishes", run2.con)
        record(True, "recover: command finishes")
        for pat, label in (
            (r"PASS gate\.fs\.recover\.mount", "recover: PASS gate.fs.recover.mount"),
            (r"PASS gate\.fs\.recover\.data", "recover: PASS gate.fs.recover.data"),
            (r"PASS gate\.fs\.recover\.verify", "recover: PASS gate.fs.recover.verify"),
            (r"PASS gate\.fs\.recover\.full", "recover: PASS gate.fs.recover.full"),
        ):
            ok = line_in(seg, pat)
            record(ok, label)
            if not ok:
                return fail_hard(label, run2.con)

        if line_in(run2.con.text, r"FAIL gate\."):
            return fail_hard("phase 2: no FAIL gate lines", run2.con)
        if re.search(r"(?i)panic", run2.con.text):
            return fail_hard("phase 2: no panic in log", run2.con)
        record(True, "phase 2: no FAIL gate lines or panic")

        run2.send("poweroff")
        deadline = time.monotonic() + SHUTDOWN_TIMEOUT
        while run2.proc.poll() is None and time.monotonic() < deadline:
            if not run2.con.closed:
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    break
                run2.con.pump(min(0.1, remaining))
            else:
                time.sleep(0.05)
        if run2.proc.poll() is None:
            return fail_hard("poweroff: QEMU exits", run2.con)
        ok = run2.proc.returncode == 0
        record(ok, "poweroff: QEMU exits with code 0", "exit code %s" % run2.proc.returncode)
        if not ok:
            return 1
    finally:
        run2.close()

    passed = sum(1 for r in results if r)
    total = len(results)
    print("WAVE 2 GATE PASS (%d/%d checks). Logs: %s, %s" % (passed, total, LOG1, LOG2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
PY
