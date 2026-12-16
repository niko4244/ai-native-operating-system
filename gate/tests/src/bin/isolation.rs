#![no_std]
#![no_main]
//! Wave 1 gate: isolation driver. Domain A.
//! Owns a page, spawns peer domain B with the page address and a send handle.
//! B must fault when it reads A's page. A checks its own page and B's exit.

use abi::*;
use core::panic::PanicInfo;

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    exit(101)
}

const MARKER: u64 = 0x1234_5678_9ABC_DEF0;

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start(_arg: u64) -> ! {
    let page = match mem_alloc() {
        Ok(p) => p,
        Err(_) => {
            print("FAIL gate.isolation.mem\n");
            exit(1);
        }
    };
    unsafe {
        core::ptr::write_volatile(page as *mut u64, MARKER);
    }

    let (send_h, recv_h) = match channel_create() {
        Ok(h) => h,
        Err(_) => {
            print("FAIL gate.isolation.channel\n");
            exit(1);
        }
    };

    let peer = spawn(b"/peer/isolation", page, send_h, 0);

    let v = unsafe { core::ptr::read_volatile(page as *const u64) };
    if v == MARKER {
        print("PASS gate.isolation.own\n");
    } else {
        print("FAIL gate.isolation.own\n");
    }

    let mut buf = [0u8; 16];
    let st = if peer >= 0 { wait(peer as u64) } else { -1 };
    let got = try_recv(recv_h, &mut buf);

    if st == EXIT_FAULT && got.is_err() {
        print("PASS gate.isolation.deny\n");
    } else {
        print("FAIL gate.isolation.deny\n");
    }
    exit(0);
}
