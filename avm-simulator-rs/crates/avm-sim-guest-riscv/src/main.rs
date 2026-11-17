#![no_std]
#![no_main]

extern crate alloc;

use core::alloc::{GlobalAlloc, Layout};
use core::arch::global_asm;
use core::cell::UnsafeCell;
use core::panic::PanicInfo;

use avm_sim_crypto::Fr;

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
}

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
        let next = &mut *self.next.get();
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

#[unsafe(no_mangle)]
extern "C" fn guest_main() {
    let x = Fr::from_u64(core::hint::black_box(7));
    core::hint::black_box(avm_sim_crypto::poseidon2::hash(&[x, x * x]));
    let mut lanes = [core::hint::black_box(1u64); 25];
    avm_sim_crypto::keccakf1600(&mut lanes);
    core::hint::black_box(lanes);
    core::hint::black_box(avm_sim_crypto::sha256_compression(
        &[0; 8],
        &[core::hint::black_box(1); 16],
    ));
    core::hint::black_box(avm_sim_crypto::Point::new(x, x).is_on_curve());
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    loop {
        // SAFETY: `ebreak` only traps to the environment.
        unsafe { core::arch::asm!("ebreak") };
    }
}
