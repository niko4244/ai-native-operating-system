//! Domains, scheduler, handles, channels and syscalls.

use crate::asm::TrapFrame;
use crate::fs;
use crate::hw;
use crate::mem;
use crate::programs;
use crate::virtio;
use abi::*;
use core::arch::asm;
use core::ptr;

pub const MAX_DOMAINS: usize = 64;
pub const MAX_HANDLES: usize = 32;
pub const MAX_CHANNELS: usize = 8;
pub const MAX_ENDPOINTS: usize = 32;
pub const CHANNEL_CAP: usize = 16;
pub const KSTACK_PAGES: usize = 4;
pub const KSTACK_SIZE: u64 = 0x4000;
pub const USER_IMAGE_BASE: u64 = 0x40000000;
pub const USER_STACK_BASE: u64 = 0x400FC000;
pub const USER_STACK_PAGES: u64 = 4;
pub const USER_STACK_TOP: u64 = 0x40100000;
pub const ANON_BASE: u64 = 0x50000000;
pub const ANON_STRIDE: u64 = 0x100000;
pub const USER_LOW: u64 = 0x40000000;
pub const USER_HIGH: u64 = 0x60000000;

const ST_FREE: u8 = 0;
const ST_RUNNABLE: u8 = 1;
const ST_RUNNING: u8 = 2;
const ST_BLOCKED: u8 = 3;
const ST_ZOMBIE: u8 = 4;

const H_NONE: u8 = 0;
const H_CONSOLE: u8 = 1;
const H_LOADER: u8 = 2;
const H_SEND: u8 = 3;
const H_RECV: u8 = 4;
const H_BLOCK: u8 = 5;
const H_NET: u8 = 6;
const H_MEM: u8 = 7;
const MAX_REGIONS: usize = 32;

const R_WRITE: u32 = 1;
const R_SPAWN: u32 = 2;
const R_SEND: u32 = 4;
const R_RECV: u32 = 8;
const R_GRANT: u32 = 16;
const R_MANAGE: u32 = 32;
const R_READ: u32 = 64;

#[derive(Clone, Copy)]
struct HandleEntry {
    gen: u32,
    kind: u8,
    rights: u32,
    gate_only: bool,
    obj: u64,
    live: bool,
    parent: u64, // 0 = none; else 1 + (gen << 24 | idx << 16 | dom)
}

const EMPTY_HANDLE: HandleEntry = HandleEntry {
    gen: 0,
    kind: H_NONE,
    rights: 0,
    gate_only: false,
    obj: 0,
    live: false,
    parent: 0,
};

#[derive(Clone, Copy)]
struct Msg {
    kind: u8,
    len: u32,
    data: [u8; MAX_PAYLOAD],
    attach_present: bool,
    attach_kind: u8,
    attach_gate_only: bool,
    attach_rights: u32,
    attach_obj: u64,
    attach_parent: u64,
}

const EMPTY_MSG: Msg = Msg {
    kind: 0,
    len: 0,
    data: [0; MAX_PAYLOAD],
    attach_present: false,
    attach_kind: 0,
    attach_gate_only: false,
    attach_rights: 0,
    attach_obj: 0,
    attach_parent: 0,
};

#[derive(Clone, Copy)]
struct Channel {
    used: bool,
    head: usize,
    tail: usize,
    count: usize,
    cap: usize,
    sender_closed: bool,
    receiver_closed: bool,
    sender_waiter: usize,   // 0 = none, else domain id + 1
    receiver_waiter: usize, // 0 = none, else domain id + 1
    msgs: [Msg; CHANNEL_CAP],
}

const EMPTY_CHANNEL: Channel = Channel {
    used: false,
    head: 0,
    tail: 0,
    count: 0,
    cap: 0,
    sender_closed: false,
    receiver_closed: false,
    sender_waiter: 0,
    receiver_waiter: 0,
    msgs: [EMPTY_MSG; CHANNEL_CAP],
};

#[derive(Clone, Copy)]
struct EndpointObj {
    used: bool,
    send_side: bool,
    channel: usize,
    refs: u32,
}

const EMPTY_ENDPOINT: EndpointObj = EndpointObj {
    used: false,
    send_side: false,
    channel: 0,
    refs: 0,
};

#[derive(Clone, Copy)]
struct Region {
    used: bool,
    base: u64,
    pages: u64,
}

const EMPTY_REGION: Region = Region {
    used: false,
    base: 0,
    pages: 0,
};

#[derive(Clone, Copy)]
struct Domain {
    used: bool,
    state: u8,
    parent: usize, // 0 = none, else parent id + 1
    cr3: u64,
    kstack_top: u64,
    kstack_rsp: u64,
    exit_code: i64,
    handles: [HandleEntry; MAX_HANDLES],
    next_anon_off: u64,
    wake_tick: u64,
}

const EMPTY_DOMAIN: Domain = Domain {
    used: false,
    state: ST_FREE,
    parent: 0,
    cr3: 0,
    kstack_top: 0,
    kstack_rsp: 0,
    exit_code: 0,
    handles: [EMPTY_HANDLE; MAX_HANDLES],
    next_anon_off: 0,
    wake_tick: 0,
};

static mut DOMAINS: [Domain; MAX_DOMAINS] = [EMPTY_DOMAIN; MAX_DOMAINS];
static mut CURRENT: usize = 0;
static mut CHANNELS: [Channel; MAX_CHANNELS] = [EMPTY_CHANNEL; MAX_CHANNELS];
static mut ENDPOINTS: [EndpointObj; MAX_ENDPOINTS] = [EMPTY_ENDPOINT; MAX_ENDPOINTS];
static mut REGIONS: [Region; MAX_REGIONS] = [EMPTY_REGION; MAX_REGIONS];
static mut TICKS: u64 = 0;
static mut BOUNCE: [u8; 4096] = [0; 4096];
static mut NET_BOUNCE: [u8; 2048] = [0; 2048];

// ---------------------------------------------------------------------------
// Scheduler
// ---------------------------------------------------------------------------

pub unsafe fn schedule() {
    let cur = CURRENT;
    if DOMAINS[cur].state == ST_RUNNING {
        DOMAINS[cur].state = ST_RUNNABLE;
    }
    let mut i = 1;
    while i <= MAX_DOMAINS {
        let idx = (cur + i) % MAX_DOMAINS;
        if DOMAINS[idx].used && DOMAINS[idx].state == ST_RUNNABLE {
            if idx == cur {
                DOMAINS[cur].state = ST_RUNNING;
                return;
            }
            let old = cur;
            DOMAINS[idx].state = ST_RUNNING;
            CURRENT = idx;
            hw::set_tss_rsp0(DOMAINS[idx].kstack_top);
            mem::write_cr3(DOMAINS[idx].cr3);
            let old_ptr = ptr::addr_of_mut!(DOMAINS[old].kstack_rsp);
            let new_rsp = DOMAINS[idx].kstack_rsp;
            crate::asm::context_switch(old_ptr, new_rsp);
            return;
        }
        i += 1;
    }
    if DOMAINS[cur].used && DOMAINS[cur].state == ST_RUNNING {
        return;
    }
    // Idle. Init is always runnable, so this should not last long.
    loop {
        asm!("sti; hlt");
    }
}

