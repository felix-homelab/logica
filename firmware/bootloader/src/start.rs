//! The first bytes of the image and the code that runs before `main`.
//!
//! The CH569 starts at address 0, which holds a jump. The word at `0x14` is the chip's
//! configuration word; `0xF7F9BF11` is the value WCH's start-up file puts there for "not set"
//! (`firmware/bootloader-research.md`, "The configuration word"), so it is placed on purpose and
//! no code lies at that offset. The words between say whose bootloader this is.
//!
//! Interrupts stay off: the bootloader polls. Anything that traps ends in a loop.

use core::arch::global_asm;

global_asm!(
    r#"
    .section .start, "ax"
    .globl _start
_start:
    .option push
    .option norvc
    j 1f
    .option pop
    .ascii "LGCA"               // 0x04: this is Logica's bootloader
    .word 0                     // 0x08: its version, not counted yet
    .word 0, 0                  // 0x0C, 0x10: not used
    .word 0xF7F9BF11            // 0x14: the configuration word, "not set"
1:
    csrci mstatus, 0x8
    la sp, __stack_top
    la t0, 2f
    csrw mtvec, t0
    j main
    .balign 4
2:
    j 2b
"#
);
