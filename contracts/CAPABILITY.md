# Contract 4 - Capabilities

Status: approved. Owner: Orchestrator.
Only the Orchestrator changes this file.

## Purpose

Capabilities decide what a domain may do. There is no root user and no
"all rights" mode. A domain starts with no rights. It gets handles only
from the kernel (init) or from another domain.

## Handle

- A handle is an opaque value `Handle(u64)`. Only the kernel reads it.
- A handle names one entry in the handle table of one domain.
- The kernel checks three things on every use: the handle belongs to the
  calling domain, the entry is live, and the right is set.
- A stale, forged or other-domain handle returns `BadHandle`.
- When an entry is revoked or closed, its slot is never reused in a way
  that makes the old value valid again (generation counter).

## Rights

| Right     | Meaning                                              |
|-----------|------------------------------------------------------|
| `Read`    | Map and read a MemoryRegion; read a BlockDevice or NetDevice |
| `Write`   | Map and write to a MemoryRegion; write a BlockDevice or NetDevice |
| `Send`    | Send on a ChannelEndpoint                            |
| `Receive` | Receive from a ChannelEndpoint                       |
| `Grant`   | Pass this handle to another domain                   |
| `Spawn`   | Start a domain from an image (Loader)                |
| `Manage`  | Revoke handles or stop a domain                      |

Wave 2 adds no new right bits. Filesystem syscalls and `blk_read`/`blk_write`
check `Read`/`Write` on the BlockDevice handle. `net_rx` checks `Read` and
`net_tx` checks `Write` on the NetDevice handle. A block flush is done
inside `blk_write`; there is no separate flush syscall or right.

## Object kinds

`ChannelEndpoint`, `MemoryRegion`, `Console`, `Loader`, `Domain`,
`BlockDevice`, `NetDevice`. `Service` is added in a later wave.

## Interface

```rust
pub struct Rights(u32); // bit set of the rights above

pub trait CapabilityApi {
    /// Give a copy of this handle to another domain.
    /// The caller needs Grant. The new rights are a non-zero subset of
    /// the old rights. Returns the new handle value in the target domain.
    fn grant(&mut self, handle: Handle, rights: Rights, to: DomainId)
        -> Result<Handle, CapError>;
    /// Keep only the rights in `keep` on this handle.
    fn restrict(&mut self, handle: Handle, keep: Rights)
        -> Result<(), CapError>;
    /// Revoke a handle in another domain. Requires Manage on a handle of
    /// the same kind and object. All copies derived from the target
    /// handle are revoked too.
    fn revoke(&mut self, handle: Handle, in_domain: DomainId)
        -> Result<(), CapError>;
    /// Return the rights on a live handle of this domain.
    fn rights(&self, handle: Handle) -> Result<Rights, CapError>;
}
```

`rights` returns the rights bit set of a live handle in this domain and
`BadHandle` for a stale or unknown handle. The kernel also checks rights
on each call.

## Rules

1. No amplification: a domain can never pass a right it does not hold,
   and can never pass more rights than it holds.
2. The kernel checks every handle use. User code cannot bypass a check.
3. Wave 1 init starts with two handles: Console (handle 1, `Write`) and
   Loader (handle 2, `Spawn`). Wave 2 adds, when the hardware is present:
   handle 3 = BlockDevice (`Read`, `Write`, `Manage`) and one NetDevice
   handle per NIC (`Read`, `Write`) as handles 4 and 5.
   A child domain gets only the handles in its `caps` list. The kernel
   copies them in order as handles 1, 2, 3 of the child. Gate test
   drivers (`/gate/*`) also get one Loader handle that can start only
   `/gate/*` and `/peer/*` images. Peer test domains (`/peer/*`) get no
   Loader handle.
4. A refused request returns `Denied`. The kernel also writes one line
   to the console log:

   ```
   DENY domain=<id> right=<right> object=<kind> call=<name>
   ```

   The right name is one of `read`, `write`, `read_write`, `send`,
   `receive`, `grant`, `manage`. The AI service (wave 3) holds no
   handle except a channel endpoint to the capability broker.
5. `restrict` keeps only the given rights on the caller's handle:
   `rights &= keep`. `revoke` requires the caller to hold a `Manage`
   handle of the same kind and object as the target handle. It destroys
   the target handle and every handle derived from it by `grant` or by
   a spawn copy. Revoking takes effect immediately for future calls.
6. A handle never crosses a domain boundary except with `grant`, or
   attached to an IPC message from a holder with `Grant`.

## Errors

`BadHandle`, `Denied`, `WrongObject`, `RightsAmplification`,
`NoSuchDomain`. The kernel returns `ERR_BAD_HANDLE`, `ERR_DENIED`,
`ERR_WRONG_OBJECT`, `ERR_RIGHTS_AMPLIFICATION` and `ERR_NO_SUCH_DOMAIN`.

## Gate

- Wave 1: a test domain cannot read another domain's memory.
- Wave 2: the `gate/cap` test checks deny, grant, revoke and restrict,
  and the `DENY` log line. A request after a revoke fails with
  `BadHandle`. The fs and net tests use the BlockDevice and NetDevice
  handles passed by init.