unsafe fn block_current() {
    let cur = CURRENT;
    DOMAINS[cur].state = ST_BLOCKED;
    schedule();
}

unsafe fn wake(id: usize) {
    if id < MAX_DOMAINS && DOMAINS[id].used && DOMAINS[id].state == ST_BLOCKED {
        DOMAINS[id].state = ST_RUNNABLE;
    }
}

unsafe fn wake_sleepers() {
    for i in 0..MAX_DOMAINS {
        if DOMAINS[i].used
            && DOMAINS[i].state == ST_BLOCKED
            && DOMAINS[i].wake_tick != 0
            && TICKS >= DOMAINS[i].wake_tick
        {
            DOMAINS[i].wake_tick = 0;
            wake(i);
        }
    }
}

// ---------------------------------------------------------------------------
// Domains and handles
// ---------------------------------------------------------------------------

unsafe fn write_u64(addr: u64, v: u64) {
    ptr::write_unaligned(addr as *mut u64, v);
}

unsafe fn load_domain(image: &[u8], arg: u64, parent: usize) -> Option<usize> {
    let mut slot = None;
    for i in 0..MAX_DOMAINS {
        if !DOMAINS[i].used {
            slot = Some(i);
            break;
        }
    }
    let id = slot?;

    let pml4 = mem::new_domain_pml4();

    // Code and data of the image at USER_IMAGE_BASE
    let img_len = image.len() as u64;
    let pages = if img_len == 0 { 1 } else { (img_len + 4095) / 4096 };
    for p in 0..pages {
        let frame = mem::alloc_frame();
        let off = (p * 4096) as usize;
        if off < image.len() {
            let n = core::cmp::min(4096, image.len() - off);
            ptr::copy_nonoverlapping(image.as_ptr().add(off), frame as *mut u8, n);
        }
        mem::map_user_page(pml4, USER_IMAGE_BASE + p * 4096, frame, true);
    }

    // User stack
    for p in 0..USER_STACK_PAGES {
        let frame = mem::alloc_frame();
        mem::map_user_page(pml4, USER_STACK_BASE + p * 4096, frame, true);
    }

    // Kernel stack for traps and blocking syscalls
    let kbase = mem::alloc_frames(KSTACK_PAGES);
    let top = kbase + KSTACK_SIZE;

    // Initial kernel stack: context_switch pops 6 regs, returns to trap_exit,
    // then trap_exit pops the TrapFrame and iretqs into ring 3.
    let frame_size = core::mem::size_of::<TrapFrame>() as u64;
    let frame_addr = top - frame_size;
    let ret_slot = frame_addr - 8;
    let sp = ret_slot - 48;
    for k in 0..6u64 {
        write_u64(sp + k * 8, 0);
    }
    write_u64(ret_slot, crate::asm::trap_exit as *const () as usize as u64);

    ptr::write_bytes(frame_addr as *mut u8, 0, frame_size as usize);
    let tf = &mut *(frame_addr as *mut TrapFrame);
    tf.rip = USER_IMAGE_BASE;
    tf.cs = 0x1B;
    tf.rflags = 0x202;
    tf.rsp = USER_STACK_TOP;
    tf.ss = 0x23;
    tf.rdi = arg;

    DOMAINS[id] = EMPTY_DOMAIN;
    DOMAINS[id].used = true;
    DOMAINS[id].state = ST_RUNNABLE;
    DOMAINS[id].parent = parent;
    DOMAINS[id].cr3 = pml4;
    DOMAINS[id].kstack_top = top;
    DOMAINS[id].kstack_rsp = sp;
    DOMAINS[id].exit_code = 0;
    DOMAINS[id].handles = [EMPTY_HANDLE; MAX_HANDLES];
    DOMAINS[id].next_anon_off = 0;
    DOMAINS[id].wake_tick = 0;
    Some(id)
}

unsafe fn add_handle(
    dom: usize,
    kind: u8,
    rights: u32,
    gate_only: bool,
    obj: u64,
    parent: u64,
) -> u64 {
    for i in 0..MAX_HANDLES {
        if !DOMAINS[dom].handles[i].live {
            let gen = DOMAINS[dom].handles[i].gen;
            DOMAINS[dom].handles[i] = HandleEntry {
                gen,
                kind,
                rights,
                gate_only,
                obj,
                live: true,
                parent,
            };
            return ((gen as u64) << 32) | ((i as u64) + 1);
        }
    }
    0
}

fn encode_parent(dom: usize, idx: usize, gen: u32) -> u64 {
    1 + ((gen as u64) << 24) + ((idx as u64) << 16) + (dom as u64)
}

fn kind_name(kind: u8) -> &'static str {
    match kind {
        H_CONSOLE => "Console",
        H_LOADER => "Loader",
        H_SEND => "ChannelSend",
        H_RECV => "ChannelRecv",
        H_BLOCK => "BlockDevice",
        H_NET => "NetDevice",
        H_MEM => "MemoryRegion",
        _ => "Unknown",
    }
}

unsafe fn log_deny(dom: usize, right: &str, kind: u8, call: &str) {
    hw::serial_write_str("DENY domain=");
    hw::serial_write_u64(dom as u64);
    hw::serial_write_str(" right=");
    hw::serial_write_str(right);
    hw::serial_write_str(" object=");
    hw::serial_write_str(kind_name(kind));
    hw::serial_write_str(" call=");
    hw::serial_write_str(call);
    hw::serial_write_str("\n");
}

unsafe fn lookup_raw(dom: usize, h: u64) -> Option<usize> {
    let idx = ((h & 0xFFFF_FFFF) as usize).wrapping_sub(1);
    if idx >= MAX_HANDLES {
        return None;
    }
    let e = &DOMAINS[dom].handles[idx];
    if !e.live || e.gen != (h >> 32) as u32 {
        return None;
    }
    Some(idx)
}

unsafe fn lookup(
    dom: usize,
    h: u64,
    kind: u8,
    rights: u32,
    call: &str,
    right_name: &str,
) -> Result<usize, i64> {
    let idx = lookup_raw(dom, h).ok_or(ERR_BAD_HANDLE)?;
    let e = &DOMAINS[dom].handles[idx];
    if e.kind != kind {
        log_deny(dom, right_name, e.kind, call);
        if (e.rights & rights) != rights {
            return Err(ERR_DENIED);
        }
        return Err(ERR_WRONG_OBJECT);
    }
    if (e.rights & rights) != rights {
        log_deny(dom, right_name, e.kind, call);
        return Err(ERR_DENIED);
    }
    Ok(idx)
}

