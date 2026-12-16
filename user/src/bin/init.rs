#![no_std]
#![no_main]
//! Init domain: prints the console prompt and runs wave 1 console commands.

use abi::*;
use core::panic::PanicInfo;

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    exit(101)
}

const CONSOLE_HANDLE: u64 = 1;
const LINE_MAX: usize = 127;
static mut LINE: [u8; LINE_MAX + 1] = [0; LINE_MAX + 1];
static mut PATH: [u8; 64] = [0; 64];

fn is_name(a: &[u8], b: &[u8]) -> bool {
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
    print("OS boot ok\n");

    loop {
        print("os> ");
        let mut len = 0usize;
        loop {
            let c = console_try_read();
            if c < 0 {
                yield_now();
                continue;
            }
            let b = c as u8;
            if b == b'\r' || b == b'\n' {
                if len == 0 {
                    continue;
                }
                break;
            }
            if len < LINE_MAX {
                unsafe {
                    LINE[len] = b;
                }
                len += 1;
            }
        }
        let line = unsafe { &LINE[..len] };
        console_write(line);
        print("\n");

        if line == b"poweroff" {
            poweroff();
        }

        if line.starts_with(b"gate-run ") {
            let name = &line[9..];
            let prefix = b"/gate/";
            unsafe {
                let mut i = 0;
                while i < prefix.len() {
                    PATH[i] = prefix[i];
                    i += 1;
                }
                let mut j = 0;
                while j < name.len() && i < 64 {
                    PATH[i] = name[j];
                    i += 1;
                    j += 1;
                }
                let short = &PATH[6..i];
                let cap1: u64;
                let cap2: u64;
                if is_name(short, b"fs") || is_name(short, b"fs-stress") || is_name(short, b"fs-recover") {
                    cap1 = 3; // BlockDevice
                    cap2 = 0;
                } else if is_name(short, b"net") {
                    cap1 = 4; // NetDevice 0
                    cap2 = 5; // NetDevice 1
                } else {
                    cap1 = 0;
                    cap2 = 0;
                }
                let child = spawn3(&PATH[..i], 0, CONSOLE_HANDLE, cap1, cap2);
                if child >= 0 {
                    wait(child as u64);
                } else {
                    print("spawn failed\n");
                }
            }
        } else if line != b"poweroff" {
            print("unknown command: ");
            console_write(line);
            print("\n");
        }
    }
}
