//! Legacy virtio-pci drivers: one block device and up to two network devices.
//! Polling only. Descriptor rings are allocated in identity-mapped physical frames.

use crate::hw;
use crate::mem;
use abi::*;
use core::ptr;
use core::sync::atomic::{fence, Ordering};

const PCI_CONFIG_ADDR: u16 = 0xCF8;
const PCI_CONFIG_DATA: u16 = 0xCFC;

const VIRTIO_VENDOR: u16 = 0x1AF4;
const DEVICE_NET: u16 = 0x1000;
const DEVICE_BLK: u16 = 0x1001;

// Legacy virtio-pci I/O register offsets.
const REG_HOST_FEATURES: u16 = 0x00;
const REG_GUEST_FEATURES: u16 = 0x04;
const REG_QUEUE_PFN: u16 = 0x08;
const REG_QUEUE_NUM: u16 = 12;
const REG_QUEUE_SEL: u16 = 14;
const REG_QUEUE_NOTIFY: u16 = 16;
const REG_STATUS: u16 = 18;
const REG_ISR: u16 = 19;
const REG_CONFIG: u16 = 20;

const STATUS_ACK: u8 = 1;
const STATUS_DRIVER: u8 = 2;
const STATUS_DRIVER_OK: u8 = 4;

const DESC_F_NEXT: u16 = 1;
const DESC_F_WRITE: u16 = 2;

const VIRTQ_SIZE_BYTES: u64 = 8 * 4096;

#[repr(C)]
#[derive(Clone, Copy)]
struct Desc {
    addr: u64,
    len: u32,
    flags: u16,
    next: u16,
}

#[derive(Clone, Copy)]
struct Queue {
    base: u64,
    num: u16,
    next_avail: u16,
    last_used: u16,
}

const EMPTY_QUEUE: Queue = Queue {
    base: 0,
    num: 0,
    next_avail: 0,
    last_used: 0,
};

impl Queue {
    fn used_base(&self) -> u64 {
        let after_avail = self.base + 16 * self.num as u64 + 6 + 2 * self.num as u64;
        (after_avail + 4095) & !4095
    }

    unsafe fn desc(&self, idx: u16) -> *mut Desc {
        (self.base as *mut Desc).add(idx as usize)
    }

    unsafe fn avail_idx_ptr(&self) -> *mut u16 {
        (self.base + 16 * self.num as u64 + 2) as *mut u16
    }

    unsafe fn avail_ring(&self, slot: u16) -> *mut u16 {
        (self.base + 16 * self.num as u64 + 4 + 2 * slot as u64) as *mut u16
    }

    unsafe fn used_idx_ptr(&self) -> *mut u16 {
        (self.used_base() + 2) as *mut u16
    }

    unsafe fn used_elem(&self, slot: u16) -> (u32, u32) {
        let p = (self.used_base() + 4 + 8 * slot as u64) as *const u32;
        (ptr::read_volatile(p), ptr::read_volatile(p.add(1)))
    }

    unsafe fn post(&mut self, desc_idx: u16, io: u16, qidx: u16) {
        let slot = self.next_avail % self.num;
        ptr::write_volatile(self.avail_ring(slot), desc_idx);
        fence(Ordering::SeqCst);
        self.next_avail = self.next_avail.wrapping_add(1);
        ptr::write_volatile(self.avail_idx_ptr(), self.next_avail);
        fence(Ordering::SeqCst);
        hw::outw(io + REG_QUEUE_NOTIFY, qidx);
    }

    unsafe fn wait_used(&mut self) -> (u32, u32) {
        loop {
            let idx = ptr::read_volatile(self.used_idx_ptr());
            if idx != self.last_used {
                break;
            }
            core::hint::spin_loop();
        }
        let slot = self.last_used % self.num;
        self.last_used = self.last_used.wrapping_add(1);
        self.used_elem(slot)
    }

    unsafe fn poll_used(&mut self) -> Option<(u32, u32)> {
        let idx = ptr::read_volatile(self.used_idx_ptr());
        if idx == self.last_used {
            return None;
        }
        let slot = self.last_used % self.num;
        self.last_used = self.last_used.wrapping_add(1);
        Some(self.used_elem(slot))
    }
}

// ---------------------------------------------------------------------------
// PCI helpers
// ---------------------------------------------------------------------------

unsafe fn pci_addr(dev: u8, func: u8, off: u8) -> u32 {
    0x8000_0000u32 | ((dev as u32) << 11) | ((func as u32) << 8) | ((off as u32) & 0xFC)
}