unsafe fn has_right(dom: usize, kind: u8, rights: u32) -> bool {
    for i in 0..MAX_HANDLES {
        let e = &DOMAINS[dom].handles[i];
        if e.live && e.kind == kind && (e.rights & rights) != 0 {
            return true;
        }
    }
    false
}

/// Copies one handle from `src` to `dst`. Returns the new handle value.
unsafe fn handle_copy(src: usize, h: u64, dst: usize) -> Option<u64> {
    let idx = lookup_raw(src, h)?;
    let e = DOMAINS[src].handles[idx];
    if (e.kind == H_SEND || e.kind == H_RECV) && e.obj < MAX_ENDPOINTS as u64 {
        ENDPOINTS[e.obj as usize].refs += 1;
    }
    let parent = encode_parent(src, idx, e.gen);
    let newh = add_handle(dst, e.kind, e.rights, e.gate_only, e.obj, parent);
    if newh == 0 {
        return None;
    }
    Some(newh)
}

/// Drops one handle entry and releases endpoint references.
unsafe fn destroy_handle(dom: usize, i: usize) {
    let e = DOMAINS[dom].handles[i];
    if !e.live {
        return;
    }
    DOMAINS[dom].handles[i].live = false;
    DOMAINS[dom].handles[i].gen = e.gen.wrapping_add(1);
    DOMAINS[dom].handles[i].parent = 0;
    if e.kind == H_SEND || e.kind == H_RECV {
        let oi = e.obj as usize;
        ENDPOINTS[oi].refs = ENDPOINTS[oi].refs.saturating_sub(1);
        if ENDPOINTS[oi].refs == 0 {
            let ci = ENDPOINTS[oi].channel;
            let send_side = ENDPOINTS[oi].send_side;
            ENDPOINTS[oi].used = false;
            if send_side {
                CHANNELS[ci].sender_closed = true;
                let w = CHANNELS[ci].receiver_waiter;
                if w != 0 {
                    CHANNELS[ci].receiver_waiter = 0;
                    wake(w - 1);
                }
            } else {
                CHANNELS[ci].receiver_closed = true;
                let w = CHANNELS[ci].sender_waiter;
                if w != 0 {
                    CHANNELS[ci].sender_waiter = 0;
                    wake(w - 1);
                }
            }
        }
    }
}

unsafe fn close_handles(dom: usize) {
    for i in 0..MAX_HANDLES {
        if DOMAINS[dom].handles[i].live {
            destroy_handle(dom, i);
        }
    }
}

unsafe fn user_range_ok(dom: usize, ptr: u64, len: u64) -> bool {
    if len == 0 {
        return true;
    }
    let end = match ptr.checked_add(len) {
        Some(e) => e,
        None => return false,
    };
    if ptr < USER_LOW || end > USER_HIGH {
        return false;
    }
    let cr3 = DOMAINS[dom].cr3;
    let mut va = ptr & !0xFFF;
    while va < end {
        if mem::translate_user(cr3, va).is_none() {
            return false;
        }
        va += 4096;
    }
    true
}

// ---------------------------------------------------------------------------
// Syscalls
// ---------------------------------------------------------------------------

unsafe fn sys_console_write(ptr: u64, len: u64) -> i64 {
    let cur = CURRENT;
    if !has_right(cur, H_CONSOLE, R_WRITE) {
        return ERR_DENIED;
    }
    if len > 65536 || !user_range_ok(cur, ptr, len) {
        return ERR_INVALID;
    }
    let data = core::slice::from_raw_parts(ptr as *const u8, len as usize);
    for &b in data {
        hw::serial_write_byte(b);
    }
    len as i64
}

unsafe fn sys_console_try_read() -> i64 {
    let cur = CURRENT;
    if !has_right(cur, H_CONSOLE, R_WRITE) {
        return ERR_DENIED;
    }
    match hw::serial_try_read() {
        Some(b) => b as i64,
        None => ERR_WOULD_BLOCK,
    }
}

unsafe fn finish_current(code: i64) -> ! {
    let cur = CURRENT;
    close_handles(cur);
    DOMAINS[cur].exit_code = code;
    DOMAINS[cur].state = ST_ZOMBIE;
    let p = DOMAINS[cur].parent;
    if p != 0 {
        wake(p - 1);
    }
    loop {
        schedule();
    }
}

unsafe fn sys_exit(code: i64) -> ! {
    finish_current(code)
}

unsafe fn do_spawn(
    name_ptr: u64,
    name_len: u64,
    arg: u64,
    caps: &[u64],
) -> i64 {
    let cur = CURRENT;

    let mut loader: Option<bool> = None;
    for i in 0..MAX_HANDLES {
        let e = &DOMAINS[cur].handles[i];
        if e.live && e.kind == H_LOADER && (e.rights & R_SPAWN) != 0 {
            loader = Some(e.gate_only);
            break;
        }
    }
    let gate_only = match loader {
        Some(g) => g,
        None => return ERR_DENIED,
    };

    if name_len == 0 || name_len > 64 {
        return ERR_INVALID;
    }
    if !user_range_ok(cur, name_ptr, name_len) {
        return ERR_INVALID;
    }
    let name = core::slice::from_raw_parts(name_ptr as *const u8, name_len as usize);

    if gate_only && !(name.starts_with(b"/gate/") || name.starts_with(b"/peer/")) {
        return ERR_DENIED;
    }
    let image = match programs::lookup(name) {
        Some(i) => i,
        None => return ERR_NOT_FOUND,
    };
    for &h in caps {
        if h != 0 && lookup_raw(cur, h).is_none() {
            return ERR_BAD_HANDLE;
        }
    }

    let id = match load_domain(image, arg, cur + 1) {
        Some(i) => i,
        None => return ERR_NO_MEM,
    };
    for &h in caps {
        if h != 0 && handle_copy(cur, h, id).is_none() {
            return ERR_NO_MEM;
        }
    }
    // Gate test drivers get one gate-scoped Loader handle. Leaf peers do not.
    if name.starts_with(b"/gate/") {
        add_handle(id, H_LOADER, R_SPAWN, true, 0, 0);
    }
    id as i64
}

unsafe fn sys_spawn(
    name_ptr: u64,
    name_len: u64,
    arg: u64,
    cap0: u64,
    cap1: u64,
    cap2: u64,
) -> i64 {
    let caps = [cap0, cap1, cap2];
    do_spawn(name_ptr, name_len, arg, &caps)
}

