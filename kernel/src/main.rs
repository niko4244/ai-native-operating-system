#![no_std]
#![no_main]
#![allow(static_mut_refs)]
#![allow(dead_code)]

mod asm;
mod fs;
mod hw;
mod mem;
mod proc;
mod programs;
mod virtio;

use core::panic::PanicInfo;

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    unsafe {
        hw::serial_write_str("\nKERNEL PANIC: ");
        if let Some(loc) = info.location() {
            hw::serial_write_str(loc.file());
            hw::serial_write_str(":");
            hw::serial_write_u64(loc.line() as u64);
        }
        hw::serial_write_str("\n");
        hw::halt_forever();
    }
}

#[no_mangle]
pub extern "C" fn kmain() -> ! {
    unsafe {
        hw::serial_init();
        hw::init();
        mem::init();
        virtio::init();
        proc::init();
    }
    unsafe { hw::halt_forever() }
}