unsafe fn pci_read32(dev: u8, func: u8, off: u8) -> u32 {
    hw::outl(PCI_CONFIG_ADDR, pci_addr(dev, func, off));
    hw::inl(PCI_CONFIG_DATA)
}

unsafe fn pci_write32(dev: u8, func: u8, off: u8, val: u32) {
    hw::outl(PCI_CONFIG_ADDR, pci_addr(dev, func, off));
    hw::outl(PCI_CONFIG_DATA, val);
}

unsafe fn enable_device(dev: u8, func: u8) {
    let cmd = pci_read32(dev, func, 0x04);
    pci_write32(dev, func, 0x04, (cmd & 0xFFFF_0000) | 0x7);
}

unsafe fn find_io_bar(dev: u8, func: u8) -> Option<u16> {
    let mut bar = 0u8;
    while bar < 6 {
        let v = pci_read32(dev, func, 0x10 + bar * 4);
        if (v & 1) == 1 && v != 0xFFFF_FFFF {
            let io = (v & !3) as u16;
            if io != 0 {
                return Some(io);
            }
        }
        bar += 1;
    }
    None
}

unsafe fn setup_queue(io: u16, qidx: u16, slot: *mut Queue) -> bool {
    hw::outw(io + REG_QUEUE_SEL, qidx);
    let num = hw::inw(io + REG_QUEUE_NUM);
    if num == 0 || num > 512 {
        return false;
    }
    let base = mem::alloc_frames(8);
    let q = Queue {
        base,
        num,
        next_avail: 0,
        last_used: 0,
    };
    let end = q.used_base() + 6 + 8 * num as u64;
    if end > base + VIRTQ_SIZE_BYTES {
        return false;
    }
    ptr::write(slot, q);
    hw::outl(io + REG_QUEUE_PFN, (base >> 12) as u32);
    let _ = hw::inb(io + REG_ISR);
    true
}

// ---------------------------------------------------------------------------
// Block device
// ---------------------------------------------------------------------------

struct BlkDev {
    present: bool,
    io: u16,
    has_flush: bool,
    sectors: u64,
    q: Queue,
}

const EMPTY_BLK: BlkDev = BlkDev {
    present: false,
    io: 0,
    has_flush: false,
    sectors: 0,
    q: EMPTY_QUEUE,
};

static mut BLK: BlkDev = EMPTY_BLK;

unsafe fn init_block(dev: u8, func: u8) -> bool {
    enable_device(dev, func);
    let io = match find_io_bar(dev, func) {
        Some(i) => i,
        None => return false,
    };

    hw::outb(io + REG_STATUS, 0);
    hw::outb(io + REG_STATUS, STATUS_ACK);
    hw::outb(io + REG_STATUS, STATUS_ACK | STATUS_DRIVER);
    let host = hw::inl(io + REG_HOST_FEATURES);
    let has_flush = (host & (1 << 9)) != 0; // VIRTIO_BLK_F_FLUSH
    let guest = if has_flush { 1u32 << 9 } else { 0 };
    hw::outl(io + REG_GUEST_FEATURES, guest);

    if !setup_queue(io, 0, ptr::addr_of_mut!(BLK.q)) {
        return false;
    }
    hw::outb(io + REG_STATUS, STATUS_ACK | STATUS_DRIVER | STATUS_DRIVER_OK);

    let lo = hw::inl(io + REG_CONFIG) as u64;
    let hi = hw::inl(io + REG_CONFIG + 4) as u64;

    let b = &mut *ptr::addr_of_mut!(BLK);
    b.io = io;
    b.has_flush = has_flush;
    b.sectors = lo | (hi << 32);
    b.present = true;
    true
}

#[repr(C, align(16))]
struct BlkHdr {
    req_type: u32,
    reserved: u32,
    sector: u64,
}

