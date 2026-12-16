# Wave 1 stage2. Loaded at 0x8000 (sectors 1..32).
# Switches to protected mode, reads the kernel from the disk with ATA PIO,
# sets up 2 MiB identity paging and enters long mode at 0x100000.
.intel_syntax noprefix
.section .text
.code16
.global _stage2_start
_stage2_start:
    cli
    xor ax, ax
    mov ds, ax
    mov es, ax
    mov ss, ax
    mov sp, 0x7000

    # Enable A20 (fast gate)
    in al, 0x92
    or al, 0x02
    out 0x92, al

    # Load GDT and enter 32-bit protected mode
    lgdt [gdt_desc]
    mov eax, cr0
    or eax, 1
    mov cr0, eax
    .byte 0x66, 0xEA
    .long pm32
    .word 0x08

.code32
pm32:
    cld
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov fs, ax
    mov gs, ax
    mov ss, ax
    mov esp, 0x90000

    call load_kernel

    # Clear page tables at 0x70000 (3 pages)
    mov edi, 0x70000
    xor eax, eax
    mov ecx, 3 * 1024
    rep stosd

    # PML4[0] -> PDPT 0x71000
    mov dword ptr [0x70000], 0x71003
    # PDPT[0] -> PD 0x72000
    mov dword ptr [0x71000], 0x72003

    # PD: 512 entries of 2 MiB identity pages covering 0..1 GiB
    mov edi, 0x72000
    mov eax, 0x83
    mov ecx, 512
pd_loop:
    mov [edi], eax
    add eax, 0x200000
    add edi, 8
    dec ecx
    jnz pd_loop

    # Enable PAE
    mov eax, cr4
    or eax, 0x20
    mov cr4, eax

    # CR3 = PML4
    mov eax, 0x70000
    mov cr3, eax

    # EFER.LME = 1
    mov ecx, 0xC0000080
    rdmsr
    or eax, 0x100
    wrmsr

    # Enable paging (PG | PE)
    mov eax, cr0
    or eax, 0x80000001
    mov cr0, eax

    # Far jump to 64-bit code segment 0x18
    .byte 0xEA
    .long lm64
    .word 0x18

disk_hang:
    cli
    hlt
    jmp disk_hang

code16_hang:
    jmp code16_hang

# Read the kernel: 1024 sectors from LBA 33 to 0x100000 (ATA PIO, primary master).
load_kernel:
    mov ebx, 33          # current LBA
    mov edi, 0x100000    # destination
    mov ebp, 1024        # sectors left
sector_loop:
    # wait until not busy
    mov dx, 0x1F7
w1:
    in al, dx
    test al, 0x80
    jnz w1

    # select drive + LBA high bits
    mov eax, ebx
    shr eax, 24
    and al, 0x0F
    or al, 0xE0
    mov dx, 0x1F6
    out dx, al

    # 400ns delay
    mov dx, 0x3F6
    in al, dx
    in al, dx
    in al, dx
    in al, dx

    # wait until not busy
    mov dx, 0x1F7
w2:
    in al, dx
    test al, 0x80
    jnz w2

    # sector count = 1
    mov dx, 0x1F2
    mov al, 1
    out dx, al

    # LBA low, mid, high
    mov eax, ebx
    mov dx, 0x1F3
    out dx, al
    mov eax, ebx
    shr eax, 8
    mov dx, 0x1F4
    out dx, al
    mov eax, ebx
    shr eax, 16
    mov dx, 0x1F5
    out dx, al

    # READ SECTORS
    mov dx, 0x1F7
    mov al, 0x20
    out dx, al

    # wait for DRQ or error
w3:
    mov dx, 0x1F7
    in al, dx
    test al, 0x80
    jnz w3
    test al, 0x01
    jnz disk_hang
    test al, 0x08
    jz w3

    # read 256 words
    mov dx, 0x1F0
    mov ecx, 256
    rep insw

    inc ebx
    dec ebp
    jnz sector_loop
    ret

.code64
lm64:
    mov ax, 0x20
    mov ds, ax
    mov es, ax
    mov fs, ax
    mov gs, ax
    mov ss, ax
    mov rsp, 0x90000
    mov eax, 0x100000
    jmp rax

.align 8
gdt:
    .quad 0
    .quad 0x00CF9A000000FFFF    # 0x08: 32-bit code
    .quad 0x00CF92000000FFFF    # 0x10: 32-bit data
    .quad 0x00AF9A000000FFFF    # 0x18: 64-bit code
    .quad 0x00CF92000000FFFF    # 0x20: 64-bit data
gdt_end:
gdt_desc:
    .word gdt_end - gdt - 1
    .long gdt
