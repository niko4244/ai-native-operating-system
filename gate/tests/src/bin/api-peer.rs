#![no_std]
#![no_main]
//! Wave 2 gate: leaf peer for the API driver. Runs until it is killed.

use abi::*;
use core::panic::PanicInfo;

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    loop {
        yield_now();
    }
}

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start(_arg: u64) -> ! {
    loop {
        yield_now();
    }
}