unsafe fn blk_do(req_type: u32, sector: u64, buf: u64, len: u32) -> i32 {
    let dev = &mut *ptr::addr_of_mut!(BLK);
    if !dev.present || dev.q.num == 0 || dev.q.base == 0 {
        return ERR_IO as i32;
    }
    let hdr = BlkHdr {
        req_type,
        reserved: 0,
        sector,
    };
    let status: u8 = 0xFF;

    let q = &mut dev.q;
    let d0 = q.desc(0);
    (*d0).addr = &hdr as *const BlkHdr as u64;
    (*d0).len = 16;
    (*d0).flags = DESC_F_NEXT;
    (*d0).next = 1;

    if len > 0 {
        let d1 = q.desc(1);
        (*d1).addr = buf;
        (*d1).len = len;
        (*d1).flags = DESC_F_NEXT | if req_type == 0 { DESC_F_WRITE } else { 0 };
        (*d1).next = 2;
        let d2 = q.desc(2);
        (*d2).addr = &status as *const u8 as u64;
        (*d2).len = 1;
        (*d2).flags = DESC_F_WRITE;
        (*d2).next = 0;
    } else {
        let d1 = q.desc(1);
        (*d1).addr = &status as *const u8 as u64;
        (*d1).len = 1;
        (*d1).flags = DESC_F_WRITE;
        (*d1).next = 0;
    }
    fence(Ordering::SeqCst);
    q.post(0, dev.io, 0);
    q.wait_used();
    if ptr::read_volatile(ptr::addr_of!(status)) == 0 {
        0
    } else {
        ERR_IO as i32
    }
}

pub unsafe fn block_present() -> bool {
    (*ptr::addr_of!(BLK)).present
}

pub unsafe fn block_sectors() -> u64 {
    (*ptr::addr_of!(BLK)).sectors
}

pub unsafe fn block_read(sector: u64, buf: &mut [u8]) -> i32 {
    let len = buf.len();
    if len == 0 || len > 65536 || len % 512 != 0 {
        return ERR_INVALID as i32;
    }
    let dev = &*ptr::addr_of!(BLK);
    if sector.saturating_add((len / 512) as u64) > dev.sectors {
        return ERR_IO as i32;
    }
    blk_do(0, sector, buf.as_mut_ptr() as u64, len as u32)
}

pub unsafe fn block_write(sector: u64, buf: &[u8]) -> i32 {
    let len = buf.len();
    if len == 0 || len > 65536 || len % 512 != 0 {
        return ERR_INVALID as i32;
    }
    let dev = &*ptr::addr_of!(BLK);
    if sector.saturating_add((len / 512) as u64) > dev.sectors {
        return ERR_IO as i32;
    }
    blk_do(1, sector, buf.as_ptr() as u64, len as u32)
}

pub unsafe fn block_flush() -> i32 {
    let dev = &*ptr::addr_of!(BLK);
    if !dev.present || !dev.has_flush {
        return 0;
    }
    blk_do(4, 0, 0, 0)
}

// ---------------------------------------------------------------------------
// Network devices (stub: raw frames only, no stack)
// ---------------------------------------------------------------------------

struct NetDev {
    present: bool,
    io: u16,
    rx: Queue,
    tx: Queue,
}

const EMPTY_NET: NetDev = NetDev {
    present: false,
    io: 0,
    rx: EMPTY_QUEUE,
    tx: EMPTY_QUEUE,
};

static mut NETS: [NetDev; 2] = [EMPTY_NET, EMPTY_NET];
static mut NET_COUNT: usize = 0;

const RX_BUFS: usize = 16;
const RX_BUF_LEN: usize = 1600;
const NET_HDR_LEN: usize = 10;

#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct RxBuf([u8; RX_BUF_LEN]);

static mut RX_STORE: [RxBuf; RX_BUFS] = [RxBuf([0; RX_BUF_LEN]); RX_BUFS];

unsafe fn init_net(idx: usize, dev: u8, func: u8) -> bool {
    enable_device(dev, func);
    let io = match find_io_bar(dev, func) {
        Some(i) => i,
        None => return false,
    };

    hw::outb(io + REG_STATUS, 0);
    hw::outb(io + REG_STATUS, STATUS_ACK);
    hw::outb(io + REG_STATUS, STATUS_ACK | STATUS_DRIVER);
    let _host = hw::inl(io + REG_HOST_FEATURES);
    hw::outl(io + REG_GUEST_FEATURES, 0); // no features: legacy 10-byte header

    let nd = &mut NETS[idx];
    if !setup_queue(io, 0, ptr::addr_of_mut!(nd.rx)) {
        return false;
    }
    if !setup_queue(io, 1, ptr::addr_of_mut!(nd.tx)) {
        return false;
    }

    // Prefill receive buffers and avail ring before DRIVER_OK.
    let rx = &mut nd.rx;
    let mut i = 0u16;
    while i < RX_BUFS as u16 {
        let d = rx.desc(i);
        (*d).addr = ptr::addr_of!(RX_STORE[i as usize].0) as u64;
        (*d).len = RX_BUF_LEN as u32;
        (*d).flags = DESC_F_WRITE;
        (*d).next = 0;
        ptr::write_volatile(rx.avail_ring(i % rx.num), i);
        i += 1;
    }
    fence(Ordering::SeqCst);
    rx.next_avail = RX_BUFS as u16;
    ptr::write_volatile(rx.avail_idx_ptr(), rx.next_avail);
    fence(Ordering::SeqCst);

    hw::outb(io + REG_STATUS, STATUS_ACK | STATUS_DRIVER | STATUS_DRIVER_OK);
    hw::outw(io + REG_QUEUE_NOTIFY, 0);

    nd.io = io;
    nd.present = true;
    true
}