unsafe fn sys_spawn_caps(
    name_ptr: u64,
    name_len: u64,
    arg: u64,
    caps_ptr: u64,
    cap_count: u64,
) -> i64 {
    if cap_count > MAX_HANDLES as u64 {
        return ERR_INVALID;
    }
    if cap_count > 0 && !user_range_ok(CURRENT, caps_ptr, cap_count * 8) {
        return ERR_INVALID;
    }
    let mut caps = [0u64; MAX_HANDLES];
    let mut i = 0usize;
    while i < cap_count as usize {
        let h = ptr::read_unaligned((caps_ptr as *const u64).add(i));
        if lookup_raw(CURRENT, h).is_none() {
            return ERR_BAD_HANDLE;
        }
        caps[i] = h;
        i += 1;
    }
    do_spawn(name_ptr, name_len, arg, &caps[..cap_count as usize])
}

unsafe fn sys_kill(id: u64) -> i64 {
    let cur = CURRENT;
    let target = id as usize;
    if target >= MAX_DOMAINS || !DOMAINS[target].used {
        return ERR_NO_SUCH_DOMAIN;
    }
    if DOMAINS[target].parent != cur + 1 {
        return ERR_DENIED;
    }
    if DOMAINS[target].state == ST_ZOMBIE {
        return 0;
    }
    close_handles(target);
    DOMAINS[target].exit_code = EXIT_FAULT;
    DOMAINS[target].state = ST_ZOMBIE;
    wake(cur);
    0
}

unsafe fn sys_wait(child: u64) -> i64 {
    let cur = CURRENT;
    let id = child as usize;
    if id >= MAX_DOMAINS || !DOMAINS[id].used || DOMAINS[id].parent != cur + 1 {
        return ERR_INVALID;
    }
    loop {
        if DOMAINS[id].state == ST_ZOMBIE {
            let code = DOMAINS[id].exit_code;
            DOMAINS[id].used = false;
            DOMAINS[id].state = ST_FREE;
            return code;
        }
        block_current();
    }
}

unsafe fn sys_channel_create(capacity: u64) -> (i64, u64) {
    let cur = CURRENT;
    if capacity > CHANNEL_CAP as u64 {
        return (ERR_INVALID, 0);
    }
    let cap = if capacity == 0 { CHANNEL_CAP } else { capacity as usize };
    let mut ch = None;
    for i in 0..MAX_CHANNELS {
        if !CHANNELS[i].used {
            ch = Some(i);
            break;
        }
    }
    let ci = match ch {
        Some(i) => i,
        None => return (ERR_NO_MEM, 0),
    };
    let mut e1 = None;
    let mut e2 = None;
    for i in 0..MAX_ENDPOINTS {
        if !ENDPOINTS[i].used {
            if e1.is_none() {
                e1 = Some(i);
            } else {
                e2 = Some(i);
                break;
            }
        }
    }
    let (e1, e2) = match (e1, e2) {
        (Some(a), Some(b)) => (a, b),
        _ => return (ERR_NO_MEM, 0),
    };
    CHANNELS[ci] = EMPTY_CHANNEL;
    CHANNELS[ci].used = true;
    CHANNELS[ci].cap = cap;
    ENDPOINTS[e1] = EndpointObj {
        used: true,
        send_side: true,
        channel: ci,
        refs: 1,
    };
    ENDPOINTS[e2] = EndpointObj {
        used: true,
        send_side: false,
        channel: ci,
        refs: 1,
    };
    let h_send = add_handle(cur, H_SEND, R_SEND | R_GRANT | R_MANAGE, false, e1 as u64, 0);
    let h_recv = add_handle(cur, H_RECV, R_RECV | R_GRANT | R_MANAGE, false, e2 as u64, 0);
    if h_send == 0 || h_recv == 0 {
        return (ERR_NO_MEM, 0);
    }
    (h_send as i64, h_recv)
}

unsafe fn wake_sender(ci: usize) {
    let w = CHANNELS[ci].sender_waiter;
    if w != 0 {
        CHANNELS[ci].sender_waiter = 0;
        wake(w - 1);
    }
}

unsafe fn sys_send(handle: u64, kind: u8, ptr: u64, len: u64, attach: u64, blocking: bool) -> i64 {
    let cur = CURRENT;
    let hi = match lookup(cur, handle, H_SEND, R_SEND, "send", "send") {
        Ok(i) => i,
        Err(e) => return e,
    };
    let obj = DOMAINS[cur].handles[hi].obj as usize;
    let ci = ENDPOINTS[obj].channel;

    if len > MAX_PAYLOAD as u64 {
        return ERR_INVALID;
    }
    if len > 0 && !user_range_ok(cur, ptr, len) {
        return ERR_INVALID;
    }

    let mut attach_kind = 0u8;
    let mut attach_gate_only = false;
    let mut attach_rights = 0u32;
    let mut attach_obj = 0u64;
    let mut attach_parent = 0u64;
    if attach != 0 {
        let ai = match lookup_raw(cur, attach) {
            Some(i) => i,
            None => return ERR_BAD_HANDLE,
        };
        let ae = DOMAINS[cur].handles[ai];
        if (ae.rights & R_GRANT) == 0 {
            log_deny(cur, "grant", ae.kind, "send");
            return ERR_DENIED;
        }
        attach_kind = ae.kind;
        attach_gate_only = ae.gate_only;
        attach_rights = ae.rights;
        attach_obj = ae.obj;
        attach_parent = encode_parent(cur, ai, ae.gen);
    }

    let cap = CHANNELS[ci].cap;
    loop {
        if CHANNELS[ci].receiver_closed {
            return ERR_CLOSED;
        }
        if CHANNELS[ci].count < cap {
            let tail = CHANNELS[ci].tail;
            let m = &mut CHANNELS[ci].msgs[tail];
            m.kind = kind;
            m.len = len as u32;
            if len > 0 {
                ptr::copy_nonoverlapping(ptr as *const u8, m.data.as_mut_ptr(), len as usize);
            }
            if attach != 0 {
                m.attach_present = true;
                m.attach_kind = attach_kind;
                m.attach_gate_only = attach_gate_only;
                m.attach_rights = attach_rights;
                m.attach_obj = attach_obj;
                m.attach_parent = attach_parent;
                if (attach_kind == H_SEND || attach_kind == H_RECV)
                    && (attach_obj as usize) < MAX_ENDPOINTS
                {
                    ENDPOINTS[attach_obj as usize].refs += 1;
                }
            } else {
                m.attach_present = false;
            }
            CHANNELS[ci].tail = (tail + 1) % cap;
            CHANNELS[ci].count += 1;
            let w = CHANNELS[ci].receiver_waiter;
            if w != 0 {
                CHANNELS[ci].receiver_waiter = 0;
                wake(w - 1);
            }
            return len as i64;
        }
        if !blocking {
            return ERR_WOULD_BLOCK;
        }
        CHANNELS[ci].sender_waiter = cur + 1;
        block_current();
    }
}

