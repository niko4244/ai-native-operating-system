//! Wave 2 copy-on-write file system with snapshots and checksums.
//!
//! Block size is 4096 bytes. Disk blocks 0 and 1 hold the two root slots.
//! Every metadata and data block carries an FNV-1a 64-bit checksum at
//! offset 4088. After a root commit, blocks are never overwritten: each
//! write allocates new blocks, so old roots (snapshots) stay valid.

use crate::virtio;
use abi::*;
use core::ptr;

const BS: usize = 4096;
const CK_OFF: usize = 4088;
const ROOT_MAGIC: &[u8; 8] = b"OSFSROOT";
const DIR_MAGIC: &[u8; 8] = b"OSFSDIR1";
const DATA_MAGIC: &[u8; 8] = b"OSFSDATA";
const MAX_SNAPS: usize = 8;
const MAX_ENTRIES: usize = 48;
const ENTRY_SIZE: usize = 64;
const MAX_NAME: usize = 15;
const MAX_DATA: usize = CK_OFF - 16; // 4072
const SNAP_SIZE: usize = 32;
const SNAP_OFF: usize = 40;

#[derive(Clone, Copy)]
struct Snap {
    id: u64,
    root_dir: u64,
    gen: u64,
    reserved: u64,
}

const EMPTY_SNAP: Snap = Snap {
    id: 0,
    root_dir: 0,
    gen: 0,
    reserved: 0,
};

#[derive(Clone, Copy)]
struct RootInfo {
    gen: u64,
    root_dir: u64,
    alloc_next: u64,
    snap_count: u32,
    snaps: [Snap; MAX_SNAPS],
}

static mut MOUNTED: bool = false;
static mut GEN: u64 = 0;
static mut ROOT_DIR: u64 = 0;
static mut ALLOC_NEXT: u64 = 0;
static mut SNAPS: [Snap; MAX_SNAPS] = [EMPTY_SNAP; MAX_SNAPS];
static mut SNAP_COUNT: u32 = 0;
static mut DISK_BLOCKS: u64 = 0;

// Kernel is single-threaded with interrupts off during syscalls, so these
// scratch buffers are safe to share between FS calls.
static mut BUF_A: [u8; BS] = [0; BS];
static mut BUF_B: [u8; BS] = [0; BS];
static mut BUF_C: [u8; BS] = [0; BS];
static mut BUF_D: [u8; BS] = [0; BS];

fn rd_u32(b: &[u8], off: usize) -> u32 {
    (b[off] as u32)
        | ((b[off + 1] as u32) << 8)
        | ((b[off + 2] as u32) << 16)
        | ((b[off + 3] as u32) << 24)
}

fn rd_u64(b: &[u8], off: usize) -> u64 {
    let mut v = 0u64;
    let mut i = 0;
    while i < 8 {
        v |= (b[off + i] as u64) << (i * 8);
        i += 1;
    }
    v
}

fn wr_u32(b: &mut [u8], off: usize, v: u32) {
    b[off] = v as u8;
    b[off + 1] = (v >> 8) as u8;
    b[off + 2] = (v >> 16) as u8;
    b[off + 3] = (v >> 24) as u8;
}

fn wr_u64(b: &mut [u8], off: usize, v: u64) {
    let mut i = 0;
    while i < 8 {
        b[off + i] = (v >> (i * 8)) as u8;
        i += 1;
    }
}

fn fnv1a(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut i = 0;
    while i < data.len() {
        h ^= data[i] as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
        i += 1;
    }
    h
}

fn checksum(b: &[u8]) -> u64 {
    fnv1a(&b[..CK_OFF])
}

fn sign(b: &mut [u8]) {
    let c = checksum(b);
    wr_u64(b, CK_OFF, c);
}

fn valid_ck(b: &[u8]) -> bool {
    rd_u64(b, CK_OFF) == checksum(b)
}

fn clear(b: &mut [u8]) {
    let mut i = 0;
    while i < b.len() {
        b[i] = 0;
        i += 1;
    }
}

unsafe fn refresh_disk() -> bool {
    let sectors = virtio::block_sectors();
    DISK_BLOCKS = sectors / 8;
    DISK_BLOCKS >= 16
}

unsafe fn read_block(n: u64, buf: &mut [u8; BS]) -> i32 {
    if n >= DISK_BLOCKS {
        return ERR_IO as i32;
    }
    virtio::block_read(n * 8, buf)
}

unsafe fn write_block(n: u64, buf: &[u8; BS]) -> i32 {
    if n >= DISK_BLOCKS {
        return ERR_NO_SPACE as i32;
    }
    virtio::block_write(n * 8, buf)
}

