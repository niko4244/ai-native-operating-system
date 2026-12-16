# Operating system plan and status

Status date: 2026-12-16.

The plan is a set of gated waves. Only waves 1 and 2 are requested and
implemented so far. The builder did not change the logic of any gate
script; the only change to `gate/*.sh` in this delivery is line-ending
normalization (CRLF to LF) so the scripts run directly from the workspace
on Linux.

## Checklist

- [x] Wave 1: ring-3 domains, memory isolation, timer preemption,
      blocking channels, handles with generations, console loop.
- [x] Wave 1 verification: `gate/wave1.sh` passes 13/13 checks.
      Evidence: `logs/wave1.log`.
- [x] Wave 2: grant, restrict and revoke syscalls with handle lineage.
- [x] Wave 2: legacy virtio block driver (read, write, flush) and
      virtio network stub (two NICs, raw Ethernet frames).
- [x] Wave 2: copy-on-write file system (format, mount, write, read,
      snapshot, stat, verify, recovery).
- [x] Wave 2: gate test programs and `gate/wave2.sh`.
- [x] Wave 2 verification: `gate/wave2.sh` passes 23/23 checks.
      Evidence: `logs/wave2-phase1.log`, `logs/wave2-phase2.log`.
- [x] Contracts reconciled with the code (contracts 1, 2 and 4; all
      contract headers are marked approved).
- [x] Workspace scripts run in place (LF line endings, `.gitattributes`).
- [x] Gate logs stored in the repo under `logs/`.

## Build evidence

`bash scripts/build-image.sh` builds `build/wave1.img`:
- image: 541184 bytes
- kernel: 67504 bytes
- stage2: 390 bytes

## Wave 2 behavior notes (matches the code)

- Handle kinds: Console (1), Loader (2), ChannelSend (3), ChannelRecv (4),
  BlockDevice (5), NetDevice (6).
- Rights bits: Write=1, Spawn=2, Send=4, Receive=8, Grant=16, Manage=32,
  Read=64. Wave 2 adds no new right bits.
- Init handles: 1 Console (Write), 2 Loader (Spawn); if a block device is
  present, 3 BlockDevice (Read, Write, Manage); if net devices are present,
  handles 4 and 5 NetDevice (Read, Write).
- Child handles are the spawn caps in order: `gate-run fs`,
  `gate-run fs-stress` and `gate-run fs-recover` pass Console (child
  handle 1) and BlockDevice (child handle 2). `gate-run net` passes
  Console (handle 1), NetDevice 0 (handle 2) and NetDevice 1 (handle 3).
  `/gate/*` drivers also get a gate-scoped Loader as the next handle.
- File system: 4096-byte blocks on an 8 MiB disk (2048 blocks), two
  alternating root slots in blocks 0 and 1, data blocks after that,
  FNV-1a checksum in each block, up to 8 snapshots sharing old directory
  blocks. There is no open file handle: FS syscalls take the BlockDevice
  handle.
- Networking is a raw Ethernet frame stub (no IP or TCP stack).

## Open items

No wave 1 or wave 2 item requested so far is open. Later waves are not
started:
- Wave 3: policy file, capability broker and actions (contracts 5 and 6).
- Wave 5: packages and signed atomic updates (contract 7).
- Wave 7: parser fuzzing (contract 3).

Known limits of waves 1 and 2:
- No rights-query syscall (contract 4 interface note).
- IPC handle attachment is described in contract 3 but has no syscall in
  the wave 1 and wave 2 kernel.
- Hardware code is not in a separate `hal/` folder (contract 1 note).
- Process `kill` is not a syscall; the gates stop QEMU directly.
