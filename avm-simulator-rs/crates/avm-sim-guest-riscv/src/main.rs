//! Bare-metal RISC-V entry point of the AVM simulator guest.
//!
//! A placeholder platform shim (see README.md): it reads the input blob from the `.guest_input`
//! section, runs [`avm_sim_guest::run`], and writes the result to the `.guest_output` section. A
//! concrete zkVM replaces this crate with that VM's entry point and I/O.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::vec::Vec;
use core::alloc::{GlobalAlloc, Layout};
use core::arch::global_asm;
use core::cell::UnsafeCell;
use core::panic::PanicInfo;

global_asm!(
    ".section .text._start",
    ".global _start",
    "_start:",
    "  la sp, _stack_top",
    "  call guest_main",
    "1:",
    "  ebreak",
    "  j 1b",
);

unsafe extern "C" {
    static mut _heap_start: u8;
    static mut _heap_end: u8;
    static mut _guest_input_start: u8;
    static mut _guest_input_end: u8;
    static mut _guest_output_start: u8;
    static mut _guest_output_end: u8;
}

/// Output status words.
const STATUS_OK: u32 = 0;
const STATUS_OUTPUT_TOO_LARGE: u32 = 0x100;
const STATUS_INPUT_TOO_LARGE: u32 = 0x101;
const STATUS_PANIC: u32 = 0x102;

/// Never frees. The guest is single-threaded, so no synchronisation is needed.
struct BumpAllocator {
    next: UnsafeCell<usize>,
}

// SAFETY: the guest runs on a single hart with no interrupts.
unsafe impl Sync for BumpAllocator {}

// SAFETY: every returned block lies in [_heap_start, _heap_end), is suitably aligned, and is never
// handed out twice.
unsafe impl GlobalAlloc for BumpAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let heap_start = core::ptr::addr_of_mut!(_heap_start) as usize;
        let heap_end = core::ptr::addr_of_mut!(_heap_end) as usize;
        // SAFETY: single-threaded; no other reference to `next` exists while this runs.
        let next = unsafe { &mut *self.next.get() };
        if *next == 0 {
            *next = heap_start;
        }
        let Some(start) = next.checked_add(layout.align() - 1).map(|v| v & !(layout.align() - 1))
        else {
            return core::ptr::null_mut();
        };
        let Some(end) = start.checked_add(layout.size()) else {
            return core::ptr::null_mut();
        };
        if end > heap_end {
            return core::ptr::null_mut();
        }
        *next = end;
        start as *mut u8
    }

    unsafe fn dealloc(&self, _ptr: *mut u8, _layout: Layout) {}
}

#[global_allocator]
static ALLOCATOR: BumpAllocator = BumpAllocator { next: UnsafeCell::new(0) };

fn region(start: *mut u8, end: *mut u8) -> (*mut u8, usize) {
    (start, (end as usize).saturating_sub(start as usize))
}

/// Reads `[len: u32 LE][bytes]` from the input section with volatile reads, so the compiler
/// cannot assume anything about memory the host fills in.
fn read_input() -> Option<Vec<u8>> {
    let (base, capacity) = region(
        core::ptr::addr_of_mut!(_guest_input_start),
        core::ptr::addr_of_mut!(_guest_input_end),
    );
    let mut len_bytes = [0u8; 4];
    for (i, b) in len_bytes.iter_mut().enumerate() {
        // SAFETY: the input section is at least 4 bytes long.
        *b = unsafe { core::ptr::read_volatile(base.add(i)) };
    }
    let len = u32::from_le_bytes(len_bytes) as usize;
    if len > capacity.saturating_sub(4) {
        return None;
    }
    // SAFETY: `4 + len` bytes fit in the input section.
    Some((0..len).map(|i| unsafe { core::ptr::read_volatile(base.add(4 + i)) }).collect())
}

/// Writes `[status: u32 LE][len: u32 LE][bytes]` to the output section.
fn write_output(status: u32, bytes: &[u8]) {
    let (base, capacity) = region(
        core::ptr::addr_of_mut!(_guest_output_start),
        core::ptr::addr_of_mut!(_guest_output_end),
    );
    let (status, bytes) = if bytes.len() > capacity.saturating_sub(8) {
        (STATUS_OUTPUT_TOO_LARGE, &[][..])
    } else {
        (status, bytes)
    };
    let header = [status.to_le_bytes(), (bytes.len() as u32).to_le_bytes()];
    for (i, b) in header.iter().flatten().chain(bytes).enumerate() {
        // SAFETY: the header and `bytes` fit in the output section.
        unsafe { core::ptr::write_volatile(base.add(i), *b) };
    }
}

#[unsafe(no_mangle)]
extern "C" fn guest_main() {
    let Some(input) = read_input() else {
        write_output(STATUS_INPUT_TOO_LARGE, &[]);
        return;
    };
    match avm_sim_guest::run(&input) {
        Ok(output) => write_output(STATUS_OK, &output),
        Err(e) => write_output(e.code(), &[]),
    }
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    write_output(STATUS_PANIC, &[]);
    loop {
        // SAFETY: `ebreak` only traps to the environment.
        unsafe { core::arch::asm!("ebreak") };
    }
}
