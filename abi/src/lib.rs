#![no_std]
//! Shared ABI: syscall numbers, error codes, rights, and user-side wrappers.

pub const MAX_PAYLOAD: usize = 4096;

// Syscall numbers. rax = number, rdi/rsi/rdx/r10/r8/r9 = arguments.
// Return: rax = result (negative i64 on error), rdx = second result.
pub const SYS_CONSOLE_WRITE: u64 = 1;
pub const SYS_CONSOLE_TRY_READ: u64 = 2;
pub const SYS_EXIT: u64 = 3;
pub const SYS_YIELD: u64 = 4;
pub const SYS_SPAWN: u64 = 5;
pub const SYS_WAIT: u64 = 6;
pub const SYS_CHANNEL_CREATE: u64 = 7;
pub const SYS_SEND: u64 = 8;
pub const SYS_RECV: u64 = 9;
pub const SYS_TRY_RECV: u64 = 10;
pub const SYS_MEM_ALLOC: u64 = 11;
pub const SYS_POWEROFF: u64 = 12;
pub const SYS_GRANT: u64 = 13;
pub const SYS_RESTRICT: u64 = 14;
pub const SYS_REVOKE: u64 = 15;
pub const SYS_FS_FORMAT: u64 = 16;
pub const SYS_FS_MOUNT: u64 = 17;
pub const SYS_FS_WRITE: u64 = 18;
pub const SYS_FS_READ: u64 = 19;
pub const SYS_FS_SNAPSHOT: u64 = 20;
pub const SYS_FS_READ_SNAPSHOT: u64 = 21;
pub const SYS_FS_STAT: u64 = 22;
pub const SYS_FS_VERIFY: u64 = 23;
pub const SYS_BLK_READ: u64 = 24;
pub const SYS_BLK_WRITE: u64 = 25;
pub const SYS_NET_TX: u64 = 26;
pub const SYS_NET_RX: u64 = 27;
pub const SYS_SLEEP_TICKS: u64 = 28;
pub const SYS_RIGHTS: u64 = 29;
pub const SYS_KILL: u64 = 30;
pub const SYS_TRY_SEND: u64 = 31;
pub const SYS_CLOSE: u64 = 32;
pub const SYS_MEM_REGION_ALLOC: u64 = 33;
pub const SYS_MEM_MAP: u64 = 34;
pub const SYS_MEM_UNMAP: u64 = 35;
pub const SYS_SPAWN_CAPS: u64 = 36;
pub const SYS_NET_MAC: u64 = 37;

// Error codes, returned in rax as two's complement (negative i64).
pub const ERR_DENIED: i64 = -1;
pub const ERR_BAD_HANDLE: i64 = -2;
pub const ERR_INVALID: i64 = -3;
pub const ERR_WOULD_BLOCK: i64 = -4;
pub const ERR_CLOSED: i64 = -5;
pub const ERR_NOT_FOUND: i64 = -6;
pub const ERR_NO_MEM: i64 = -7;
pub const ERR_CORRUPT: i64 = -8;
pub const ERR_NO_FS: i64 = -9;
pub const ERR_NO_SPACE: i64 = -10;
pub const ERR_IO: i64 = -11;
pub const ERR_WRONG_OBJECT: i64 = -12;
pub const ERR_RIGHTS_AMPLIFICATION: i64 = -13;
pub const ERR_NO_SUCH_DOMAIN: i64 = -14;

// Rights bits for handles.
pub const RIGHT_WRITE: u64 = 1;
pub const RIGHT_SPAWN: u64 = 2;
pub const RIGHT_SEND: u64 = 4;
pub const RIGHT_RECV: u64 = 8;
pub const RIGHT_GRANT: u64 = 16;
pub const RIGHT_MANAGE: u64 = 32;
pub const RIGHT_READ: u64 = 64;

// Exit status for a domain killed by a fault.
pub const EXIT_FAULT: i64 = 0xDEAD;

// Message kind used by the wave 1 gate programs.
pub const MSG_KIND_TEST: u8 = 1;