fn name_matches(entry: &[u8], name: &[u8]) -> bool {
    if name.is_empty() || name.len() > 16 || entry.len() < 16 {
        return false;
    }
    let mut i = 0;
    while i < 16 {
        let want = if i < name.len() { name[i] } else { 0 };
        if entry[i] != want {
            return false;
        }
        i += 1;
    }
    true
}

fn find_entry(dir: &[u8; BS], name: &[u8]) -> Option<(u64, u32)> {
    let count = rd_u32(dir, 8) as usize;
    if count > MAX_ENTRIES {
        return None;
    }
    let mut i = 0;
    while i < count {
        let off = 16 + i * ENTRY_SIZE;
        if name_matches(&dir[off..off + 16], name) {
            return Some((rd_u64(dir, off + 16), rd_u32(dir, off + 24)));
        }
        i += 1;
    }
    None
}

fn parse_root(buf: &[u8; BS], disk_blocks: u64) -> Option<RootInfo> {
    if &buf[0..8] != ROOT_MAGIC || !valid_ck(buf) {
        return None;
    }
    let gen = rd_u64(buf, 8);
    let root_dir = rd_u64(buf, 16);
    let alloc_next = rd_u64(buf, 24);
    let snap_count = rd_u32(buf, 32);
    if gen == 0 || snap_count as usize > MAX_SNAPS {
        return None;
    }
    if root_dir < 2 || root_dir >= disk_blocks {
        return None;
    }
    if alloc_next < 2 || alloc_next > disk_blocks {
        return None;
    }
    let mut snaps = [EMPTY_SNAP; MAX_SNAPS];
    let mut i = 0;
    while i < snap_count as usize {
        let o = SNAP_OFF + i * SNAP_SIZE;
        snaps[i] = Snap {
            id: rd_u64(buf, o),
            root_dir: rd_u64(buf, o + 8),
            gen: rd_u64(buf, o + 16),
            reserved: rd_u64(buf, o + 24),
        };
        i += 1;
    }
    Some(RootInfo {
        gen,
        root_dir,
        alloc_next,
        snap_count,
        snaps,
    })
}

fn build_root(buf: &mut [u8; BS], info: &RootInfo) {
    clear(buf);
    buf[0..8].copy_from_slice(ROOT_MAGIC);
    wr_u64(buf, 8, info.gen);
    wr_u64(buf, 16, info.root_dir);
    wr_u64(buf, 24, info.alloc_next);
    wr_u32(buf, 32, info.snap_count);
    let mut i = 0;
    while i < MAX_SNAPS {
        let o = SNAP_OFF + i * SNAP_SIZE;
        wr_u64(buf, o, info.snaps[i].id);
        wr_u64(buf, o + 8, info.snaps[i].root_dir);
        wr_u64(buf, o + 16, info.snaps[i].gen);
        wr_u64(buf, o + 24, info.snaps[i].reserved);
        i += 1;
    }
    sign(buf);
}

fn root_slot(gen: u64) -> u64 {
    gen.wrapping_sub(1) & 1
}

pub unsafe fn format() -> i64 {
    if !refresh_disk() {
        return ERR_NO_FS;
    }
    let z = &mut *ptr::addr_of_mut!(BUF_A);
    clear(z);
    if write_block(1, z) != 0 {
        return ERR_IO;
    }

    let d = &mut *ptr::addr_of_mut!(BUF_C);
    clear(d);
    d[0..8].copy_from_slice(DIR_MAGIC);
    wr_u32(d, 8, 0);
    sign(d);
    if write_block(2, d) != 0 {
        return ERR_IO;
    }

    let info = RootInfo {
        gen: 1,
        root_dir: 2,
        alloc_next: 3,
        snap_count: 0,
        snaps: [EMPTY_SNAP; MAX_SNAPS],
    };
    let r = &mut *ptr::addr_of_mut!(BUF_B);
    build_root(r, &info);
    if write_block(0, r) != 0 {
        return ERR_IO;
    }
    let _ = virtio::block_flush();

    GEN = 1;
    ROOT_DIR = 2;
    ALLOC_NEXT = 3;
    SNAP_COUNT = 0;
    SNAPS = info.snaps;
    MOUNTED = true;
    0
}

