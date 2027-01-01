//! The first bytes of the image and the code that runs before `main`.
//!
//! Our bootloader enters the application at `0x1000`, which holds a jump. The words after it
//! say what the image is: the mark `LGFW` (Logica's firmware; the bootloader's own image has
//! `LGCA` there, and a file with that mark is what the host accepts as a new bootloader) and
//! the version. The chip's configuration word belongs to the bootloader's image, not to this
//! one.
//!
//! Then: interrupts off, the stack, a trap handler, initialised data copied into RAM and the
//! rest of the static data cleared. Interrupts stay off, since the firmware polls; anything
//! that traps is noted in the record of a failure, with the cause and the address, and ends in a
//! loop, which the watchdog ends when the bootloader started it. The note is written on a fresh
//! stack, as the old one may be what went wrong, and a trap in it goes straight to the loop.

use core::arch::global_asm;

use logica_dla_firmware::identity::VERSION;

global_asm!(
    r#"
    .section .start, "ax"
    .globl _start
_start:
    .option push
    .option norvc
    j 1f
    .option pop
    .ascii "LGFW"                       // 0x04: this is Logica's firmware
    .byte {major}, {minor}, {patch}, 0  // 0x08: its version
1:
    csrci mstatus, 0x8
    la sp, __stack_top
    la t0, 6f
    csrw mtvec, t0

    la a0, __data_load
    la a1, __data_start
    la a2, __data_end
2:
    bgeu a1, a2, 3f
    lw t0, 0(a0)
    sw t0, 0(a1)
    addi a0, a0, 4
    addi a1, a1, 4
    j 2b
3:
    la a1, __bss_start
    la a2, __bss_end
4:
    bgeu a1, a2, 5f
    sw zero, 0(a1)
    addi a1, a1, 4
    j 4b
5:
    j main
    .balign 4
6:
    la t0, 7f
    csrw mtvec, t0
    la sp, __stack_top
    csrr a0, mcause
    csrr a1, mepc
    j trapped
    .balign 4
7:
    j 7b
"#,
    major = const VERSION[0],
    minor = const VERSION[1],
    patch = const VERSION[2],
);
