#![no_std]
#![no_main]
//! Wave 2 gate: capability peer. Domain B.
//! Handles: 1 = Console, 2 = control receive endpoint (recv_x), 3 = reply send endpoint.

use abi::*;
use core::panic::PanicInfo;

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    exit(101)
}

const CONSOLE: u64 = 1;
const RECV_X: u64 = 2;
const SEND_Y: u64 = 3;

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start(_arg: u64) -> ! {
    const _: () = assert!(CONSOLE != 0);
    let mut buf = [0u8; 64];

    let _ = send(SEND_Y, 2, b"ready");

    // Command 1: send on a receive-only handle must be refused and logged.
    match recv(RECV_X, &mut buf) {
        Ok((n, _)) if n == 1 && buf[0] == 1 => {
            let r = send(RECV_X, MSG_KIND_TEST, b"x");
            if r == ERR_DENIED {
                print("PASS gate.cap.deny\n");
            } else {
                print("FAIL gate.cap.deny\n");
            }
        }
        _ => print("FAIL gate.cap.deny\n"),
    }
    let _ = send(SEND_Y, 2, b"ack");

    // Command 2: send through the granted handle.
    let mut h_new = 0u64;
    match recv(RECV_X, &mut buf) {
        Ok((n, _)) if n == 9 && buf[0] == 2 => {
            let mut a = [0u8; 8];
            let mut i = 0;
            while i < 8 {
                a[i] = buf[1 + i];
                i += 1;
            }
            h_new = u64::from_le_bytes(a);
        }
        _ => {}
    }
    if h_new != 0 {
        let r = send(h_new, MSG_KIND_TEST, b"g");
        if r == 1 && send(SEND_Y, 2, b"ack") > 0 {
            print("PASS gate.cap.grant\n");
        } else {
            print("FAIL gate.cap.grant\n");
            let _ = send(SEND_Y, 2, b"ack");
        }
    } else {
        print("FAIL gate.cap.grant\n");
        let _ = send(SEND_Y, 2, b"ack");
    }

    // Command 3: the handle was revoked, so use must fail with BadHandle.
    match recv(RECV_X, &mut buf) {
        Ok((n, _)) if n == 1 && buf[0] == 3 => {
            let r = send(h_new, MSG_KIND_TEST, b"x");
            if r == ERR_BAD_HANDLE {
                print("PASS gate.cap.revoke\n");
            } else {
                print("FAIL gate.cap.revoke\n");
            }
        }
        _ => print("FAIL gate.cap.revoke\n"),
    }
    let _ = send(SEND_Y, 2, b"ack");

    // Command 4: restrict drops all rights, then recv must be refused.
    match recv(RECV_X, &mut buf) {
        Ok((n, _)) if n == 1 && buf[0] == 4 => {
            let r = restrict(RECV_X, 0);
            let rr = recv(RECV_X, &mut buf);
            if r == 0 && rr == Err(ERR_DENIED) {
                print("PASS gate.cap.restrict\n");
            } else {
                print("FAIL gate.cap.restrict\n");
            }
        }
        _ => print("FAIL gate.cap.restrict\n"),
    }
    let _ = send(SEND_Y, 2, b"ack");

    exit(0);
}
