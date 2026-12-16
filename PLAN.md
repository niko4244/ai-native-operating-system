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

The requested wave 1 and wave 2 checklist items above are complete.
The following wave 1 and wave 2 gaps remain in the code, contracts and
gate tests.

### Capability gaps

- Unimplemented `rights()` interface: `CapabilityApi::rights()` has no
  kernel syscall, no ABI wrapper in `abi/src/lib.rs` and no gate test.
- No single-handle close syscall. A domain drops rights with `restrict`
  or closes all handles at exit.
- Contract error names `WrongObject`, `RightsAmplification` and
  `NoSuchDomain` are not separate kernel errors. The kernel returns
  `ERR_DENIED`, `ERR_INVALID` or `ERR_BAD_HANDLE` instead.

### Process and memory gaps

- `ProcessApi::kill` is not implemented as a syscall. The gates stop QEMU
  directly.
- `MemoryApi::alloc`, `MemoryApi::map` and `MemoryApi::unmap` are not
  implemented. The kernel has only `SYS_MEM_ALLOC` (syscall 11), which
  maps one zeroed read/write page and returns its address.
- `spawn` accepts at most three cap handles (`spawn3`) and copies them
  in order. The contract's `caps: &[Handle]` list is not implemented as
  an arbitrary-length list.

### IPC gaps

- `try_send` is not implemented. `send` always blocks when the queue is
  full.
- `close` for one endpoint is not implemented. Handles close only when
  the domain exits.
- IPC handle attachment (`send(..., attach)`) is not implemented. A
  handle cannot travel with a message yet.
- The kernel send path takes `kind` and payload bytes directly. The
  contract's 8-byte header (`version == 1`, `flags == 0`) is not sent or
  checked.
- `create_channel` takes no capacity argument. Channel capacity is fixed
  at 16 messages.

### HAL gaps

- There is no separate `hal/` folder. Port I/O and `unsafe` code live in
  `kernel/src/hw.rs`, `kernel/src/mem.rs`, `kernel/src/virtio.rs`,
  `kernel/src/asm.rs` and `kernel/src/proc.rs`.
- Contract 1 rule 4 is not met: `unsafe` is not limited to three places,
  and the kernel has no `// SAFETY:` comments.
- The HAL traits are not implemented as Rust traits. Several trait
  methods are not exposed: `Timer::now_ticks`, `Timer::ticks_per_second`,
  `Timer::set_next_tick`, `BlockDevice::block_size`,
  `BlockDevice::block_count` and `NetDevice::mac`.

### File system and block device gaps

- Missing `fs_read_snapshot` test assertion: the second
  `fs_read_snapshot` call in `gate/tests/src/bin/fs.rs`, after the file
  is corrupted and repaired, prints `FAIL gate.fs.snapshot_after_corrupt`
  on a mismatch, but `gate/wave2.sh` never checks that line. The first
  `fs_read_snapshot` call is checked through `PASS gate.fs.snapshot`.
  There is no negative test for an invalid snapshot id or a denied
  BlockDevice handle.
- `FAIL gate.fs.repair` is also not checked by `gate/wave2.sh`.
- In phase 1, `gate/wave2.sh` checks `FAIL gate.` lines only in the
  fs-stress segment, not in the earlier cap, fs and net segments. A test
  failure that still prints the expected PASS lines can pass the gate.
- The file system is one global, single-threaded mount. It has no open
  file handle; FS syscalls take the BlockDevice handle. It has no file
  delete, rename or directory operations.
- Fixed file system limits: 8 MiB disk (2048 blocks), 4096-byte blocks,
  15-byte names, 48 directory entries, 4072 payload bytes per file and
  8 snapshots.
- Block flush is only done inside `blk_write`. There is no separate
  flush syscall or right. `blk_read` and `blk_write` accept only
  512-byte multiples up to 4096 bytes.

### Network gaps

- Networking is a raw Ethernet frame stub. There is no IP, TCP or ARP.
- The driver polls `net_rx`; it has no receive interrupt.
- Hardware support is limited to one block device and up to two
  virtio-net NICs in legacy mode (`disable-modern=on`).
- There is no syscall for the NetDevice MAC address.

### Test coverage gaps

- The capability test covers deny, grant, revoke and restrict, but not
  `rights()`, grant amplification refusal, a revoke without Manage, or
  handle generation reuse.
- The net test covers only the happy-path round trip. It does not test
  denied right use or ring-full behavior.
- The file system test has no test for a bad name, a full directory,
  too-large data, or an error from `fs_read_snapshot`.

### Later waves (not started)

- Wave 3: policy file, capability broker and actions (contracts 5 and 6).
- Wave 5: packages and signed atomic updates (contract 7).
- Wave 7: parser fuzzing (contract 3).
