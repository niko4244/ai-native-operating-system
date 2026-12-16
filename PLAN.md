# Operating system plan and status

Status date: 2026-12-16.

The plan is a set of gated waves. Waves 1 and 2 are implemented and
verified. All actionable wave 1 and wave 2 code, documentation and test
coverage gaps are done. The remaining open items are blocked on a named
user-only decision or missing verifier gate scripts, listed below.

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
- [x] Wave 2 verification: `gate/wave2.sh` passes 50/50 checks.
      Evidence: `logs/wave2-phase1.log`, `logs/wave2-phase2.log`.
- [x] Contracts reconciled with the code (contracts 1, 2, 3, 4; all
      contract headers are marked approved).
- [x] Workspace scripts run in place (LF line endings, `.gitattributes`).
- [x] Gate logs stored in the repo under `logs/`.
- [x] Phase 1 of `gate/wave2.sh` checks all `FAIL gate.` lines in the
      phase 1 log, including `FAIL gate.fs.repair` and
      `FAIL gate.fs.snapshot_after_corrupt`.
- [x] Wave 2 API gaps done: `rights()`, single-handle `close`, `kill`,
      `MemoryRegion` `alloc`/`map`/`unmap`, `spawn_caps`, `try_send`,
      channel capacity argument, IPC handle attachment and distinct
      error codes (`ERR_WRONG_OBJECT`, `ERR_RIGHTS_AMPLIFICATION`,
      `ERR_NO_SUCH_DOMAIN`).
- [x] Wave 2 test gaps done: `gate-run api` tests the new APIs; FS tests
      cover bad name, bad data, bad snapshot, denied BlockDevice, repair
      and snapshot-after-corrupt; net tests cover empty queue, MAC
      address and denied right use; recovery test covers a full
      directory.
- [x] NetDevice MAC query syscall (`net_mac`) implemented and tested.

## Build evidence

`bash scripts/build-image.sh` builds `build/wave1.img`:
- image: 541184 bytes
- kernel: 78536 bytes
- stage2: 390 bytes

## Wave 2 behavior notes (matches the code)

- Handle kinds: Console (1), Loader (2), ChannelSend (3), ChannelRecv (4),
  BlockDevice (5), NetDevice (6), MemoryRegion (7).
- Rights bits: Write=1, Spawn=2, Send=4, Receive=8, Grant=16, Manage=32,
  Read=64. Wave 2 adds no new right bits. BlockDevice and NetDevice use
  Read/Write; MemoryRegion handles use Read, Write, Grant and Manage.
- Error codes: `ERR_BAD_HANDLE`, `ERR_DENIED`, `ERR_INVALID`,
  `ERR_WRONG_OBJECT` (-12), `ERR_RIGHTS_AMPLIFICATION` (-13),
  `ERR_NO_SUCH_DOMAIN` (-14).
- Init handles: 1 Console (Write), 2 Loader (Spawn); if a block device is
  present, 3 BlockDevice (Read, Write, Manage); if net devices are present,
  handles 4 and 5 NetDevice (Read, Write).
- Child handles are the spawn caps in order: `gate-run fs`,
  `gate-run fs-stress` and `gate-run fs-recover` pass Console (child
  handle 1) and BlockDevice (child handle 2). `gate-run net` passes
  Console (handle 1), NetDevice 0 (handle 2) and NetDevice 1 (handle 3).
  `/gate/*` drivers also get a gate-scoped Loader as the next handle.
- New syscalls: `rights` (29), `kill` (30), `try_send` (31), `close` (32),
  `mem_region_alloc` (33), `mem_map` (34), `mem_unmap` (35),
  `spawn_caps` (36), `net_mac` (37). `send`/`recv` take an optional
  attached handle and attachment output pointer. `channel_create` takes
  a capacity argument (0 = default 16).
- File system: 4096-byte blocks on an 8 MiB disk (2048 blocks), two
  alternating root slots in blocks 0 and 1, data blocks after that,
  FNV-1a checksum in each block, up to 8 snapshots sharing old directory
  blocks. There is no open file handle: FS syscalls take the BlockDevice
  handle.
- Networking is a raw Ethernet frame stub (no IP or TCP stack).

## Blocked items (need user-only decision or access)

These items cannot be finished without a decision or access that only
the user has. No other item waits on them.

- Later waves 3, 5 and 7 are blocked on user approval to start those
  waves and on verifier gate scripts (`gate/wave3.sh`, `gate/wave5.sh`
  and `gate/wave7.sh` do not exist in the repo).
- IPC 8-byte payload header validation is blocked on a verifier/user
  decision: the existing wave 1 gate wire format sends a raw 8-byte
  seq/value payload with no header, so enforcing `version == 1` and
  `flags == 0` would break the wave 1 gate. The current syscall API
  passes `kind` and payload bytes separately.
- HAL structure is blocked on a user decision about the kernel crate and
  module layout. Contract 1 asks for a separate `hal/` folder, limits on
  `unsafe` and `// SAFETY:` comments; the current code is in
  `kernel/src/hw.rs`, `mem.rs`, `virtio.rs`, `asm.rs` and `proc.rs`.
  The missing HAL trait methods (`Timer::now_ticks`,
  `Timer::ticks_per_second`, `Timer::set_next_tick`,
  `BlockDevice::block_size`, `BlockDevice::block_count`) need the same
  layout decision.
- File system scope is blocked on a user decision: delete, rename,
  directories, removing the global single mount, and changing the fixed
  format limits (8 MiB disk, 4096-byte blocks, 15-byte names, 48
  directory entries, 4072-byte files, 8 snapshots) are new features not
  in the wave 2 requirements and need a new FS format/API decision.
- Network scope is blocked on a user decision: an IP/TCP/ARP stack,
  receive interrupts, and support beyond one block device and two legacy
  virtio-net NICs are new features beyond the wave 2 network stub.
- A separate block flush syscall or right is blocked on a user/contract
  decision: contract 4 documents flush inside `blk_write`; adding a
  separate right and syscall needs a contract change.
- A net ring-full test is blocked on a driver/test design decision: the
  current stub serializes transmit and uses a fixed receive pool, so a
  ring-full case is not reachable from the syscall interface.