unsafe fn sys_recv(
    handle: u64,
    out_ptr: u64,
    out_len: u64,
    attach_out: u64,
    blocking: bool,
) -> (i64, u64) {
    let cur = CURRENT;
    let call = if blocking { "recv" } else { "try_recv" };
    let hi = match lookup(cur, handle, H_RECV, R_RECV, call, "receive") {
        Ok(i) => i,
        Err(e) => return (e, 0),
    };
    let obj = DOMAINS[cur].handles[hi].obj as usize;
    let ci = ENDPOINTS[obj].channel;

    let cap = core::cmp::min(out_len, MAX_PAYLOAD as u64);
    if cap > 0 && !user_range_ok(cur, out_ptr, cap) {
        return (ERR_INVALID, 0);
    }
    if attach_out != 0 && !user_range_ok(cur, attach_out, 8) {
        return (ERR_INVALID, 0);
    }

    loop {
        if CHANNELS[ci].count > 0 {
            let head = CHANNELS[ci].head;
            let mlen = CHANNELS[ci].msgs[head].len as usize;
            let mkind = CHANNELS[ci].msgs[head].kind;
            let has_attach = CHANNELS[ci].msgs[head].attach_present;
            let akind = CHANNELS[ci].msgs[head].attach_kind;
            let aonly = CHANNELS[ci].msgs[head].attach_gate_only;
            let arights = CHANNELS[ci].msgs[head].attach_rights;
            let aobj = CHANNELS[ci].msgs[head].attach_obj;
            let aparent = CHANNELS[ci].msgs[head].attach_parent;
            let ccap = CHANNELS[ci].cap;
            if mlen > cap as usize {
                CHANNELS[ci].head = (head + 1) % ccap;
                CHANNELS[ci].count -= 1;
                if has_attach
                    && (akind == H_SEND || akind == H_RECV)
                    && (aobj as usize) < MAX_ENDPOINTS
                {
                    ENDPOINTS[aobj as usize].refs =
                        ENDPOINTS[aobj as usize].refs.saturating_sub(1);
                }
                wake_sender(ci);
                return (ERR_INVALID, 0);
            }
            if mlen > 0 {
                ptr::copy_nonoverlapping(
                    CHANNELS[ci].msgs[head].data.as_ptr(),
                    out_ptr as *mut u8,
                    mlen,
                );
            }
            let mut attached_val = 0u64;
            if has_attach {
                let nh = add_handle(cur, akind, arights, aonly, aobj, aparent);
                if nh == 0 {
                    if (akind == H_SEND || akind == H_RECV)
                        && (aobj as usize) < MAX_ENDPOINTS
                    {
                        ENDPOINTS[aobj as usize].refs =
                            ENDPOINTS[aobj as usize].refs.saturating_sub(1);
                    }
                    CHANNELS[ci].head = (head + 1) % ccap;
                    CHANNELS[ci].count -= 1;
                    wake_sender(ci);
                    return (ERR_NO_MEM, 0);
                }
                attached_val = nh;
            }
            CHANNELS[ci].msgs[head].attach_present = false;
            CHANNELS[ci].head = (head + 1) % ccap;
            CHANNELS[ci].count -= 1;
            wake_sender(ci);
            if attach_out != 0 {
                write_u64(attach_out, attached_val);
            }
            return (mlen as i64, mkind as u64);
        }
        if CHANNELS[ci].sender_closed {
            return (ERR_CLOSED, 0);
        }
        if !blocking {
            return (ERR_WOULD_BLOCK, 0);
        }
        CHANNELS[ci].receiver_waiter = cur + 1;
        block_current();
    }
}

unsafe fn sys_mem_alloc() -> i64 {
    let cur = CURRENT;
    let off = DOMAINS[cur].next_anon_off;
    if off >= ANON_STRIDE {
        return ERR_NO_MEM;
    }
    let va = ANON_BASE + (cur as u64) * ANON_STRIDE + off;
    DOMAINS[cur].next_anon_off = off + 4096;
    let frame = mem::alloc_frame();
    mem::map_user_page(DOMAINS[cur].cr3, va, frame, true);
    va as i64
}

unsafe fn sys_mem_region_alloc(size: u64) -> i64 {
    let cur = CURRENT;
    if size == 0 {
        return ERR_INVALID;
    }
    let pages = (size + 4095) / 4096;
    if pages > (ANON_STRIDE / 4096) {
        return ERR_NO_MEM;
    }
    let mut slot = None;
    for i in 0..MAX_REGIONS {
        if !REGIONS[i].used {
            slot = Some(i);
            break;
        }
    }
    let ri = match slot {
        Some(i) => i,
        None => return ERR_NO_MEM,
    };
    let base = mem::alloc_frames(pages as usize);
    REGIONS[ri] = Region {
        used: true,
        base,
        pages,
    };
    let h = add_handle(
        cur,
        H_MEM,
        R_READ | R_WRITE | R_GRANT | R_MANAGE,
        false,
        ri as u64,
        0,
    );
    if h == 0 {
        REGIONS[ri].used = false;
        return ERR_NO_MEM;
    }
    h as i64
}

unsafe fn sys_mem_map(handle: u64, offset: u64, len: u64) -> i64 {
    let cur = CURRENT;
    let hi = match lookup(cur, handle, H_MEM, R_READ, "mem_map", "read") {
        Ok(i) => i,
        Err(e) => return e,
    };
    if offset % 4096 != 0 || len == 0 || len % 4096 != 0 {
        return ERR_INVALID;
    }
    let e = DOMAINS[cur].handles[hi];
    let ri = e.obj as usize;
    if ri >= MAX_REGIONS || !REGIONS[ri].used {
        return ERR_BAD_HANDLE;
    }
    let reg = REGIONS[ri];
    let total = match reg.pages.checked_mul(4096) {
        Some(t) => t,
        None => return ERR_INVALID,
    };
    let end = match offset.checked_add(len) {
        Some(x) => x,
        None => return ERR_INVALID,
    };
    if end > total {
        return ERR_INVALID;
    }
    let off = DOMAINS[cur].next_anon_off;
    if off.checked_add(len).map_or(true, |v| v > ANON_STRIDE) {
        return ERR_NO_MEM;
    }
    let va = ANON_BASE + (cur as u64) * ANON_STRIDE + off;
    let writable = (e.rights & R_WRITE) != 0;
    let mut i = 0u64;
    while i < len {
        mem::map_user_page(DOMAINS[cur].cr3, va + i, reg.base + offset + i, writable);
        i += 4096;
    }
    DOMAINS[cur].next_anon_off = off + len;
    mem::write_cr3(DOMAINS[cur].cr3);
    va as i64
}