#[inline(always)]
pub unsafe fn syscall6(
    nr: u64,
    a1: u64,
    a2: u64,
    a3: u64,
    a4: u64,
    a5: u64,
    a6: u64,
) -> (i64, u64) {
    let rax: u64;
    let rdx: u64;
    core::arch::asm!(
        "int 0x80",
        inlateout("rax") nr => rax,
        in("rdi") a1,
        in("rsi") a2,
        inlateout("rdx") a3 => rdx,
        in("r10") a4,
        in("r8") a5,
        in("r9") a6,
    );
    (rax as i64, rdx)
}

#[inline(always)]
pub unsafe fn syscall5(nr: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64) -> (i64, u64) {
    syscall6(nr, a1, a2, a3, a4, a5, 0)
}

pub fn console_write(bytes: &[u8]) -> i64 {
    unsafe { syscall5(SYS_CONSOLE_WRITE, bytes.as_ptr() as u64, bytes.len() as u64, 0, 0, 0).0 }
}

pub fn console_try_read() -> i64 {
    unsafe { syscall5(SYS_CONSOLE_TRY_READ, 0, 0, 0, 0, 0).0 }
}

pub fn exit(code: i64) -> ! {
    unsafe {
        syscall5(SYS_EXIT, code as u64, 0, 0, 0, 0);
    }
    loop {}
}

pub fn yield_now() {
    unsafe {
        syscall5(SYS_YIELD, 0, 0, 0, 0, 0);
    }
}

pub fn spawn(name: &[u8], arg: u64, cap0: u64, cap1: u64) -> i64 {
    unsafe { syscall5(SYS_SPAWN, name.as_ptr() as u64, name.len() as u64, arg, cap0, cap1).0 }
}

pub fn spawn3(name: &[u8], arg: u64, cap0: u64, cap1: u64, cap2: u64) -> i64 {
    unsafe {
        syscall6(
            SYS_SPAWN,
            name.as_ptr() as u64,
            name.len() as u64,
            arg,
            cap0,
            cap1,
            cap2,
        )
        .0
    }
}

pub fn wait(id: u64) -> i64 {
    unsafe { syscall5(SYS_WAIT, id, 0, 0, 0, 0).0 }
}

pub fn channel_create() -> Result<(u64, u64), i64> {
    let (r, h2) = unsafe { syscall5(SYS_CHANNEL_CREATE, 0, 0, 0, 0, 0) };
    if r < 0 {
        Err(r)
    } else {
        Ok((r as u64, h2))
    }
}

pub fn channel_create_capacity(cap: usize) -> Result<(u64, u64), i64> {
    let (r, h2) = unsafe { syscall5(SYS_CHANNEL_CREATE, cap as u64, 0, 0, 0, 0) };
    if r < 0 {
        Err(r)
    } else {
        Ok((r as u64, h2))
    }
}

pub fn send(handle: u64, kind: u8, payload: &[u8]) -> i64 {
    unsafe {
        syscall5(
            SYS_SEND,
            handle,
            kind as u64,
            payload.as_ptr() as u64,
            payload.len() as u64,
            0,
        )
        .0
    }
}

pub fn send_attach(handle: u64, kind: u8, payload: &[u8], attach: u64) -> i64 {
    unsafe {
        syscall6(
            SYS_SEND,
            handle,
            kind as u64,
            payload.as_ptr() as u64,
            payload.len() as u64,
            attach,
            0,
        )
        .0
    }
}

pub fn try_send(handle: u64, kind: u8, payload: &[u8]) -> i64 {
    unsafe {
        syscall5(
            SYS_TRY_SEND,
            handle,
            kind as u64,
            payload.as_ptr() as u64,
            payload.len() as u64,
            0,
        )
        .0
    }
}

pub fn recv(handle: u64, buf: &mut [u8]) -> Result<(usize, u8), i64> {
    let (r, k) = unsafe { syscall5(SYS_RECV, handle, buf.as_mut_ptr() as u64, buf.len() as u64, 0, 0) };
    if r < 0 {
        Err(r)
    } else {
        Ok((r as usize, k as u8))
    }
}

pub fn try_recv(handle: u64, buf: &mut [u8]) -> Result<(usize, u8), i64> {
    let (r, k) =
        unsafe { syscall5(SYS_TRY_RECV, handle, buf.as_mut_ptr() as u64, buf.len() as u64, 0, 0) };
    if r < 0 {
        Err(r)
    } else {
        Ok((r as usize, k as u8))
    }
}

