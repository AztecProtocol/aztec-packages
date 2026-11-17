/* Single RAM region holding code, data, the I/O sections, the heap and the stack. */
MEMORY
{
  RAM : ORIGIN = 0x80000000, LENGTH = 1024M
}

ENTRY(_start)

SECTIONS
{
  .text : ALIGN(4)
  {
    KEEP(*(.text._start))
    *(.text .text.*)
  } > RAM

  .rodata : ALIGN(8)
  {
    *(.srodata .srodata.*)
    *(.rodata .rodata.*)
  } > RAM

  .data : ALIGN(8)
  {
    *(.sdata .sdata.*)
    *(.data .data.*)
  } > RAM

  .bss (NOLOAD) : ALIGN(8)
  {
    *(.sbss .sbss.*)
    *(.bss .bss.*)
  } > RAM

  /* [len: u32 LE][bytes], filled by the host before execution. */
  .guest_input (NOLOAD) : ALIGN(8)
  {
    _guest_input_start = .;
    . += 256M;
    _guest_input_end = .;
  } > RAM

  /* [status: u32 LE][len: u32 LE][bytes], read by the host after execution. */
  .guest_output (NOLOAD) : ALIGN(8)
  {
    _guest_output_start = .;
    . += 16M;
    _guest_output_end = .;
  } > RAM

  .heap (NOLOAD) : ALIGN(16)
  {
    _heap_start = .;
    . += 512M;
    _heap_end = .;
  } > RAM

  .stack (NOLOAD) : ALIGN(16)
  {
    . += 64M;
    _stack_top = .;
  } > RAM

  /DISCARD/ : { *(.eh_frame .eh_frame_hdr) }
}
