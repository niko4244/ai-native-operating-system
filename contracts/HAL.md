# Contract 1 - Hardware abstraction layer (HAL)

Status: approved. Owner: Orchestrator.
Only the Orchestrator changes this file.

## Purpose

The HAL is the only code that touches hardware. All other kernel code
calls HAL traits. No other folder may use port I/O or device registers.

## Types

- `PhysAddr(u64)`, `VirtAddr(u64)`: physical and virtual addresses.
- `BlockId(u64)`: block number on a block device.
- `MapFlags`: `Read`, `Write`, `User`.
- `IoError`: `DeviceError`, `OutOfRange`, `Unsupported`.

## Traits

```rust
pub trait Serial {
    fn write_byte(&mut self, byte: u8);
    fn try_read_byte(&mut self) -> Option<u8>;
}

pub trait Timer {
    fn now_ticks(&self) -> u64;
    fn ticks_per_second(&self) -> u64;
    fn set_next_tick(&mut self, ticks: u64);
}

pub trait PageTable {
    fn map(&mut self, page: VirtAddr, frame: PhysAddr, flags: MapFlags)
        -> Result<(), MapError>;
    fn unmap(&mut self, page: VirtAddr) -> Result<PhysAddr, MapError>;
    fn translate(&self, page: VirtAddr) -> Option<(PhysAddr, MapFlags)>;
    fn flush(&mut self, page: VirtAddr);
    /// # Safety
    /// The table must be valid and must stay alive while it is active.
    unsafe fn activate(&self);
}

pub trait BlockDevice {
    fn block_size(&self) -> usize;
    fn block_count(&self) -> u64;
    fn read_block(&mut self, id: BlockId, out: &mut [u8]) -> Result<(), IoError>;
    fn write_block(&mut self, id: BlockId, data: &[u8]) -> Result<(), IoError>;
    fn flush(&mut self) -> Result<(), IoError>;
}

pub trait NetDevice {
    fn mac(&self) -> [u8; 6];
    fn receive(&mut self, out: &mut [u8]) -> Result<usize, IoError>;
    fn transmit(&mut self, data: &[u8]) -> Result<(), IoError>;
}
```

Wave 1 implements `Serial`, `Timer` and `PageTable`.
Wave 2 implements `BlockDevice` and `NetDevice` with legacy virtio-pci
devices (`virtio-blk-pci` and `virtio-net-pci`, `disable-modern=on`).
In this workspace the hardware code is in `kernel/src/hw.rs` and the
virtio drivers are in `kernel/src/virtio.rs`; there is no separate `hal/`
folder.

## Rules

1. Trait calls do not sleep and do not wait for other domains.
2. `Timer::now_ticks` increases and never goes back.
3. `Serial` output is the only channel the gate can read.
4. `unsafe` is allowed in three places only: `hal/`, the scheduler switch
   code and the page-table code. Each `unsafe` block has a `// SAFETY:`
   comment that says why it is sound.
   Workspace note: with no separate `hal/` folder, port I/O and `unsafe`
   code live in `kernel/src/hw.rs`, `kernel/src/mem.rs`,
   `kernel/src/virtio.rs`, `kernel/src/asm.rs` and `kernel/src/proc.rs`.
   This layout and the `// SAFETY:` comment rule are blocked on a user
   decision; see `PLAN.md`.
5. The HAL does not depend on kernel code. Dependencies point one way:
   kernel -> HAL.

## Boot image (wave 1 and wave 2)

- File: `build/wave1.img`. Format: raw disk image with a legacy BIOS boot
  sector. QEMU boots it as IDE disk 0. Both waves use this file name.
- Machine: x86-64, default pc machine, 256 MiB RAM, 2 CPUs. No KVM needed.
- The image contains the verifier programs at `/gate/isolation`,
  `/gate/ipc`, `/gate/cap`, `/gate/fs`, `/gate/fs-stress`,
  `/gate/fs-recover` and `/gate/net`, and their peer programs at
  `/peer/isolation`, `/peer/ipc` and `/peer/cap`. The build packs them
  into the image. The builder must not edit `gate/`.
- Build script: `scripts/build-image.sh` must create the image with no
  network access.

The wave 1 gate starts QEMU with this command:

```
qemu-system-x86_64 -m 256M -smp 2 -display none -no-reboot -monitor none \
  -serial stdio -drive format=raw,file=build/wave1.img,if=ide,index=0,media=disk
```

The wave 2 gate adds one 8 MiB `virtio-blk-pci` disk (fresh zeroed file
`build/gate/wave2-fs.img`) and two `virtio-net-pci` NICs on one QEMU hub.

## Console (wave 1)

- Output is ASCII. Each line ends with `\n`.
- The system prints the line `OS boot ok` after boot completes.
- Then it prints the prompt `os> ` (no newline after it).
- Input lines end with `\r` or `\n`.
- After a command finishes, the system prints `os> ` again.
- No command output may contain the text `os> ` or the word `panic` on
  success.
- Wave 1 commands:
  - `gate-run <name>`: start a new domain from `/gate/<name>` with a
    Console write handle, and send its output to the serial console.
    Wait for the domain to exit before the next prompt.
  - `poweroff`: halt the machine. QEMU exits with code 0.
  - Unknown command: print `unknown command: <line>`, then the prompt.

## Gate

`gate/wave1.sh` checks the wave 1 contract. `gate/wave2.sh` checks the
wave 2 additions (capability syscalls, file system, network stub and
recovery). Only the Verifier edits those files.
