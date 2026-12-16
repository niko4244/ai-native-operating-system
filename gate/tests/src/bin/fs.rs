#![no_std]
#![no_main]
//! Wave 2 gate: file system driver.
//! Handles: 1 = Console, 2 = BlockDevice.
//! Checks format, write, snapshots (copy-on-write) and checksum detection.

use abi::*;
use core::panic::PanicInfo;

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    exit(101)
}

const BLK: u64 = 2;

static V1: [u8; 24] = [0x11; 24];
static V2: [u8; 24] = [0x22; 24];

fn eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start(_arg: u64) -> ! {
    let mut out = [0u8; 64];

    if fs_format(BLK) != 0 {
        print("FAIL gate.fs.format\n");
        exit(1);
    }
    match fs_mount(BLK) {
        Ok(1) => {}
        _ => {
            print("FAIL gate.fs.mount\n");
            exit(1);
        }
    }

    if fs_write(BLK, b"file", &V1) != 0 {
        print("FAIL gate.fs.write\n");
        exit(1);
    }
    match fs_read(BLK, b"file", &mut out) {
        Ok(n) if eq(&out[..n], &V1) => print("PASS gate.fs.write\n"),
        _ => print("FAIL gate.fs.write\n"),
    }

    let snap = match fs_snapshot(BLK) {
        Ok(s) => s,
        Err(_) => {
            print("FAIL gate.fs.snapshot\n");
            exit(1);
        }
    };

    if fs_write(BLK, b"file", &V2) != 0 {
        print("FAIL gate.fs.cow\n");
    }
    match fs_read(BLK, b"file", &mut out) {
        Ok(n) if eq(&out[..n], &V2) => print("PASS gate.fs.cow\n"),
        _ => print("FAIL gate.fs.cow\n"),
    }
    match fs_read_snapshot(BLK, snap, b"file", &mut out) {
        Ok(n) if eq(&out[..n], &V1) => print("PASS gate.fs.snapshot\n"),
        _ => print("FAIL gate.fs.snapshot\n"),
    }

    // Corrupt the current data block through the block device, then read.
    let blk = match fs_stat(BLK, b"file") {
        Ok(b) => b,
        Err(_) => {
            print("FAIL gate.fs.checksum\n");
            exit(1);
        }
    };
    let garbage = [0xEEu8; 512];
    if blk_write(BLK, blk * 8, &garbage) != 0 {
        print("FAIL gate.fs.checksum\n");
    } else {
        match fs_read(BLK, b"file", &mut out) {
            Err(ERR_CORRUPT) => print("PASS gate.fs.checksum\n"),
            _ => print("FAIL gate.fs.checksum\n"),
        }
    }

    // Repair the file by writing v2 again; the old snapshot must stay intact.
    if fs_write(BLK, b"file", &V2) != 0 {
        print("FAIL gate.fs.repair\n");
    } else {
        print("PASS gate.fs.repair\n");
    }
    match fs_read_snapshot(BLK, snap, b"file", &mut out) {
        Ok(n) if eq(&out[..n], &V1) => print("PASS gate.fs.snapshot_after_corrupt\n"),
        _ => print("FAIL gate.fs.snapshot_after_corrupt\n"),
    }

    if fs_write(BLK, b"too_long_name_here_xx", &V1) == ERR_INVALID {
        print("PASS gate.fs.bad_name\n");
    } else {
        print("FAIL gate.fs.bad_name\n");
    }
    let big = [0x5Au8; 5000];
    if fs_write(BLK, b"big", &big) == ERR_INVALID {
        print("PASS gate.fs.bad_data\n");
    } else {
        print("FAIL gate.fs.bad_data\n");
    }
    match fs_read_snapshot(BLK, snap.wrapping_add(1_000_000), b"file", &mut out) {
        Err(ERR_NOT_FOUND) => print("PASS gate.fs.bad_snapshot\n"),
        _ => print("FAIL gate.fs.bad_snapshot\n"),
    }
    restrict(BLK, 0);
    if fs_read(BLK, b"file", &mut out) == Err(ERR_DENIED) {
        print("PASS gate.fs.denied\n");
    } else {
        print("FAIL gate.fs.denied\n");
    }

    exit(0);
}
