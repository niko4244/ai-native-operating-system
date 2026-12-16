//! Hardware access: serial port, GDT/TSS, IDT, PIC and PIT.

use crate::asm::{gdt_load, isr0, isr128, isr13, isr14, isr32, isr6, isr8, DescPtr};
use core::arch::asm;

pub const COM1: u16 = 0x3F8;

#[inline(always)]
pub unsafe fn outb(port: u16, val: u8) {
    asm!("out dx, al", in("dx") port, in("al") val);
}

#[inline(always)]
pub unsafe fn inb(port: u16) -> u8 {
    let v: u8;
    asm!("in al, dx", in("dx") port, out("al") v);
    v
}

#[inline(always)]
pub unsafe fn outw(port: u16, val: u16) {
    asm!("out dx, ax", in("dx") port, in("ax") val);
}

#[inline(always)]
pub unsafe fn inw(port: u16) -> u16 {
    let v: u16;
    asm!("in ax, dx", in("dx") port, out("ax") v);
    v
}

#[inline(always)]
pub unsafe fn outl(port: u16, val: u32) {
    asm!("out dx, eax", in("dx") port, in("eax") val);
}

#[inline(always)]
pub unsafe fn inl(port: u16) -> u32 {
    let v: u32;
    asm!("in eax, dx", in("dx") port, out("eax") v);
    v
}

pub unsafe fn halt_forever() -> ! {
    loop {
        asm!("cli; hlt");
    }
}

pub unsafe fn serial_init() {
    outb(COM1 + 1, 0x00);
    outb(COM1 + 3, 0x80);
    outb(COM1 + 0, 0x03);
    outb(COM1 + 1, 0x00);
    outb(COM1 + 3, 0x03);
    outb(COM1 + 2, 0xC7);
    outb(COM1 + 4, 0x0B);
}

pub unsafe fn serial_write_byte(b: u8) {
    while (inb(COM1 + 5) & 0x20) == 0 {}
    outb(COM1, b);
}

pub unsafe fn serial_write_str(s: &str) {
    for b in s.bytes() {
        serial_write_byte(b);
    }
}

