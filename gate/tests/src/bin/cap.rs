#![no_std]
#![no_main]
//! Wave 2 gate: capability driver. Domain A.
//! Spawns /peer/cap with Console, a control receive endpoint and a reply send
//! endpoint. Drives deny, grant, revoke and restrict checks.

use abi::*;
use core::panic::PanicInfo;

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    exit(101)
}

const CONSOLE: u64 = 1;

fn ack(ch: u64, buf: &mut [u8]) -> bool {
    match recv(ch, buf) {
        Ok((n, _)) if n == 3 && buf[0] == b'a' && buf[1] == b'c' && buf[2] == b'k' => true,
        _ => false,
    }
}

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start(_arg: u64) -> ! {
    let mut buf = [0u8; 64];

    // X: A -> B control, Y: B -> A replies
    let (send_x, recv_x) = match channel_create() {
        Ok(h) => h,
        Err(_) => {
            print("FAIL gate.cap.setup\n");
            exit(1);
        }
    };
    let (send_y, recv_y) = match channel_create() {
        Ok(h) => h,
        Err(_) => {
            print("FAIL gate.cap.setup\n");
            exit(1);
        }
    };

    let peer = spawn3(b"/peer/cap", 0, CONSOLE, recv_x, send_y);
    if peer < 0 {
        print("FAIL gate.cap.spawn\n");
        exit(1);
    }

    // Wait for ready
    match recv(recv_y, &mut buf) {
        Ok((n, _)) if n == 5 && buf[0] == b'r' && buf[1] == b'e' && buf[2] == b'a' && buf[3] == b'd' && buf[4] == b'y' => {}
        _ => {
            print("FAIL gate.cap.ready\n");
        }
    }

    // 1. deny
    send(send_x, 3, &[1]);
    if !ack(recv_y, &mut buf) {
        print("FAIL gate.cap.ack1\n");
    }

    // 2. grant: new channel Z, grant its send side to the peer
    let (send_z, recv_z) = match channel_create() {
        Ok(h) => h,
        Err(_) => {
            print("FAIL gate.cap.chan_z\n");
            exit(1);
        }
    };
    let h_new = match grant(send_z, RIGHT_SEND, peer as u64) {
        Ok(h) => h,
        Err(_) => {
            print("FAIL gate.cap.grant_call\n");
            exit(1);
        }
    };
    let mut cmd = [0u8; 9];
    cmd[0] = 2;
    let b = h_new.to_le_bytes();
    let mut i = 0;
    while i < 8 {
        cmd[1 + i] = b[i];
        i += 1;
    }
    send(send_x, 3, &cmd);
    if !ack(recv_y, &mut buf) {
        print("FAIL gate.cap.ack2\n");
    }
    // The peer sent through the granted handle into channel Z
    match try_recv(recv_z, &mut buf) {
        Ok((n, _)) if n == 1 && buf[0] == b'g' => {}
        _ => print("FAIL gate.cap.recv_z\n"),
    }

    // 3. revoke the granted handle in the peer
    if revoke(h_new, peer as u64) != 0 {
        print("FAIL gate.cap.revoke_call\n");
    }
    send(send_x, 3, &[3]);
    if !ack(recv_y, &mut buf) {
        print("FAIL gate.cap.ack3\n");
    }

    // 4. restrict (last: the peer drops all rights on recv_x)
    send(send_x, 3, &[4]);
    if !ack(recv_y, &mut buf) {
        print("FAIL gate.cap.ack4\n");
    }

    wait(peer as u64);
    exit(0);
}
