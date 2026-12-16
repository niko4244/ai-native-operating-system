#![no_std]
#![no_main]
//! Wave 1 gate: isolation peer. Domain B.
//! Tries to read domain A's page. That load must fault.
//! If it does not fault, B reports the value to A, which fails the test.

use abi::*;
use core::panic::PanicInfo;

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    exit(101)
}

const SEND_CAP: u64 = 1;

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start(addr: u64) -> ! {
    let v = unsafe { core::ptr::read_volatile(addr as *const u64) };
    let payload = [
        v as u8,
        (v >> 8) as u8,
        (v >> 16) as u8,
        (v >> 24) as u8,
        (v >> 32) as u8,
        (v >> 40) as u8,
        (v >> 48) as u8,
        (v >> 56) as u8,
    ];
    send(SEND_CAP, MSG_KIND_TEST, &payload);
    exit(0);
}