pub unsafe fn serial_write_u64(mut v: u64) {
    let mut buf = [0u8; 20];
    let mut i = 20;
    if v == 0 {
        serial_write_byte(b'0');
        return;
    }
    while v > 0 {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    while i < 20 {
        serial_write_byte(buf[i]);
        i += 1;
    }
}

pub unsafe fn serial_try_read() -> Option<u8> {
    if (inb(COM1 + 5) & 0x01) != 0 {
        Some(inb(COM1))
    } else {
        None
    }
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct Tss {
    reserved0: u32,
    pub rsp0: u64,
    rsp1: u64,
    rsp2: u64,
    reserved1: u64,
    ist1: u64,
    ist2: u64,
    ist3: u64,
    ist4: u64,
    ist5: u64,
    ist6: u64,
    ist7: u64,
    reserved2: u64,
    reserved3: u16,
    iomap_base: u16,
}

const EMPTY_TSS: Tss = Tss {
    reserved0: 0,
    rsp0: 0,
    rsp1: 0,
    rsp2: 0,
    reserved1: 0,
    ist1: 0,
    ist2: 0,
    ist3: 0,
    ist4: 0,
    ist5: 0,
    ist6: 0,
    ist7: 0,
    reserved2: 0,
    reserved3: 0,
    iomap_base: 104,
};

static mut TSS: Tss = EMPTY_TSS;
static mut DF_STACK: [u8; 8192] = [0; 8192];

#[repr(C, align(16))]
struct Gdt {
    entries: [u64; 7],
}

static mut GDT: Gdt = Gdt { entries: [0; 7] };
static mut GDTR: DescPtr = DescPtr { limit: 0, base: 0 };

#[repr(C)]
#[derive(Clone, Copy)]
struct IdtEntry {
    offset_lo: u16,
    selector: u16,
    ist: u8,
    type_attr: u8,
    offset_mid: u16,
    offset_hi: u32,
    zero: u32,
}

const ZERO_ENTRY: IdtEntry = IdtEntry {
    offset_lo: 0,
    selector: 0,
    ist: 0,
    type_attr: 0,
    offset_mid: 0,
    offset_hi: 0,
    zero: 0,
};

#[repr(C, align(16))]
struct Idt {
    entries: [IdtEntry; 256],
}

static mut IDT: Idt = Idt { entries: [ZERO_ENTRY; 256] };
static mut IDTR: DescPtr = DescPtr { limit: 0, base: 0 };

unsafe fn set_idt(vec: usize, addr: u64, dpl3: bool, ist: u8) {
    IDT.entries[vec] = IdtEntry {
        offset_lo: (addr & 0xFFFF) as u16,
        selector: 0x08,
        ist,
        type_attr: if dpl3 { 0xEE } else { 0x8E },
        offset_mid: ((addr >> 16) & 0xFFFF) as u16,
        offset_hi: ((addr >> 32) & 0xFFFF_FFFF) as u32,
        zero: 0,
    };
}

pub unsafe fn init() {
    // GDT: 0 null, 1 kcode, 2 kdata, 3 ucode, 4 udata, 5/6 TSS
    let tss_base = core::ptr::addr_of!(TSS) as u64;
    let tss_limit = 103u64;
    let tss_lo = (tss_limit & 0xFFFF)
        | ((tss_base & 0xFF_FFFF) << 16)
        | (0x89u64 << 40)
        | (((tss_base >> 24) & 0xFF) << 56);
    let tss_hi = tss_base >> 32;

    GDT.entries[0] = 0;
    GDT.entries[1] = 0x00AF_9A00_0000_FFFF; // kernel code (64-bit)
    GDT.entries[2] = 0x00CF_9200_0000_FFFF; // kernel data
    GDT.entries[3] = 0x00AF_FA00_0000_FFFF; // user code (64-bit)
    GDT.entries[4] = 0x00CF_F200_0000_FFFF; // user data
    GDT.entries[5] = tss_lo;
    GDT.entries[6] = tss_hi;

    GDTR = DescPtr {
        limit: 7 * 8 - 1,
        base: core::ptr::addr_of!(GDT) as u64,
    };
    gdt_load(core::ptr::addr_of!(GDTR));

    TSS.ist1 = core::ptr::addr_of!(DF_STACK) as u64 + 8192;
    TSS.iomap_base = 104;
    asm!("ltr ax", in("ax") 0x28u16);

    set_idt(0, isr0 as *const () as u64, false, 0);
    set_idt(6, isr6 as *const () as u64, false, 0);
    set_idt(8, isr8 as *const () as u64, false, 1);
    set_idt(13, isr13 as *const () as u64, false, 0);
    set_idt(14, isr14 as *const () as u64, false, 0);
    set_idt(32, isr32 as *const () as u64, false, 0);
    set_idt(0x80, isr128 as *const () as u64, true, 0);

    IDTR = DescPtr {
        limit: (256 * 16 - 1) as u16,
        base: core::ptr::addr_of!(IDT) as u64,
    };
    asm!("lidt [{}]", in(reg) core::ptr::addr_of!(IDTR));

    // PIC remap: IRQ0..15 -> vectors 32..47
    outb(0x20, 0x11);
    outb(0xA0, 0x11);
    outb(0x21, 0x20);
    outb(0xA1, 0x28);
    outb(0x21, 0x04);
    outb(0xA1, 0x02);
    outb(0x21, 0x01);
    outb(0xA1, 0x01);
    outb(0x21, 0xFE); // unmask IRQ0 only
    outb(0xA1, 0xFF);

    // PIT channel 0 at 100 Hz
    let div: u16 = 11932;
    outb(0x43, 0x36);
    outb(0x40, (div & 0xFF) as u8);
    outb(0x40, (div >> 8) as u8);
}

pub unsafe fn set_tss_rsp0(v: u64) {
    TSS.rsp0 = v;
}

pub unsafe fn eoi() {
    outb(0x20, 0x20);
}