pub unsafe fn mount() -> i64 {
    if !refresh_disk() {
        return ERR_NO_FS;
    }
    MOUNTED = false;

    let a = &mut *ptr::addr_of_mut!(BUF_A);
    let b = &mut *ptr::addr_of_mut!(BUF_B);
    if read_block(0, a) != 0 || read_block(1, b) != 0 {
        return ERR_IO;
    }
    let ra = parse_root(a, DISK_BLOCKS);
    let rb = parse_root(b, DISK_BLOCKS);

    let mut cands = [None, None];
    match (ra, rb) {
        (Some(x), Some(y)) => {
            if x.gen >= y.gen {
                cands[0] = Some(x);
                cands[1] = Some(y);
            } else {
                cands[0] = Some(y);
                cands[1] = Some(x);
            }
        }
        (Some(x), None) => cands[0] = Some(x),
        (None, Some(y)) => cands[0] = Some(y),
        (None, None) => {}
    }

    let mut ci = 0;
    while ci < 2 {
        if let Some(info) = cands[ci] {
            if info.root_dir < DISK_BLOCKS {
                let d = &mut *ptr::addr_of_mut!(BUF_C);
                if read_block(info.root_dir, d) == 0
                    && &d[0..8] == DIR_MAGIC
                    && valid_ck(d)
                {
                    GEN = info.gen;
                    ROOT_DIR = info.root_dir;
                    ALLOC_NEXT = info.alloc_next;
                    SNAP_COUNT = info.snap_count;
                    SNAPS = info.snaps;
                    MOUNTED = true;
                    return GEN as i64;
                }
            }
        }
        ci += 1;
    }
    ERR_NO_FS
}

pub unsafe fn write(name: &[u8], data: &[u8]) -> i64 {
    if !MOUNTED {
        return ERR_NO_FS;
    }
    if name.is_empty() || name.len() > MAX_NAME || data.len() > MAX_DATA {
        return ERR_INVALID;
    }
    if ALLOC_NEXT + 2 > DISK_BLOCKS {
        return ERR_NO_SPACE;
    }

    let cur_dir = &mut *ptr::addr_of_mut!(BUF_C);
    if read_block(ROOT_DIR, cur_dir) != 0 || &cur_dir[0..8] != DIR_MAGIC || !valid_ck(cur_dir) {
        return ERR_CORRUPT;
    }
    let new_dir = &mut *ptr::addr_of_mut!(BUF_D);
    let mut i = 0;
    while i < BS {
        new_dir[i] = cur_dir[i];
        i += 1;
    }

    let mut count = rd_u32(new_dir, 8);
    if count as usize > MAX_ENTRIES {
        return ERR_CORRUPT;
    }
    let mut slot_off = usize::MAX;
    let mut idx = 0;
    while idx < count as usize {
        let off = 16 + idx * ENTRY_SIZE;
        if name_matches(&new_dir[off..off + 16], name) {
            slot_off = off;
            break;
        }
        idx += 1;
    }
    if slot_off == usize::MAX {
        if count as usize >= MAX_ENTRIES {
            return ERR_NO_SPACE;
        }
        slot_off = 16 + count as usize * ENTRY_SIZE;
        count += 1;
        wr_u32(new_dir, 8, count);
    }

    let new_data_blk = ALLOC_NEXT;
    let new_dir_blk = ALLOC_NEXT + 1;

    // Data block
    let db = &mut *ptr::addr_of_mut!(BUF_A);
    clear(db);
    db[0..8].copy_from_slice(DATA_MAGIC);
    wr_u32(db, 8, data.len() as u32);
    let mut i = 0;
    while i < data.len() {
        db[16 + i] = data[i];
        i += 1;
    }
    sign(db);

    // Directory entry
    let mut i = 0;
    while i < 16 {
        new_dir[slot_off + i] = 0;
        i += 1;
    }
    let mut i = 0;
    while i < name.len() {
        new_dir[slot_off + i] = name[i];
        i += 1;
    }
    wr_u64(new_dir, slot_off + 16, new_data_blk);
    wr_u32(new_dir, slot_off + 24, data.len() as u32);
    new_dir[0..8].copy_from_slice(DIR_MAGIC);
    sign(new_dir);

    // Write new blocks first, flush, then commit the new root in the other slot.
    if write_block(new_data_blk, db) != 0 {
        return ERR_IO;
    }
    if write_block(new_dir_blk, new_dir) != 0 {
        return ERR_IO;
    }
    if virtio::block_flush() != 0 {
        return ERR_IO;
    }

    let new_gen = GEN + 1;
    let info = RootInfo {
        gen: new_gen,
        root_dir: new_dir_blk,
        alloc_next: new_dir_blk + 1,
        snap_count: SNAP_COUNT,
        snaps: SNAPS,
    };
    let rb = &mut *ptr::addr_of_mut!(BUF_B);
    build_root(rb, &info);
    if write_block(root_slot(new_gen), rb) != 0 {
        return ERR_IO;
    }
    if virtio::block_flush() != 0 {
        return ERR_IO;
    }

    GEN = new_gen;
    ROOT_DIR = new_dir_blk;
    ALLOC_NEXT = new_dir_blk + 1;
    0
}