unsafe fn sys_mem_unmap(addr: u64, len: u64) -> i64 {
    let cur = CURRENT;
    if addr % 4096 != 0 || len == 0 || len % 4096 != 0 {
        return ERR_INVALID;
    }
    let end = match addr.checked_add(len) {
        Some(x) => x,
        None => return ERR_INVALID,
    };
    if addr < USER_LOW || end > USER_HIGH {
        return ERR_INVALID;
    }
    let mut va = addr;
    while va < end {
        mem::unmap_user_page(DOMAINS[cur].cr3, va);
        va += 4096;
    }
    mem::write_cr3(DOMAINS[cur].cr3);
    0
}

unsafe fn sys_rights(handle: u64) -> i64 {
    let cur = CURRENT;
    match lookup_raw(cur, handle) {
        Some(i) => DOMAINS[cur].handles[i].rights as i64,
        None => ERR_BAD_HANDLE,
    }
}

unsafe fn sys_close(handle: u64) -> i64 {
    let cur = CURRENT;
    let i = match lookup_raw(cur, handle) {
        Some(i) => i,
        None => return ERR_BAD_HANDLE,
    };
    destroy_handle(cur, i);
    0
}

unsafe fn sys_grant(handle: u64, rights: u64, to_domain: u64) -> i64 {
    let cur = CURRENT;
    let hi = match lookup_raw(cur, handle) {
        Some(i) => i,
        None => return ERR_BAD_HANDLE,
    };
    let e = DOMAINS[cur].handles[hi];
    let req = rights as u32;
    if (e.rights & R_GRANT) == 0 {
        log_deny(cur, "grant", e.kind, "grant");
        return ERR_DENIED;
    }
    if req == 0 || (req & !e.rights) != 0 {
        log_deny(cur, "grant", e.kind, "grant");
        return ERR_RIGHTS_AMPLIFICATION;
    }
    let target = to_domain as usize;
    if target >= MAX_DOMAINS || !DOMAINS[target].used {
        return ERR_NO_SUCH_DOMAIN;
    }
    if target == cur {
        return ERR_INVALID;
    }
    let is_ep = (e.kind == H_SEND || e.kind == H_RECV) && (e.obj as usize) < MAX_ENDPOINTS;
    if is_ep {
        ENDPOINTS[e.obj as usize].refs += 1;
    }
    let parent = encode_parent(cur, hi, e.gen);
    let nh = add_handle(target, e.kind, req, e.gate_only, e.obj, parent);
    if nh == 0 {
        if is_ep {
            ENDPOINTS[e.obj as usize].refs = ENDPOINTS[e.obj as usize].refs.saturating_sub(1);
        }
        return ERR_NO_MEM;
    }
    nh as i64
}

unsafe fn sys_restrict(handle: u64, keep: u64) -> i64 {
    let cur = CURRENT;
    let hi = match lookup_raw(cur, handle) {
        Some(i) => i,
        None => return ERR_BAD_HANDLE,
    };
    DOMAINS[cur].handles[hi].rights &= keep as u32;
    0
}

unsafe fn revoke_recursive(dom: usize, idx: usize) {
    let e = DOMAINS[dom].handles[idx];
    if !e.live {
        return;
    }
    let tag = encode_parent(dom, idx, e.gen);
    for d in 0..MAX_DOMAINS {
        if !DOMAINS[d].used {
            continue;
        }
        for i in 0..MAX_HANDLES {
            if DOMAINS[d].handles[i].live && DOMAINS[d].handles[i].parent == tag {
                revoke_recursive(d, i);
            }
        }
    }
    destroy_handle(dom, idx);
}

unsafe fn sys_revoke(handle_in_target: u64, target_domain: u64) -> i64 {
    let cur = CURRENT;
    let target = target_domain as usize;
    if target >= MAX_DOMAINS || !DOMAINS[target].used {
        return ERR_NO_SUCH_DOMAIN;
    }
    let idx = match lookup_raw(target, handle_in_target) {
        Some(i) => i,
        None => return ERR_BAD_HANDLE,
    };
    let e = DOMAINS[target].handles[idx];
    let mut ok = false;
    for i in 0..MAX_HANDLES {
        let c = DOMAINS[cur].handles[i];
        if c.live && c.kind == e.kind && c.obj == e.obj && (c.rights & R_MANAGE) != 0 {
            ok = true;
            break;
        }
    }
    if !ok {
        log_deny(cur, "manage", e.kind, "revoke");
        return ERR_DENIED;
    }
    revoke_recursive(target, idx);
    0
}

unsafe fn sys_fs_format(h: u64) -> i64 {
    if let Err(e) = lookup(CURRENT, h, H_BLOCK, R_READ | R_WRITE, "fs_format", "read_write") {
        return e;
    }
    fs::format()
}

unsafe fn sys_fs_mount(h: u64) -> i64 {
    if let Err(e) = lookup(CURRENT, h, H_BLOCK, R_READ | R_WRITE, "fs_mount", "read_write") {
        return e;
    }
    fs::mount()
}

unsafe fn sys_fs_write(h: u64, name_ptr: u64, name_len: u64, data_ptr: u64, data_len: u64) -> i64 {
    let cur = CURRENT;
    if let Err(e) = lookup(cur, h, H_BLOCK, R_READ | R_WRITE, "fs_write", "read_write") {
        return e;
    }
    if name_len == 0 || name_len > 16 || data_len > 65536 {
        return ERR_INVALID;
    }
    if !user_range_ok(cur, name_ptr, name_len) {
        return ERR_INVALID;
    }
    if data_len > 0 && !user_range_ok(cur, data_ptr, data_len) {
        return ERR_INVALID;
    }
    let name = core::slice::from_raw_parts(name_ptr as *const u8, name_len as usize);
    let data = if data_len == 0 {
        &[][..]
    } else {
        core::slice::from_raw_parts(data_ptr as *const u8, data_len as usize)
    };
    fs::write(name, data)
}

unsafe fn sys_fs_read(
    h: u64,
    name_ptr: u64,
    name_len: u64,
    out_ptr: u64,
    out_len: u64,
    snap: u64,
) -> i64 {
    let cur = CURRENT;
    let call = if snap == 0 { "fs_read" } else { "fs_read_snapshot" };
    if let Err(e) = lookup(cur, h, H_BLOCK, R_READ | R_WRITE, call, "read_write") {
        return e;
    }
    if name_len == 0 || name_len > 16 || out_len > 65536 {
        return ERR_INVALID;
    }
    if !user_range_ok(cur, name_ptr, name_len) {
        return ERR_INVALID;
    }
    if out_len > 0 && !user_range_ok(cur, out_ptr, out_len) {
        return ERR_INVALID;
    }
    let name = core::slice::from_raw_parts(name_ptr as *const u8, name_len as usize);
    let out = core::slice::from_raw_parts_mut(out_ptr as *mut u8, out_len as usize);
    fs::read(name, out, snap)
}

