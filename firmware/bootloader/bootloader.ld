/* The bootloader's place in the CH569: the first 4 KiB of the code flash, which the chip copies
   into RAM at power-on and runs at address 0 (firmware/bootloader-research.md). The application
   starts at 0x1000, so one byte more than 4,096 fails the build here. */

ENTRY(_start)

MEMORY
{
  BOOT (rx) : ORIGIN = 0x00000000, LENGTH = 0x1000
  RAMS (rw) : ORIGIN = 0x20000000, LENGTH = 16K
}

__stack_top = ORIGIN(RAMS) + LENGTH(RAMS);

SECTIONS
{
  .text :
  {
    KEEP(*(.start))
    *(.text .text.*)
    *(.rodata .rodata.*)
    *(.srodata .srodata.*)
    . = ALIGN(4);
    __image_end = .;
  } > BOOT

  /* The start-up code neither copies initialised data nor clears memory, so there must be none:
     the state lives on the stack and the USB buffers at fixed addresses in RAMX. */
  .data : { *(.data .data.*) *(.sdata .sdata.*) } > RAMS
  .bss (NOLOAD) : { *(.bss .bss.*) *(.sbss .sbss.*) *(COMMON) } > RAMS

  /DISCARD/ : { *(.eh_frame) *(.eh_frame_hdr) *(.comment) *(.riscv.attributes) *(.note*) }
}

ASSERT(SIZEOF(.data) == 0, "the bootloader has initialised data, which nothing copies into RAM")
ASSERT(SIZEOF(.bss) == 0, "the bootloader has static data, which nothing clears")
ASSERT(__image_end <= 0x1000, "the bootloader passes 0x1000, where the application starts")
