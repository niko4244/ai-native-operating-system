# Contract 2 - Process and memory

Status: approved. Owner: Orchestrator.
Only the Orchestrator changes this file.

## Purpose

Define domains, memory isolation, threads and the spawn call.

## Terms

- **Domain**: one protection unit. It has its own address space, its own
  handle table and at least one thread.
- **Handle**: a reference to a kernel object. See contract 4.
- **Init**: the first and only domain that the kernel starts. Init holds
  the console loop and the `Loader` handle.

## Interface

```rust
pub struct DomainId(pub u64);
pub struct ExitStatus { pub code: i32 }

pub trait ProcessApi {
    /// Requires a Loader handle with the Spawn right.
    fn spawn(&mut self, loader: Handle, image_path: &[u8], caps: &[Handle])
        -> Result<DomainId, SpawnError>;
    fn wait(&mut self, id: DomainId) -> Result<ExitStatus, WaitError>;
    fn kill(&mut self, id: DomainId) -> Result<(), KillError>;
    fn yield_now(&mut self);
    fn sleep_ticks(&mut self, ticks: u64);
}

pub trait MemoryApi {
    /// Returns a new MemoryRegion handle. Memory is zeroed.
    fn alloc(&mut self, size: usize) -> Result<Handle, MemError>;
    /// Maps the region into this domain at a free address.
    fn map(&mut self, region: Handle, offset: usize, len: usize)
        -> Result<VirtAddr, MemError>;
    fn unmap(&mut self, addr: VirtAddr, len: usize) -> Result<(), MemError>;
}
```

## Rules

1. A thread runs only in its own domain. A domain has one page table root.
2. A domain cannot read or write the memory of another domain or of the
   kernel. A bad access faults. The kernel must not panic because a
   domain faults. It kills the domain and prints
   `domain fault: <id>`.
3. Only two ways exist to share memory across domains: an IPC message
   (data copied) or a MemoryRegion handle passed with the Grant right
   (contract 4).
4. No physical address and no raw pointer crosses a domain boundary.
5. New memory is zeroed before a domain can read it.
6. `spawn` requires a Loader handle with the Spawn right. It accepts a
   cap handle list (`spawn_caps`), or up to three caps through `spawn3`.
   Each non-zero cap is copied to the child in order as child handles
   1, 2, 3 and so on. Wave 2 gate-run passes Console always; `fs`,
   `fs-stress` and `fs-recover` also get the BlockDevice. `net` gets
   the two NetDevice handles. This matches contract 4.
7. `wait` returns the exit status. A killed domain reports a fault status.
8. The kernel starts only `init`. Init gets: a Console handle (handle 1,
   Write right) and a Loader handle (handle 2, Spawn right). Wave 2 adds:
   when a virtio block device is present, handle 3 = BlockDevice (Read,
   Write, Manage); when virtio net devices are present, handles 4 and 5
   = NetDevice (Read, Write).
9. Wave 1 must support at least 64 domains with 256 MiB RAM.
10. The scheduler gives each runnable thread CPU time. No thread may
    starve others while it only computes.

## Errors

- `SpawnError`: `BadImage`, `Denied`, `OutOfMemory`, `TooManyDomains`.
- `WaitError`: `NotAChild`, `NoSuchDomain`.
- `MemError`: `OutOfMemory`, `BadHandle`, `Denied`, `BadRange`.

## Gate

Wave 1 gate checks:
- init starts, prints `OS boot ok` and `os> `.
- `gate-run isolation` passes: two domains, one cannot read the other's
  memory.

Wave 2 gate checks:
- `gate-run api`: gets Console and a gate Loader. Tests `rights()`,
  `close`, `MemoryApi` `alloc`/`map`/`unmap`, channel capacity,
  `try_send`, handle attachment, error codes, `spawn_caps` and `kill`.
- `gate-run fs`: gets Console and BlockDevice. Tests `fs_format`,
  `fs_mount`, `fs_write`, `fs_read`, `fs_snapshot`, `fs_read_snapshot`,
  `fs_stat`, `fs_verify` and `blk_write`; checks write, copy-on-write,
  snapshot, checksum detection, repair, snapshot after corruption, bad
  name, bad data, bad snapshot id, and denied BlockDevice access.
- `gate-run fs-stress`: gets Console and BlockDevice. Writes a counter
  file in a loop after the `gate.stress.ready` marker. The gate kills
  QEMU during the writes.
- `gate-run net`: gets Console and two NetDevice handles. Sends one raw
  Ethernet frame on device 0 and receives it on device 1 through a QEMU
  hub. Checks empty queue, MAC query and denied right use.
- `gate-run fs-recover`: gets Console and BlockDevice on the same disk
  after the forced stop. Mounts the file system, reads `file` and
  `stress`, runs `fs_verify`, fills the directory and checks `NoSpace`,
  then exits with code 0.
