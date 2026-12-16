# Contract 3 - Inter-process communication (IPC)

Status: approved. Owner: Orchestrator.
Only the Orchestrator changes this file.

## Purpose

Channels are the only way domains talk to each other and to system
services. Services are domains. A syscall is not part of this contract.

## Channel and endpoint

- A channel has two endpoints. Each endpoint is a handle with the Send
  right on one side and the Receive right on the other side.
- A channel holds a fixed number of messages, set when it is created.
- Messages on one channel arrive in send order.
- A send that returned `Ok` is delivered unless the receiver closes its
  endpoint before it reads the message. Messages already in the queue
  stay readable after the sender closes.

## Message format

Header, 8 bytes, little endian:

| Offset | Size | Field   | Rule                          |
|--------|------|---------|-------------------------------|
| 0      | 1    | version | must be 1                     |
| 1      | 1    | kind    | caller-defined, 0..=255       |
| 2      | 2    | flags   | must be 0 in wave 1           |
| 4      | 4    | length  | payload bytes, 0..=4096       |

`MAX_PAYLOAD = 4096`. Total message size = 8 + length.
One handle may travel with a message. It is not part of the byte header.

## Interface

```rust
pub struct Endpoint(pub Handle);
pub struct Message { pub kind: u8, pub payload: Vec<u8> }
pub struct Received { pub msg: Message, pub attached: Option<Handle> }

pub trait IpcApi {
    fn create_channel(&mut self, capacity: usize)
        -> Result<(Endpoint, Endpoint), IpcError>;
    fn send(&mut self, to: Endpoint, msg: &Message, attach: Option<Handle>)
        -> Result<(), IpcError>;
    fn try_send(&mut self, to: Endpoint, msg: &Message, attach: Option<Handle>)
        -> Result<(), IpcError>;
    fn recv(&mut self, from: Endpoint) -> Result<Received, IpcError>;
    fn try_recv(&mut self, from: Endpoint) -> Result<Received, IpcError>;
    fn close(&mut self, endpoint: Endpoint);
}
```

## Rules

1. `send` blocks while the queue is full. `try_send` returns `WouldBlock`.
2. `recv` blocks while the queue is empty. `try_recv` returns `WouldBlock`.
3. The kernel checks the header before delivery: `version == 1`,
   `flags == 0`, `length <= 4096`. A bad message is refused with
   `InvalidMessage` and is not delivered.
   Wave 1/2 status: the syscall takes `kind` and payload bytes separately
   and enforces `length <= 4096`. The 8-byte header check is not
   implemented yet; see `PLAN.md` for the user/verifier blocker.
4. The `kind` field is not checked by the kernel. The receiver checks it.
5. The parser is bounds checked. Any byte pattern is either valid or a
   clean error. The parser must never panic. Fuzzing runs in wave 7.
6. A message carries data or handles, never raw addresses.
7. `attached` carries a handle only when the sender holds the Grant
   right on it (contract 4). The receiver gets only the rights the
   sender held. Wave 2 implements this through `send_attach` and
   `recv_attach`.
8. `close` wakes any blocked peer. A blocked `recv` returns `Closed`
   when the queue is empty and the peer is closed.

## Errors

`Closed`, `WouldBlock`, `TooLarge`, `InvalidMessage`, `BadHandle`,
`Denied`, `QueueFull` (from `create_channel` with a bad capacity).

## Gate wire format (wave 1)

Used by `/gate/ipc`. Messages have `kind = 1` and an 8-byte payload:

- bytes 0..4: `seq`, a u32, little endian
- bytes 4..8: `value`, a u32, little endian

Sender sends `seq = i` for `i` from 0 to 9999 with
`value = (i * 1103515245 + 12345) mod 2^31`.
Receiver checks order, recomputes each `value`, and XORs all `value`
fields. The XOR is printed as 8 lowercase hex digits. Expected value:
`512cf050`.
