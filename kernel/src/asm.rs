//! Entry point, trap stubs and context switch code.

use core::arch::global_asm;

#[repr(C, packed)]
pub struct DescPtr {
    pub limit: u16,
    pub base: u64,
}

#[repr(C)]
pub struct TrapFrame {
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rbp: u64,
    pub rdi: u64,
    pub rsi: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rbx: u64,
    pub rax: u64,
    pub vector: u64,
    pub error: u64,
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
}

global_asm!(
    r#"
.section .text.entry,"ax"
.global _start
_start:
    lea rsp, [rip + __stack_top]
    lea rdi, [rip + __bss_start]
    lea rcx, [rip + __bss_end]
    sub rcx, rdi
    xor eax, eax
    cld
    rep stosb
    call kmain
kernel_hang:
    cli
    hlt
    jmp kernel_hang
"#
);

global_asm!(
    r#"
.section .text

.global isr0
isr0:
    push 0
    push 0
    jmp trap_common

.global isr6
isr6:
    push 0
    push 6
    jmp trap_common

.global isr8
isr8:
    push 8
    jmp trap_common

.global isr13
isr13:
    push 13
    jmp trap_common

.global isr14
isr14:
    push 14
    jmp trap_common

.global isr32
isr32:
    push 0
    push 32
    jmp trap_common

.global isr128
isr128:
    push 0
    push 128
    jmp trap_common

.global trap_common
trap_common:
    push rax
    push rbx
    push rcx
    push rdx
    push rsi
    push rdi
    push rbp
    push r8
    push r9
    push r10
    push r11
    push r12
    push r13
    push r14
    push r15
    mov rdi, rsp
    call trap_handler

.global trap_exit
trap_exit:
    pop r15
    pop r14
    pop r13
    pop r12
    pop r11
    pop r10
    pop r9
    pop r8
    pop rbp
    pop rdi
    pop rsi
    pop rdx
    pop rcx
    pop rbx
    pop rax
    add rsp, 16
    iretq

.global context_switch
context_switch:
    push rbp
    push rbx
    push r12
    push r13
    push r14
    push r15
    mov [rdi], rsp
    mov rsp, rsi
    pop r15
    pop r14
    pop r13
    pop r12
    pop rbx
    pop rbp
    ret

.global gdt_load
gdt_load:
    lgdt [rdi]
    push 0x08
    lea rax, [rip + gdt_cs_done]
    push rax
    retfq
gdt_cs_done:
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov fs, ax
    mov gs, ax
    mov ss, ax
    ret
"#
);

extern "C" {
    pub fn context_switch(old: *mut u64, new: u64);
    pub fn trap_exit();
    pub fn gdt_load(gdtr: *const DescPtr);
    pub fn isr0();
    pub fn isr6();
    pub fn isr8();
    pub fn isr13();
    pub fn isr14();
    pub fn isr32();
    pub fn isr128();
}
