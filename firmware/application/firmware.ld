/* The firmware's place in the CH569: the application's part of the code flash, from 0x1000,
   where our bootloader enters it (firmware/bootloader/DESIGN.md, "Flash layout"). */

ENTRY(_start)

MEMORY
{
  /* Up to 0x63000: the sector there is where a new bootloader waits while it is installed. */
  APPLICATION (rx) : ORIGIN = 0x00001000, LENGTH = 0x62000
  RAMS (rw)        : ORIGIN = 0x20000000, LENGTH = 16K
}

__stack_top = ORIGIN(RAMS) + LENGTH(RAMS);
/* Code above 64 KiB runs several times slower with the memory split this board needs
   (firmware/bootloader/README.md, "On a device"). */
__fast_end = 0x00010000;

SECTIONS
{
  .text :
  {
    KEEP(*(.start))
    *(.text .text.*)
    *(.rodata .rodata.*)
    *(.srodata .srodata.*)
    . = ALIGN(4);
  } > APPLICATION

  /* Copied into RAM by the start-up code. */
  .data : ALIGN(4)
  {
    __data_start = .;
    *(.data .data.*)
    *(.sdata .sdata.*)
    . = ALIGN(4);
    __data_end = .;
  } > RAMS AT > APPLICATION
  __data_load = LOADADDR(.data);

  /* Cleared by the start-up code. */
  .bss (NOLOAD) : ALIGN(4)
  {
    __bss_start = .;
    *(.sbss .sbss.*)
    *(.bss .bss.*)
    *(COMMON)
    . = ALIGN(4);
    __bss_end = .;
  } > RAMS

  __image_end = LOADADDR(.data) + SIZEOF(.data);

  /DISCARD/ : { *(.eh_frame) *(.eh_frame_hdr) *(.comment) *(.riscv.attributes) *(.note*) }
}

ASSERT(__image_end <= __fast_end, "the firmware passes 64 KiB, above which code runs several times slower")
ASSERT(__bss_end <= __stack_top - 2048, "less than 2 KiB of stack are left")