pub unsafe fn snapshot() -> i64 {
    if !MOUNTED {
        return ERR_NO_FS;
    }
    if SNAP_COUNT as usize >= MAX_SNAPS {
        return ERR_NO_SPACE;
    }
    let mut snaps = SNAPS;
    let new_gen = GEN + 1;
    snaps[SNAP_COUNT as usize] = Snap {
        id: new_gen,
        root_dir: ROOT_DIR,
        gen: GEN,
        reserved: 0,
    };
    let info = RootInfo {
        gen: new_gen,
        root_dir: ROOT_DIR,
        alloc_next: ALLOC_NEXT,
        snap_count: SNAP_COUNT + 1,
        snaps,
    };
    let rb = &mut *ptr::addr_of_mut!(BUF_B);
    build_root(rb, &info);
    if write_block(root_slot(new_gen), rb) != 0 {
        return ERR_IO;
    }
    if virtio::block_flush() != 0 {
        return ERR_IO;
    }
    GEN = new_gen;
    SNAPS = snaps;
    SNAP_COUNT += 1;
    new_gen as i64
}

pub unsafe fn read(name: &[u8], out: &mut [u8], snap_id: u64) -> i64 {
    if !MOUNTED {
        return ERR_NO_FS;
    }
    if name.is_empty() || name.len() > MAX_NAME {
        return ERR_INVALID;
    }
    let root_dir = if snap_id == 0 {
        ROOT_DIR
    } else {
        let mut found = 0u64;
        let mut i = 0;
        while i < SNAP_COUNT as usize {
            if SNAPS[i].id == snap_id && SNAPS[i].id != 0 {
                found = SNAPS[i].root_dir;
                break;
            }
            i += 1;
        }
        if found == 0 {
            return ERR_NOT_FOUND;
        }
        found
    };

    let d = &mut *ptr::addr_of_mut!(BUF_C);
    if read_block(root_dir, d) != 0 || &d[0..8] != DIR_MAGIC || !valid_ck(d) {
        return ERR_CORRUPT;
    }
    let (dblk, dlen) = match find_entry(d, name) {
        Some(x) => x,
        None => return ERR_NOT_FOUND,
    };
    let b = &mut *ptr::addr_of_mut!(BUF_A);
    if read_block(dblk, b) != 0 || &b[0..8] != DATA_MAGIC || !valid_ck(b) {
        return ERR_CORRUPT;
    }
    let len = rd_u32(b, 8);
    if len != dlen || len as usize > MAX_DATA {
        return ERR_CORRUPT;
    }
    if len as usize > out.len() {
        return ERR_INVALID;
    }
    let mut i = 0;
    while i < len as usize {
        out[i] = b[16 + i];
        i += 1;
    }
    len as i64
}

pub unsafe fn stat(name: &[u8]) -> i64 {
    if !MOUNTED {
        return ERR_NO_FS;
    }
    if name.is_empty() || name.len() > MAX_NAME {
        return ERR_INVALID;
    }
    let d = &mut *ptr::addr_of_mut!(BUF_C);
    if read_block(ROOT_DIR, d) != 0 || &d[0..8] != DIR_MAGIC || !valid_ck(d) {
        return ERR_CORRUPT;
    }
    match find_entry(d, name) {
        Some((blk, _)) => blk as i64,
        None => ERR_NOT_FOUND,
    }
}

unsafe fn verify_dir(root_dir: u64) -> bool {
    let d = &mut *ptr::addr_of_mut!(BUF_C);
    if read_block(root_dir, d) != 0 || &d[0..8] != DIR_MAGIC || !valid_ck(d) {
        return false;
    }
    let count = rd_u32(d, 8) as usize;
    if count > MAX_ENTRIES {
        return false;
    }
    let mut i = 0;
    while i < count {
        let off = 16 + i * ENTRY_SIZE;
        let dblk = rd_u64(d, off + 16);
        let dlen = rd_u32(d, off + 24);
        if dblk >= DISK_BLOCKS {
            return false;
        }
        let b = &mut *ptr::addr_of_mut!(BUF_A);
        if read_block(dblk, b) != 0 || &b[0..8] != DATA_MAGIC || !valid_ck(b) {
            return false;
        }
        if rd_u32(b, 8) != dlen || dlen as usize > MAX_DATA {
            return false;
        }
        i += 1;
    }
    true
}

pub unsafe fn verify() -> i64 {
    if !MOUNTED {
        return ERR_NO_FS;
    }
    if !verify_dir(ROOT_DIR) {
        return ERR_CORRUPT;
    }
    let mut i = 0;
    while i < SNAP_COUNT as usize {
        let id = SNAPS[i].id;
        let rd = SNAPS[i].root_dir;
        if id != 0 && !verify_dir(rd) {
            return ERR_CORRUPT;
        }
        i += 1;
    }
    0
}