pub fn recv_attach(handle: u64, buf: &mut [u8], attached: &mut u64) -> Result<(usize, u8), i64> {
    let (r, k) = unsafe {
        syscall5(
            SYS_RECV,
            handle,
            buf.as_mut_ptr() as u64,
            buf.len() as u64,
            attached as *mut u64 as u64,
            0,
        )
    };
    if r < 0 {
        Err(r)
    } else {
        Ok((r as usize, k as u8))
    }
}

pub fn try_recv_attach(handle: u64, buf: &mut [u8], attached: &mut u64) -> Result<(usize, u8), i64> {
    let (r, k) = unsafe {
        syscall5(
            SYS_TRY_RECV,
            handle,
            buf.as_mut_ptr() as u64,
            buf.len() as u64,
            attached as *mut u64 as u64,
            0,
        )
    };
    if r < 0 {
        Err(r)
    } else {
        Ok((r as usize, k as u8))
    }
}

pub fn mem_alloc() -> Result<u64, i64> {
    let (r, _) = unsafe { syscall5(SYS_MEM_ALLOC, 0, 0, 0, 0, 0) };
    if r < 0 {
        Err(r)
    } else {
        Ok(r as u64)
    }
}

pub fn mem_region_alloc(size: usize) -> Result<u64, i64> {
    let (r, _) = unsafe { syscall5(SYS_MEM_REGION_ALLOC, size as u64, 0, 0, 0, 0) };
    if r < 0 {
        Err(r)
    } else {
        Ok(r as u64)
    }
}

pub fn mem_map(region: u64, offset: usize, len: usize) -> Result<u64, i64> {
    let (r, _) = unsafe {
        syscall5(SYS_MEM_MAP, region, offset as u64, len as u64, 0, 0)
    };
    if r < 0 {
        Err(r)
    } else {
        Ok(r as u64)
    }
}

pub fn mem_unmap(addr: u64, len: usize) -> i64 {
    unsafe { syscall5(SYS_MEM_UNMAP, addr, len as u64, 0, 0, 0).0 }
}

pub fn poweroff() -> ! {
    unsafe {
        syscall5(SYS_POWEROFF, 0, 0, 0, 0, 0);
    }
    loop {}
}

pub fn grant(handle: u64, rights: u64, to_domain: u64) -> Result<u64, i64> {
    let (r, _) = unsafe { syscall5(SYS_GRANT, handle, rights, to_domain, 0, 0) };
    if r < 0 {
        Err(r)
    } else {
        Ok(r as u64)
    }
}

pub fn restrict(handle: u64, keep_rights: u64) -> i64 {
    unsafe { syscall5(SYS_RESTRICT, handle, keep_rights, 0, 0, 0).0 }
}

pub fn revoke(handle_in_target: u64, target_domain: u64) -> i64 {
    unsafe { syscall5(SYS_REVOKE, handle_in_target, target_domain, 0, 0, 0).0 }
}

pub fn fs_format(blk: u64) -> i64 {
    unsafe { syscall5(SYS_FS_FORMAT, blk, 0, 0, 0, 0).0 }
}

pub fn fs_mount(blk: u64) -> Result<u64, i64> {
    let (r, _) = unsafe { syscall5(SYS_FS_MOUNT, blk, 0, 0, 0, 0) };
    if r < 0 {
        Err(r)
    } else {
        Ok(r as u64)
    }
}

pub fn fs_write(blk: u64, name: &[u8], data: &[u8]) -> i64 {
    unsafe {
        syscall6(
            SYS_FS_WRITE,
            blk,
            name.as_ptr() as u64,
            name.len() as u64,
            data.as_ptr() as u64,
            data.len() as u64,
            0,
        )
        .0
    }
}

pub fn fs_read(blk: u64, name: &[u8], out: &mut [u8]) -> Result<usize, i64> {
    let (r, _) = unsafe {
        syscall6(
            SYS_FS_READ,
            blk,
            name.as_ptr() as u64,
            name.len() as u64,
            out.as_mut_ptr() as u64,
            out.len() as u64,
            0,
        )
    };
    if r < 0 {
        Err(r)
    } else {
        Ok(r as usize)
    }
}

