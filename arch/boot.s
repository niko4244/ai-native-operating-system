# Wave 1 boot sector. Loaded by BIOS at 0x7C00.
# Loads stage2 (32 sectors from LBA 1) to 0x8000 and jumps there.
.intel_syntax noprefix
.code16
.section .text
.global _boot_start
_boot_start:
    cli
    xor ax, ax
    mov ds, ax
    mov es, ax
    mov ss, ax
    mov sp, 0x7C00
    sti
    mov [boot_drive], dl
    mov ah, 0x42
    mov dl, [boot_drive]
    mov si, offset dap
    int 0x13
    jc disk_error

    # far jump to 0x0000:0x8000
    .byte 0xEA
    .word 0x8000
    .word 0x0000

disk_error:
    mov si, offset err_msg
print_loop:
    lodsb
    test al, al
    jz hang
    mov ah, 0x0E
    int 0x10
    jmp print_loop
hang:
    cli
    hlt
    jmp hang

boot_drive:
    .byte 0
err_msg:
    .asciz "boot read error\r\n"

.align 4
dap:
    .byte 0x10          # size
    .byte 0x00          # reserved
    .word 32            # sector count
    .word 0x0000        # destination offset
    .word 0x0800        # destination segment (0x8000)
    .quad 1             # start LBA

.org 510
.word 0xAA55