unsafe fn sys_fs_stat(h: u64, name_ptr: u64, name_len: u64) -> i64 {
    let cur = CURRENT;
    if let Err(e) = lookup(cur, h, H_BLOCK, R_READ | R_WRITE, "fs_stat", "read_write") {
        return e;
    }
    if name_len == 0 || name_len > 16 || !user_range_ok(cur, name_ptr, name_len) {
        return ERR_INVALID;
    }
    let name = core::slice::from_raw_parts(name_ptr as *const u8, name_len as usize);
    fs::stat(name)
}

unsafe fn sys_fs_snapshot(h: u64) -> i64 {
    if let Err(e) = lookup(CURRENT, h, H_BLOCK, R_READ | R_WRITE, "fs_snapshot", "read_write") {
        return e;
    }
    fs::snapshot()
}

unsafe fn sys_fs_verify(h: u64) -> i64 {
    if let Err(e) = lookup(CURRENT, h, H_BLOCK, R_READ | R_WRITE, "fs_verify", "read_write") {
        return e;
    }
    fs::verify()
}

unsafe fn sys_blk_read(h: u64, sector: u64, ptr: u64, len: u64) -> i64 {
    let cur = CURRENT;
    if let Err(e) = lookup(cur, h, H_BLOCK, R_READ, "blk_read", "read") {
        return e;
    }
    if len == 0 || len > 4096 || len % 512 != 0 || !user_range_ok(cur, ptr, len) {
        return ERR_INVALID;
    }
    let bounce = &mut *ptr::addr_of_mut!(BOUNCE);
    let buf = &mut bounce[..len as usize];
    let r = virtio::block_read(sector, buf);
    if r != 0 {
        return ERR_IO;
    }
    ptr::copy_nonoverlapping(buf.as_ptr(), ptr as *mut u8, len as usize);
    0
}

unsafe fn sys_blk_write(h: u64, sector: u64, ptr: u64, len: u64) -> i64 {
    let cur = CURRENT;
    if let Err(e) = lookup(cur, h, H_BLOCK, R_WRITE, "blk_write", "write") {
        return e;
    }
    if len == 0 || len > 4096 || len % 512 != 0 || !user_range_ok(cur, ptr, len) {
        return ERR_INVALID;
    }
    let bounce = &mut *ptr::addr_of_mut!(BOUNCE);
    ptr::copy_nonoverlapping(ptr as *const u8, bounce.as_mut_ptr(), len as usize);
    let r = virtio::block_write(sector, &bounce[..len as usize]);
    if r != 0 {
        return ERR_IO;
    }
    let _ = virtio::block_flush();
    0
}

unsafe fn sys_net_tx(h: u64, ptr: u64, len: u64) -> i64 {
    let cur = CURRENT;
    let hi = match lookup(cur, h, H_NET, R_WRITE, "net_tx", "write") {
        Ok(i) => i,
        Err(e) => return e,
    };
    let idx = DOMAINS[cur].handles[hi].obj as usize;
    if len == 0 || len > 1514 || !user_range_ok(cur, ptr, len) {
        return ERR_INVALID;
    }
    let bounce = &mut *ptr::addr_of_mut!(NET_BOUNCE);
    ptr::copy_nonoverlapping(ptr as *const u8, bounce.as_mut_ptr(), len as usize);
    let r = virtio::net_tx(idx, &bounce[..len as usize]);
    if r < 0 {
        ERR_IO
    } else {
        r as i64
    }
}

unsafe fn sys_net_rx(h: u64, out_ptr: u64, out_len: u64) -> i64 {
    let cur = CURRENT;
    let hi = match lookup(cur, h, H_NET, R_READ, "net_rx", "read") {
        Ok(i) => i,
        Err(e) => return e,
    };
    let idx = DOMAINS[cur].handles[hi].obj as usize;
    if out_len == 0 || out_len > 2048 || !user_range_ok(cur, out_ptr, out_len) {
        return ERR_INVALID;
    }
    let bounce = &mut *ptr::addr_of_mut!(NET_BOUNCE);
    let r = virtio::net_rx(idx, &mut bounce[..out_len as usize]);
    if r < 0 {
        return r as i64;
    }
    ptr::copy_nonoverlapping(bounce.as_ptr(), out_ptr as *mut u8, r as usize);
    r as i64
}

unsafe fn sys_net_mac(h: u64, ptr: u64) -> i64 {
    let cur = CURRENT;
    let hi = match lookup(cur, h, H_NET, R_READ, "net_mac", "read") {
        Ok(i) => i,
        Err(e) => return e,
    };
    let idx = DOMAINS[cur].handles[hi].obj as usize;
    if !user_range_ok(cur, ptr, 6) {
        return ERR_INVALID;
    }
    let mut mac = [0u8; 6];
    let r = virtio::net_mac(idx, &mut mac);
    if r != 0 {
        return r as i64;
    }
    ptr::copy_nonoverlapping(mac.as_ptr(), ptr as *mut u8, 6);
    0
}

unsafe fn sys_sleep_ticks(ticks: u64) -> i64 {
    let cur = CURRENT;
    if ticks == 0 {
        return 0;
    }
    let target = TICKS.wrapping_add(ticks);
    DOMAINS[cur].wake_tick = target;
    loop {
        if TICKS >= target {
            DOMAINS[cur].wake_tick = 0;
            return 0;
        }
        block_current();
    }
}

unsafe fn sys_poweroff() -> ! {
    // QEMU ACPI power off (pc machine). Then keyboard reset as a fallback.
    hw::outw(0x604, 0x2000);
    hw::outb(0x64, 0xFE);
    hw::halt_forever();
}

