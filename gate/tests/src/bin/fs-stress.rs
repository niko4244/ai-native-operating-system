#![no_std]
#![no_main]
//! Wave 2 gate: crash stress. Writes a counter file in a loop until the gate
//! kills QEMU. Handles: 1 = Console, 2 = BlockDevice.

use abi::*;
use core::panic::PanicInfo;

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    exit(101)
}

const BLK: u64 = 2;

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start(_arg: u64) -> ! {
    if fs_mount(BLK).is_err() {
        print("gate.stress.mountfail\n");
        exit(1);
    }
    print("gate.stress.ready\n");

    let mut i: u64 = 1;
    while i <= 100000 {
        let payload = [
            i as u8,
            (i >> 8) as u8,
            (i >> 16) as u8,
            (i >> 24) as u8,
            (i >> 32) as u8,
            (i >> 40) as u8,
            (i >> 48) as u8,
            (i >> 56) as u8,
        ];
        let r = fs_write(BLK, b"stress", &payload);
        if r < 0 {
            break;
        }
        sleep_ticks(1);
        i += 1;
    }
    print("gate.stress.end\n");
    loop {
        yield_now();
    }
}
