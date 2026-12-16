# Contract 7 - Packages and atomic updates

Status: approved. Owner: Orchestrator.
Only the Orchestrator changes this file.

## Purpose

Define how an application is packaged, how it installs with limited
rights, and how system updates install, sign and roll back.

## Package format (v1)

A package is an archive with three parts:

1. `manifest`: canonical bytes, signed with Ed25519.
2. `payload`: the application files.
3. `signature`: Ed25519 signature over the manifest bytes.

Manifest fields:

- `format=1`
- `name`: lowercase `a-z`, `0-9`, `-`, 1..=32 bytes
- `version`: `major.minor.patch`
- `key_id`: the publisher key that signed it
- `payload_hash`: SHA-256 of the payload bytes
- `entry`: the file to start
- `capabilities`: the handles and rights the app asks for
- `actions`: action names the app registers (contract 5), with schemas

The install tool checks the signature, the hash and the field limits
before it starts the app. A bad signature or a bad hash rejects the
package and keeps the system unchanged.

## Install rules

1. Unpack and start each app in a new domain with only its listed
   capabilities.
2. No package gets Kernel, Loader, `Manage` or `Grant` rights.
3. Each new action is registered with the broker. Policy default is
   `deny` until the user adds a rule. The user must see the list of new
   actions and capabilities before the install completes.
4. An app domain fault stops only that app. The service manager
   restarts it up to a limit, then reports it as failed.

## System update

- The system image has two slots, A and B. The bootloader boots the
  active slot.
- A separate small area holds: the active slot, the next-boot slot, the
  boot counter and the update manifest. The bootloader checks the
  manifest signature before it uses the next-boot slot.
- Update steps:
  1. Download or read the update image.
  2. Check its signature and hash. If bad: stop, keep current slot.
  3. Write the image to the inactive slot.
  4. Read back and check the hash again.
  5. Set next-boot slot and reset the boot counter.
  6. Ask the user to reboot.
- The old slot is never touched during a normal update, so rollback
  needs no copy.

## Boot and rollback

1. Bootloader reads the active slot and starts it.
2. Bootloader increases the boot counter before it starts the kernel.
3. The system prints `OS boot ok` and starts its services, then writes
   `boot ok` and resets the counter to 0.
4. If the counter reaches 3, the bootloader starts the other slot and
   marks it active. The failed update is kept for inspection.

## Errors

`BadSignature`, `BadHash`, `BadManifest`, `NoSpace`, `WriteFailed`,
`RolledBack`.

## Gate (wave 5)

- A signed package installs; its app runs with only its listed rights.
- A package with a bad signature is rejected; the system stays unchanged.
- An update that fails after step 3 rolls back to the old slot after
  three failed boots.