unsafe fn dispatch(tf: &mut TrapFrame) -> (i64, u64) {
    match tf.rax {
        SYS_CONSOLE_WRITE => (sys_console_write(tf.rdi, tf.rsi), 0),
        SYS_CONSOLE_TRY_READ => (sys_console_try_read(), 0),
        SYS_EXIT => sys_exit(tf.rdi as i64),
        SYS_YIELD => {
            schedule();
            (0, 0)
        }
        SYS_SPAWN => (sys_spawn(tf.rdi, tf.rsi, tf.rdx, tf.r10, tf.r8, tf.r9), 0),
        SYS_SPAWN_CAPS => (sys_spawn_caps(tf.rdi, tf.rsi, tf.rdx, tf.r10, tf.r8), 0),
        SYS_WAIT => (sys_wait(tf.rdi), 0),
        SYS_KILL => (sys_kill(tf.rdi), 0),
        SYS_CHANNEL_CREATE => sys_channel_create(tf.rdi),
        SYS_SEND => (sys_send(tf.rdi, tf.rsi as u8, tf.rdx, tf.r10, tf.r8, true), 0),
        SYS_TRY_SEND => (sys_send(tf.rdi, tf.rsi as u8, tf.rdx, tf.r10, tf.r8, false), 0),
        SYS_RECV => sys_recv(tf.rdi, tf.rsi, tf.rdx, tf.r10, true),
        SYS_TRY_RECV => sys_recv(tf.rdi, tf.rsi, tf.rdx, tf.r10, false),
        SYS_RIGHTS => (sys_rights(tf.rdi), 0),
        SYS_CLOSE => (sys_close(tf.rdi), 0),
        SYS_MEM_REGION_ALLOC => (sys_mem_region_alloc(tf.rdi), 0),
        SYS_MEM_MAP => (sys_mem_map(tf.rdi, tf.rsi, tf.rdx), 0),
        SYS_MEM_UNMAP => (sys_mem_unmap(tf.rdi, tf.rsi), 0),
        SYS_MEM_ALLOC => (sys_mem_alloc(), 0),
        SYS_POWEROFF => sys_poweroff(),
        SYS_GRANT => (sys_grant(tf.rdi, tf.rsi, tf.rdx), 0),
        SYS_RESTRICT => (sys_restrict(tf.rdi, tf.rsi), 0),
        SYS_REVOKE => (sys_revoke(tf.rdi, tf.rsi), 0),
        SYS_FS_FORMAT => (sys_fs_format(tf.rdi), 0),
        SYS_FS_MOUNT => (sys_fs_mount(tf.rdi), 0),
        SYS_FS_WRITE => (sys_fs_write(tf.rdi, tf.rsi, tf.rdx, tf.r10, tf.r8), 0),
        SYS_FS_READ => (sys_fs_read(tf.rdi, tf.rsi, tf.rdx, tf.r10, tf.r8, 0), 0),
        SYS_FS_SNAPSHOT => (sys_fs_snapshot(tf.rdi), 0),
        SYS_FS_READ_SNAPSHOT => (
            sys_fs_read(tf.rdi, tf.rdx, tf.r10, tf.r8, tf.r9, tf.rsi),
            0,
        ),
        SYS_FS_STAT => (sys_fs_stat(tf.rdi, tf.rsi, tf.rdx), 0),
        SYS_FS_VERIFY => (sys_fs_verify(tf.rdi), 0),
        SYS_BLK_READ => (sys_blk_read(tf.rdi, tf.rsi, tf.rdx, tf.r10), 0),
        SYS_BLK_WRITE => (sys_blk_write(tf.rdi, tf.rsi, tf.rdx, tf.r10), 0),
        SYS_NET_TX => (sys_net_tx(tf.rdi, tf.rsi, tf.rdx), 0),
        SYS_NET_RX => (sys_net_rx(tf.rdi, tf.rsi, tf.rdx), 0),
        SYS_NET_MAC => (sys_net_mac(tf.rdi, tf.rsi), 0),
        SYS_SLEEP_TICKS => (sys_sleep_ticks(tf.rdi), 0),
        _ => (ERR_INVALID, 0),
    }
}

// ---------------------------------------------------------------------------
// Traps
// ---------------------------------------------------------------------------

unsafe fn user_fault(tf: &TrapFrame) -> ! {
    let cur = CURRENT;
    hw::serial_write_str("domain fault: ");
    hw::serial_write_u64(cur as u64);
    hw::serial_write_str(" vector=");
    hw::serial_write_u64(tf.vector);
    hw::serial_write_str(" error=");
    hw::serial_write_u64(tf.error);
    hw::serial_write_str(" rip=");
    hw::serial_write_u64(tf.rip);
    hw::serial_write_str(" rsp=");
    hw::serial_write_u64(tf.rsp);
    if tf.vector == 14 {
        let cr2: u64;
        asm!("mov {}, cr2", out(reg) cr2);
        hw::serial_write_str(" cr2=");
        hw::serial_write_u64(cr2);
    }
    hw::serial_write_str("\n");
    finish_current(EXIT_FAULT)
}

unsafe fn kernel_fault_panic(tf: &TrapFrame) -> ! {
    hw::serial_write_str("\nKERNEL PANIC: vector=");
    hw::serial_write_u64(tf.vector);
    hw::serial_write_str(" error=");
    hw::serial_write_u64(tf.error);
    hw::serial_write_str(" rip=");
    hw::serial_write_u64(tf.rip);
    if tf.vector == 14 {
        let cr2: u64;
        asm!("mov {}, cr2", out(reg) cr2);
        hw::serial_write_str(" cr2=");
        hw::serial_write_u64(cr2);
    }
    hw::serial_write_str("\n");
    hw::halt_forever()
}

#[no_mangle]
pub extern "C" fn trap_handler(tf: &mut TrapFrame) {
    unsafe {
        let vec = tf.vector;
        if vec == 0x80 {
            let (r, r2) = dispatch(tf);
            tf.rax = r as u64;
            tf.rdx = r2;
        } else if vec == 32 {
            TICKS = TICKS.wrapping_add(1);
            wake_sleepers();
            hw::eoi();
            if (tf.cs & 3) == 3 {
                schedule();
            }
        } else if vec >= 32 && vec < 48 {
            hw::eoi();
        } else if (tf.cs & 3) == 3 {
            user_fault(tf);
        } else {
            kernel_fault_panic(tf);
        }
    }
}

// ---------------------------------------------------------------------------
// Startup
// ---------------------------------------------------------------------------

pub unsafe fn init() {
    let img = match programs::lookup(b"/init") {
        Some(i) => i,
        None => hw::halt_forever(),
    };
    let d = match load_domain(img, 0, 0) {
        Some(i) => i,
        None => hw::halt_forever(),
    };
    add_handle(d, H_CONSOLE, R_WRITE, false, 0, 0); // handle 1
    add_handle(d, H_LOADER, R_SPAWN, false, 0, 0); // handle 2
    if virtio::block_present() {
        add_handle(d, H_BLOCK, R_READ | R_WRITE | R_MANAGE, false, 0, 0); // handle 3
    }
    let nets = virtio::net_count();
    let mut ni = 0;
    while ni < nets {
        add_handle(d, H_NET, R_READ | R_WRITE, false, ni as u64, 0); // handles 4, 5
        ni += 1;
    }

    CURRENT = d;
    DOMAINS[d].state = ST_RUNNING;
    hw::set_tss_rsp0(DOMAINS[d].kstack_top);
    mem::write_cr3(DOMAINS[d].cr3);

    let mut boot_rsp: u64 = 0;
    crate::asm::context_switch(&mut boot_rsp, DOMAINS[d].kstack_rsp);
    hw::halt_forever();
}