pub fn fs_snapshot(blk: u64) -> Result<u64, i64> {
    let (r, _) = unsafe { syscall5(SYS_FS_SNAPSHOT, blk, 0, 0, 0, 0) };
    if r < 0 {
        Err(r)
    } else {
        Ok(r as u64)
    }
}

pub fn fs_read_snapshot(blk: u64, snap: u64, name: &[u8], out: &mut [u8]) -> Result<usize, i64> {
    let (r, _) = unsafe {
        syscall6(
            SYS_FS_READ_SNAPSHOT,
            blk,
            snap,
            name.as_ptr() as u64,
            name.len() as u64,
            out.as_mut_ptr() as u64,
            out.len() as u64,
        )
    };
    if r < 0 {
        Err(r)
    } else {
        Ok(r as usize)
    }
}

pub fn fs_stat(blk: u64, name: &[u8]) -> Result<u64, i64> {
    let (r, _) = unsafe { syscall5(SYS_FS_STAT, blk, name.as_ptr() as u64, name.len() as u64, 0, 0) };
    if r < 0 {
        Err(r)
    } else {
        Ok(r as u64)
    }
}

pub fn fs_verify(blk: u64) -> i64 {
    unsafe { syscall5(SYS_FS_VERIFY, blk, 0, 0, 0, 0).0 }
}

pub fn blk_read(blk: u64, sector: u64, buf: &mut [u8]) -> i64 {
    unsafe { syscall5(SYS_BLK_READ, blk, sector, buf.as_mut_ptr() as u64, buf.len() as u64, 0).0 }
}

pub fn blk_write(blk: u64, sector: u64, buf: &[u8]) -> i64 {
    unsafe { syscall5(SYS_BLK_WRITE, blk, sector, buf.as_ptr() as u64, buf.len() as u64, 0).0 }
}

pub fn net_tx(handle: u64, frame: &[u8]) -> i64 {
    unsafe { syscall5(SYS_NET_TX, handle, frame.as_ptr() as u64, frame.len() as u64, 0, 0).0 }
}

pub fn net_rx(handle: u64, out: &mut [u8]) -> Result<usize, i64> {
    let (r, _) = unsafe { syscall5(SYS_NET_RX, handle, out.as_mut_ptr() as u64, out.len() as u64, 0, 0) };
    if r < 0 {
        Err(r)
    } else {
        Ok(r as usize)
    }
}

pub fn net_mac(handle: u64, out: &mut [u8; 6]) -> i64 {
    unsafe { syscall5(SYS_NET_MAC, handle, out.as_mut_ptr() as u64, 0, 0, 0).0 }
}

pub fn sleep_ticks(ticks: u64) -> i64 {
    unsafe { syscall5(SYS_SLEEP_TICKS, ticks, 0, 0, 0, 0).0 }
}

pub fn rights(handle: u64) -> Result<u64, i64> {
    let (r, _) = unsafe { syscall5(SYS_RIGHTS, handle, 0, 0, 0, 0) };
    if r < 0 {
        Err(r)
    } else {
        Ok(r as u64)
    }
}

pub fn kill(id: u64) -> i64 {
    unsafe { syscall5(SYS_KILL, id, 0, 0, 0, 0).0 }
}

pub fn close(handle: u64) -> i64 {
    unsafe { syscall5(SYS_CLOSE, handle, 0, 0, 0, 0).0 }
}

pub fn spawn_caps(name: &[u8], arg: u64, caps: &[u64]) -> i64 {
    unsafe {
        syscall5(
            SYS_SPAWN_CAPS,
            name.as_ptr() as u64,
            name.len() as u64,
            arg,
            caps.as_ptr() as u64,
            caps.len() as u64,
        )
        .0
    }
}

pub fn print(s: &str) {
    console_write(s.as_bytes());
}

pub fn print_u64(mut v: u64) {
    let mut buf = [0u8; 20];
    let mut i = 20;
    if v == 0 {
        console_write(b"0");
        return;
    }
    while v > 0 {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    console_write(&buf[i..]);
}

pub fn print_hex8(v: u32) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = [0u8; 8];
    let mut i = 0;
    while i < 8 {
        out[i] = HEX[((v >> (28 - i * 4)) & 0xF) as usize];
        i += 1;
    }
    console_write(&out);
}