pub unsafe fn net_count() -> usize {
    NET_COUNT
}

pub unsafe fn net_mac(idx: usize, out: &mut [u8; 6]) -> i32 {
    if idx >= NET_COUNT {
        return ERR_INVALID as i32;
    }
    let nd = &*ptr::addr_of!(NETS[idx]);
    if !nd.present || nd.io == 0 {
        return ERR_IO as i32;
    }
    let mut i = 0usize;
    while i < 6 {
        out[i] = hw::inb(nd.io + 20 + i as u16);
        i += 1;
    }
    0
}

pub unsafe fn net_tx(idx: usize, frame: &[u8]) -> i32 {
    if idx >= NET_COUNT {
        return ERR_INVALID as i32;
    }
    let n = frame.len();
    if n == 0 || n + NET_HDR_LEN > 1600 {
        return ERR_INVALID as i32;
    }
    let mut buf = [0u8; 1600];
    let mut i = 0;
    while i < n {
        buf[NET_HDR_LEN + i] = frame[i];
        i += 1;
    }

    let nd = &mut *ptr::addr_of_mut!(NETS[idx]);
    if !nd.present || nd.tx.num == 0 || nd.tx.base == 0 {
        return ERR_IO as i32;
    }
    let d = nd.tx.desc(0);
    (*d).addr = buf.as_ptr() as u64;
    (*d).len = (NET_HDR_LEN + n) as u32;
    (*d).flags = 0;
    (*d).next = 0;
    fence(Ordering::SeqCst);
    nd.tx.post(0, nd.io, 1);
    nd.tx.wait_used();
    n as i32
}

pub unsafe fn net_rx(idx: usize, out: &mut [u8]) -> i32 {
    if idx >= NET_COUNT {
        return ERR_INVALID as i32;
    }
    let nd = &mut *ptr::addr_of_mut!(NETS[idx]);
    if !nd.present || nd.rx.num == 0 || nd.rx.base == 0 {
        return ERR_IO as i32;
    }
    let (id, total) = match nd.rx.poll_used() {
        Some(x) => x,
        None => return ERR_WOULD_BLOCK as i32,
    };
    let id = id as usize;
    if id >= RX_BUFS {
        return ERR_IO as i32;
    }
    let total = total as usize;
    let frame_len = if total > NET_HDR_LEN {
        total - NET_HDR_LEN
    } else {
        0
    };
    if frame_len > out.len() {
        return ERR_INVALID as i32;
    }
    let mut i = 0;
    while i < frame_len {
        out[i] = RX_STORE[id].0[NET_HDR_LEN + i];
        i += 1;
    }

    // Repost the same buffer for the next frame.
    let rx = &mut nd.rx;
    let d = rx.desc(id as u16);
    (*d).addr = ptr::addr_of!(RX_STORE[id].0) as u64;
    (*d).len = RX_BUF_LEN as u32;
    (*d).flags = DESC_F_WRITE;
    (*d).next = 0;
    fence(Ordering::SeqCst);
    rx.post(id as u16, nd.io, 0);

    frame_len as i32
}

// ---------------------------------------------------------------------------
// Probe
// ---------------------------------------------------------------------------

pub unsafe fn init() {
    let mut net_idx = 0usize;
    let mut dev = 0u8;
    while dev < 32 {
        let mut func = 0u8;
        while func < 8 {
            let id = pci_read32(dev, func, 0);
            if id == 0xFFFF_FFFF {
                if func == 0 {
                    break;
                }
                func += 1;
                continue;
            }
            let vendor = (id & 0xFFFF) as u16;
            let device = (id >> 16) as u16;
            if vendor == VIRTIO_VENDOR {
                if device == DEVICE_BLK && !(*ptr::addr_of!(BLK)).present {
                    init_block(dev, func);
                } else if device == DEVICE_NET && net_idx < 2 {
                    if init_net(net_idx, dev, func) {
                        net_idx += 1;
                    }
                }
            }
            func += 1;
        }
        dev += 1;
    }
    NET_COUNT = net_idx;
}
