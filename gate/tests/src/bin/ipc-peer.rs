#![no_std]
#![no_main]
//! Wave 1 gate: IPC peer. Domain B (sender).
//! Sends COUNT messages of kind 1 with payload (seq: u32, value: u32),
//! value = (seq * 1103515245 + 12345) mod 2^31.

use abi::*;
use core::panic::PanicInfo;

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    exit(101)
}

const SEND_CAP: u64 = 1;

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start(count: u64) -> ! {
    let n = count as u32;
    let mut i: u32 = 0;
    while i < n {
        let val = i.wrapping_mul(1103515245).wrapping_add(12345) & 0x7fff_ffff;
        let payload = [
            i as u8,
            (i >> 8) as u8,
            (i >> 16) as u8,
            (i >> 24) as u8,
            val as u8,
            (val >> 8) as u8,
            (val >> 16) as u8,
            (val >> 24) as u8,
        ];
        let r = send(SEND_CAP, MSG_KIND_TEST, &payload);
        if r < 0 {
            exit(2);
        }
        i += 1;
    }
    exit(0);
}
