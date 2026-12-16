#![no_std]
#![no_main]
//! Wave 2 gate: recovery check after a forced stop during writes.
//! Handles: 1 = Console, 2 = BlockDevice.

use abi::*;
use core::panic::PanicInfo;

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    exit(101)
}

const BLK: u64 = 2;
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

    match fs_mount(BLK) {
        Ok(g) if g >= 1 => print("PASS gate.fs.recover.mount\n"),
        _ => {
            print("FAIL gate.fs.recover.mount\n");
            exit(1);
        }
    }

    let mut file_ok = false;
    match fs_read(BLK, b"file", &mut out) {
        Ok(n) if eq(&out[..n], &V2) => file_ok = true,
        _ => {}
    }

    let mut stress_ok = false;
    match fs_read(BLK, b"stress", &mut out) {
        Ok(8) => {
            let mut v: u64 = 0;
            let mut i = 0;
            while i < 8 {
                v |= (out[i] as u64) << (i * 8);
                i += 1;
            }
            if v >= 1 && v <= 100000 {
                stress_ok = true;
            }
        }
        _ => {}
    }

    if file_ok && stress_ok {
        print("PASS gate.fs.recover.data\n");
    } else {
        print("FAIL gate.fs.recover.data\n");
    }

    if fs_verify(BLK) == 0 {
        print("PASS gate.fs.recover.verify\n");
    } else {
        print("FAIL gate.fs.recover.verify\n");
    }

    let mut all_ok = true;
    let mut i = 0u32;
    while i < 46 {
        let name = [b'f', b'0' + (i / 10) as u8, b'0' + (i % 10) as u8];
        if fs_write(BLK, &name, b"x") != 0 {
            all_ok = false;
            break;
        }
        i += 1;
    }
    if all_ok && fs_write(BLK, b"full", b"x") == ERR_NO_SPACE {
        print("PASS gate.fs.recover.full\n");
    } else {
        print("FAIL gate.fs.recover.full\n");
    }

    exit(0);
}
