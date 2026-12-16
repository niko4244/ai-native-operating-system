//! Physical frame allocator and page tables.

use crate::hw;

pub const PAGE_SIZE: u64 = 4096;
pub const PTE_P: u64 = 1;
pub const PTE_W: u64 = 2;
pub const PTE_U: u64 = 4;
pub const PTE_PS: u64 = 0x80;
pub const PHYS_END: u64 = 256 * 1024 * 1024;
pub const PTE_ADDR_MASK: u64 = 0x000F_FFFF_FFFF_F000;
pub const PTE_PS_MASK: u64 = 0x000F_FFFF_FFE0_0000;

extern "C" {
    static __kernel_end: u8;
}

pub static mut KERNEL_PD: u64 = 0;

static mut NEXT_FRAME: u64 = 0;

pub unsafe fn init() {
    let end = core::ptr::addr_of!(__kernel_end) as u64;
    NEXT_FRAME = (end + PAGE_SIZE - 1) & !(PAGE_SIZE - 1);

    let pml4 = alloc_frame();
    let pdpt = alloc_frame();
    let pd = alloc_frame();
    *pte_ptr(pml4, 0) = pdpt | PTE_P | PTE_W;
    *pte_ptr(pdpt, 0) = pd | PTE_P | PTE_W;
    for i in 0..512usize {
        *pte_ptr(pd, i) = ((i as u64) << 21) | PTE_P | PTE_W | PTE_PS;
    }
    KERNEL_PD = pd;
    write_cr3(pml4);
}

unsafe fn pte_ptr(table: u64, idx: usize) -> *mut u64 {
    (table as *mut u64).add(idx)
}

pub unsafe fn alloc_frame() -> u64 {
    let p = NEXT_FRAME;
    if p + PAGE_SIZE > PHYS_END {
        hw::serial_write_str("KERNEL PANIC: out of memory\n");
        hw::halt_forever();
    }
    NEXT_FRAME = p + PAGE_SIZE;
    core::ptr::write_bytes(p as *mut u8, 0, PAGE_SIZE as usize);
    p
}

/// Allocates `n` adjacent zeroed frames and returns the first physical address.
pub unsafe fn alloc_frames(n: usize) -> u64 {
    let base = alloc_frame();
    for _ in 1..n {
        alloc_frame();
    }
    base
}

pub unsafe fn write_cr3(v: u64) {
    core::arch::asm!("mov cr3, {}", in(reg) v);
}

/// New PML4 for a domain: kernel identity map in PDPT[0], user area in PDPT[1].
pub unsafe fn new_domain_pml4() -> u64 {
    let pml4 = alloc_frame();
    let pdpt = alloc_frame();
    let pd = alloc_frame();
    *pte_ptr(pml4, 0) = pdpt | PTE_P | PTE_W | PTE_U;
    *pte_ptr(pdpt, 0) = KERNEL_PD | PTE_P | PTE_W;
    *pte_ptr(pdpt, 1) = pd | PTE_P | PTE_W | PTE_U;
    pml4
}

pub unsafe fn map_user_page(pml4: u64, va: u64, phys: u64, writable: bool) {
    let i4 = ((va >> 39) & 0x1FF) as usize;
    let i3 = ((va >> 30) & 0x1FF) as usize;
    let i2 = ((va >> 21) & 0x1FF) as usize;
    let i1 = ((va >> 12) & 0x1FF) as usize;

    let e4 = pte_ptr(pml4, i4);
    let mut pdpt = *e4 & PTE_ADDR_MASK;
    if *e4 & PTE_P == 0 {
        pdpt = alloc_frame();
        *e4 = pdpt | PTE_P | PTE_W | PTE_U;
    } else {
        *e4 |= PTE_U;
    }
    let e3 = pte_ptr(pdpt, i3);
    let mut pd = *e3 & PTE_ADDR_MASK;
    if *e3 & PTE_P == 0 {
        pd = alloc_frame();
        *e3 = pd | PTE_P | PTE_W | PTE_U;
    } else {
        *e3 |= PTE_U;
    }
    let e2 = pte_ptr(pd, i2);
    let mut pt = *e2 & PTE_ADDR_MASK;
    if *e2 & PTE_P == 0 {
        pt = alloc_frame();
        *e2 = pt | PTE_P | PTE_W | PTE_U;
    } else {
        *e2 |= PTE_U;
    }
    let mut flags = PTE_P | PTE_U;
    if writable {
        flags |= PTE_W;
    }
    *pte_ptr(pt, i1) = (phys & PTE_ADDR_MASK) | flags;
}

pub unsafe fn unmap_user_page(pml4: u64, va: u64) {
    let i4 = ((va >> 39) & 0x1FF) as usize;
    let i3 = ((va >> 30) & 0x1FF) as usize;
    let i2 = ((va >> 21) & 0x1FF) as usize;
    let i1 = ((va >> 12) & 0x1FF) as usize;

    let e4 = *pte_ptr(pml4, i4);
    if e4 & PTE_P == 0 {
        return;
    }
    let pdpt = e4 & PTE_ADDR_MASK;
    let e3 = *pte_ptr(pdpt, i3);
    if e3 & PTE_P == 0 {
        return;
    }
    let pd = e3 & PTE_ADDR_MASK;
    let e2 = *pte_ptr(pd, i2);
    if e2 & PTE_P == 0 || e2 & PTE_PS != 0 {
        return;
    }
    let pt = e2 & PTE_ADDR_MASK;
    let e1 = pte_ptr(pt, i1);
    *e1 = 0;
    core::arch::asm!("invlpg [{}]", in(reg) va, options(nostack, preserves_flags));
}

/// Translates a user virtual address. Returns None if unmapped or not a user page.
pub unsafe fn translate_user(pml4: u64, va: u64) -> Option<u64> {
    let i4 = ((va >> 39) & 0x1FF) as usize;
    let i3 = ((va >> 30) & 0x1FF) as usize;
    let i2 = ((va >> 21) & 0x1FF) as usize;
    let i1 = ((va >> 12) & 0x1FF) as usize;

    let e4 = *pte_ptr(pml4, i4);
    if e4 & PTE_P == 0 {
        return None;
    }
    let pdpt = e4 & PTE_ADDR_MASK;

    let e3 = *pte_ptr(pdpt, i3);
    if e3 & PTE_P == 0 {
        return None;
    }
    let pd = e3 & PTE_ADDR_MASK;

    let e2 = *pte_ptr(pd, i2);
    if e2 & PTE_P == 0 {
        return None;
    }
    if e2 & PTE_PS != 0 {
        if e2 & PTE_U == 0 {
            return None;
        }
        return Some((e2 & PTE_PS_MASK) + (va & 0x1F_FFFF));
    }
    let pt = e2 & PTE_ADDR_MASK;

    let e1 = *pte_ptr(pt, i1);
    if e1 & PTE_P == 0 || e1 & PTE_U == 0 {
        return None;
    }
    Some((e1 & PTE_ADDR_MASK) + (va & 0xFFF))
}
