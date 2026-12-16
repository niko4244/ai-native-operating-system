#![no_std]
#![no_main]
//! Wave 2 API coverage: rights, close, memory regions, channel capacity,
//! try_send, handle attachment, error codes, spawn caps and kill.

use abi::*;
use core::panic::PanicInfo;

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    exit(101)
}

fn pass(name: &str) {
    print("PASS gate.api.");
    print(name);
    print("\n");
}

fn fail(name: &str) {
    print("FAIL gate.api.");
    print(name);
    print("\n");
}

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start(_arg: u64) -> ! {
    const CONSOLE: u64 = 1;

    match rights(CONSOLE) {
        Ok(r) if r == RIGHT_WRITE => pass("rights"),
        _ => fail("rights"),
    }
    match rights(0x7fff_ffff) {
        Err(ERR_BAD_HANDLE) => pass("rights_bad"),
        _ => fail("rights_bad"),
    }

    let region = match mem_region_alloc(8192) {
        Ok(h) => h,
        Err(_) => {
            fail("mem_alloc");
            exit(1);
        }
    };
    let addr = match mem_map(region, 0, 8192) {
        Ok(v) => v,
        Err(_) => {
            fail("mem_map");
            exit(1);
        }
    };
    unsafe {
        core::ptr::write_volatile(addr as *mut u64, 0x1122_3344_5566_7788);
        core::ptr::write_volatile((addr + 4096) as *mut u64, 0x99aa_bbcc_ddee_ff00);
    }
    let v0 = unsafe { core::ptr::read_volatile(addr as *const u64) };
    let v1 = unsafe { core::ptr::read_volatile((addr + 4096) as *const u64) };
    if v0 == 0x1122_3344_5566_7788 && v1 == 0x99aa_bbcc_ddee_ff00 {
        pass("mem_map");
    } else {
        fail("mem_map");
    }
    if mem_unmap(addr, 8192) == 0 {
        pass("mem_unmap");
    } else {
        fail("mem_unmap");
    }
    if rights(region) == Ok(RIGHT_READ | RIGHT_WRITE | RIGHT_GRANT | RIGHT_MANAGE) {
        pass("mem_rights");
    } else {
        fail("mem_rights");
    }
    if close(region) == 0 && rights(region) == Err(ERR_BAD_HANDLE) {
        pass("close");
    } else {
        fail("close");
    }

    let (s1, r1) = match channel_create_capacity(1) {
        Ok(x) => x,
        Err(_) => {
            fail("capacity");
            exit(1);
        }
    };
    if try_send(s1, 1, b"a") == 1 && try_send(s1, 1, b"b") == ERR_WOULD_BLOCK {
        pass("try_send");
    } else {
        fail("try_send");
    }
    let mut buf = [0u8; 32];
    if recv(r1, &mut buf) == Ok((1, 1)) && buf[0] == b'a' {
        pass("capacity");
    } else {
        fail("capacity");
    }
    let old_s1 = s1;
    if close(s1) == 0 && try_send(old_s1, 1, b"x") == ERR_BAD_HANDLE {
        pass("ipc_close");
    } else {
        fail("ipc_close");
    }
    let (s2, r2) = match channel_create() {
        Ok(x) => x,
        Err(_) => {
            fail("generation");
            exit(1);
        }
    };
    if rights(old_s1) == Err(ERR_BAD_HANDLE) && s2 != old_s1 {
        pass("generation");
    } else {
        fail("generation");
    }

    match grant(s2, RIGHT_SEND | RIGHT_RECV, 999) {
        Err(ERR_RIGHTS_AMPLIFICATION) => pass("amplification"),
        _ => fail("amplification"),
    }
    match grant(s2, RIGHT_SEND, 999) {
        Err(ERR_NO_SUCH_DOMAIN) => pass("no_such_domain"),
        _ => fail("no_such_domain"),
    }
    if revoke(CONSOLE, 0) == ERR_DENIED {
        pass("revoke_denied");
    } else {
        fail("revoke_denied");
    }

    let (s3, r3) = match channel_create() {
        Ok(x) => x,
        Err(_) => {
            fail("attach");
            exit(1);
        }
    };
    let mut out = [0u8; 16];
    let attach_res = send_attach(s2, 7, b"hi", s3);
    let mut attached = 0u64;
    match recv_attach(r2, &mut out, &mut attached) {
        Ok((2, 7))
            if attach_res == 2
                && attached != 0
                && rights(attached) == Ok(RIGHT_SEND | RIGHT_GRANT | RIGHT_MANAGE) =>
        {
            pass("attach")
        }
        _ => fail("attach"),
    }
    if try_send(attached, 9, b"z") == 1 {
        match try_recv(r3, &mut out) {
            Ok((1, 9)) if out[0] == b'z' => pass("attach_use"),
            _ => fail("attach_use"),
        }
    } else {
        fail("attach_use");
    }
    let _ = close(s2);
    let _ = close(r2);
    let _ = close(s3);
    let _ = close(r3);

    let child = spawn_caps(b"/peer/api", 0, &[]);
    if child >= 0 {
        let k = kill(child as u64);
        let st = wait(child as u64);
        if k == 0 && st == EXIT_FAULT {
            pass("kill");
        } else {
            fail("kill");
        }
    } else {
        fail("kill");
    }

    exit(0);
}
