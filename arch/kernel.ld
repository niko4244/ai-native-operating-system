ENTRY(_start)

SECTIONS {
    . = 0x100000;
    .text : {
        KEEP(*(.text.entry))
        *(.text .text.*)
    }
    .rodata : { *(.rodata .rodata.*) }
    .data : { *(.data .data.*) }
    .bss : {
        __bss_start = .;
        *(.bss .bss.*)
        *(COMMON)
        __bss_end = .;
    }
    . = ALIGN(16);
    .stack (NOLOAD) : {
        . += 0x40000;
        __stack_top = .;
    }
    __kernel_end = .;
    /DISCARD/ : {
        *(.eh_frame*)
        *(.comment*)
        *(.note*)
        *(.init_array*)
        *(.fini_array*)
    }
}
