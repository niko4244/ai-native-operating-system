#![no_std]
#![no_main]
//! Wave 2 gate: network stub round trip.
//! Handles: 1 = Console, 2 = NetDevice 0, 3 = NetDevice 1.
//! Sends one raw Ethernet frame on device 0 and receives it on device 1
//! through a QEMU hub.

use abi::*;
use core::panic::PanicInfo;

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    exit(101)
}

const NET0: u64 = 2;
const NET1: u64 = 3;
const FRAME_LEN: usize = 60;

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
    let mut frame = [0u8; FRAME_LEN];
    let mut i = 0;
    while i < 6 {
        frame[i] = 0xFF; // broadcast destination
        i += 1;
    }
    frame[6] = 0x02;
    frame[7] = 0x00;
    frame[8] = 0x00;
    frame[9] = 0x00;
    frame[10] = 0x00;
    frame[11] = 0x01;
    frame[12] = 0x88; // test ethertype
    frame[13] = 0xB5;
    let mut j = 14;
    while j < FRAME_LEN {
        frame[j] = 0x40 + (j as u8);
        j += 1;
    }

    let mut out = [0u8; 2048];
    let mut sent = false;
    let mut tries = 0u32;

    while tries < 200000 {
        if !sent {
            if net_tx(NET0, &frame) != FRAME_LEN as i64 {
                print("FAIL gate.net.tx\n");
                exit(1);
            }
            sent = true;
        }
        match net_rx(NET1, &mut out) {
            Ok(n) => {
                if n == FRAME_LEN && eq(&out[..n], &frame) {
                    print("PASS gate.net.roundtrip\n");
                    let mut extra = [0u8; 64];
                    match net_rx(NET1, &mut extra) {
                        Err(ERR_WOULD_BLOCK) => print("PASS gate.net.empty\n"),
                        _ => print("FAIL gate.net.empty\n"),
                    }
                    let mut mac = [0u8; 6];
                    if net_mac(NET0, &mut mac) == 0
                        && (mac[0] | mac[1] | mac[2] | mac[3] | mac[4] | mac[5]) != 0
                    {
                        print("PASS gate.net.mac\n");
                    } else {
                        print("FAIL gate.net.mac\n");
                    }
                    if restrict(NET0, 0) == 0 && net_tx(NET0, &frame) == ERR_DENIED {
                        print("PASS gate.net.deny\n");
                    } else {
                        print("FAIL gate.net.deny\n");
                    }
                } else {
                    print("FAIL gate.net.roundtrip\n");
                }
                exit(0);
            }
            Err(ERR_WOULD_BLOCK) => {
                yield_now();
            }
            Err(_) => {
                print("FAIL gate.net.roundtrip\n");
                exit(1);
            }
        }
        tries += 1;
    }
    print("FAIL gate.net.roundtrip\n");
    exit(1);
}
