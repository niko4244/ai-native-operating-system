#![no_std]
#![no_main]
//! Wave 1 gate: IPC driver. Domain A (receiver).
//! Spawns peer domain B, receives 10000 messages, checks order and values,
//! computes the XOR digest, and prints the PASS lines.

use abi::*;
use core::panic::PanicInfo;

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    exit(101)
}

const COUNT: u32 = 10000;

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start(_arg: u64) -> ! {
    let (send_h, recv_h) = match channel_create() {
        Ok(h) => h,
        Err(_) => {
            print("FAIL gate.ipc.channel\n");
            exit(1);
        }
    };

    let peer = spawn(b"/peer/ipc", COUNT as u64, send_h, 0);

    let mut buf = [0u8; 64];
    let mut count: u32 = 0;
    let mut digest: u32 = 0;
    let mut order_ok = true;

    while count < COUNT {
        match recv(recv_h, &mut buf) {
            Ok((len, kind)) => {
                if kind != MSG_KIND_TEST || len != 8 {
                    order_ok = false;
                    continue;
                }
                let seq = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
                let val = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
                let want = seq.wrapping_mul(1103515245).wrapping_add(12345) & 0x7fff_ffff;
                if seq != count || val != want {
                    order_ok = false;
                }
                digest ^= val;
                count += 1;
            }
            Err(e) => {
                if e == ERR_CLOSED {
                    break;
                }
                order_ok = false;
                break;
            }
        }
    }

    let st = if peer >= 0 { wait(peer as u64) } else { -1 };

    if count == COUNT {
        print("PASS gate.ipc.recv 10000\n");
    } else {
        print("FAIL gate.ipc.recv ");
        print_u64(count as u64);
        print("\n");
    }

    if order_ok && count == COUNT {
        print("PASS gate.ipc.order\n");
    } else {
        print("FAIL gate.ipc.order\n");
    }

    if count == COUNT && st == 0 {
        print("PASS gate.ipc.no-loss\n");
    } else {
        print("FAIL gate.ipc.no-loss\n");
    }

    if count == COUNT && order_ok {
        print("PASS gate.ipc.digest ");
    } else {
        print("FAIL gate.ipc.digest ");
    }
    print_hex8(digest);
    print("\n");
    exit(0);
}
