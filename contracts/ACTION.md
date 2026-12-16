# Contract 5 - Actions (the AI service interface)

Status: approved. Owner: Orchestrator.
Only the Orchestrator changes this file.

## Purpose

An action is the only request the AI service can send. There is no
"run this command" request and no free-form text that reaches the
kernel or a shell. The broker (contract 6) checks each action.

## Action registration

A builder registers an action with the broker:

- `name`: lowercase ASCII `a-z`, `0-9`, `_` and `.`, 1..=64 bytes.
- `params`: a schema of typed fields (`int`, `bool`, `string`, `bytes`),
  each with a size limit. At most 16 fields.
- `requires`: the handles and rights the broker needs to run it.
- `destructive`: if true, a snapshot must exist before the action runs.
- `undo`: the action that reverses it, or `irreversible`.
- `data_classes`: which data classes it accepts (see below).

Actions are registered at build or package-install time. The AI service
cannot create an action. Unknown action names are refused.

## Data classes

- `public` (0): no personal data.
- `internal` (1): user data that stays on the machine.
- `private` (2): secrets and personal files.

## Request

One IPC message of `kind = 2`. Payload:

- byte 0: version, must be 1.
- then zero or more fields: `tag: u8`, `length: u16` (little endian),
  `value: [u8; length]`.

| Tag | Field       | Value                                       |
|-----|-------------|---------------------------------------------|
| 1   | action name | ASCII, 1..=64 bytes (must occur once)      |
| 2   | reason      | UTF-8, 0..=512 bytes (at most once)         |
| 3   | data class  | 1 byte, 0..=2 (must occur once)             |
| 4   | param       | key ASCII, `0x00`, value bytes              |

Rules: at most 16 params. Param keys are unique. Param types and sizes
must match the schema. Unknown tags, duplicate required tags and a total
payload over 4096 bytes are refused with `InvalidRequest`.

## Response

One IPC message of `kind = 3`:

- `Done`: `result` bytes and `undo_id` (or 0 when irreversible).
- `NeedsApproval`: `token`, valid once, for a short time.
- `Refused`: a rule name and a short reason.
- `Failed`: an error name and `undo_id` when a partial change was undone.

## Log

The broker writes one append-only line per request. The AI service
cannot change or delete the log.

```
ACTION time=<utc> domain=<id> model=<name> action=<name> class=<c> decision=<allow|ask|deny|error> result=<ok|fail|refused> undo=<id>
```

## Limits for the AI service

The AI service holds only:
- one channel endpoint to the broker,
- its own memory.

It holds no Console, Loader, BlockDevice, NetDevice or kernel handle.
Model choice is not an AI right: the broker picks the model for each
request from the policy (contract 6).

## Gate (wave 3)

- An action outside policy is refused and logged.
- An action inside policy runs, is logged, and its undo record restores
  the earlier state.
