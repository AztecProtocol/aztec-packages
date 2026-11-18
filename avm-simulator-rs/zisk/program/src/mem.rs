//! `memcpy`, `memmove`, `memset` and `memcmp` as ordinary instructions, for the `no-dma` feature.
//!
//! ziskos defines these C functions with ZisK's DMA precompiles, and ZisK's compiler lowers most
//! copies to the same instructions itself unless its `zisk-dma` target feature is off. Each kind of
//! DMA operation a guest uses adds segments of a fixed size to every proof, however little it is
//! used, while SP1 runs these functions as instructions. `build.rs` points the linker's symbols at
//! these functions instead (`--defsym`). The crate is `no_builtins`, so the compiler does not turn
//! their loops back into calls to the functions themselves.

use core::ffi::c_int;

const WORD: usize = 8;

/// Whether `a` and `b` are at the same offset from a word boundary, so that both reach one at once.
fn co_aligned(a: usize, b: usize) -> bool {
    (a ^ b) % WORD == 0
}

/// Copies `n` bytes from the start, as `memcpy` and a `memmove` to a lower address do.
///
/// # Safety
///
/// `src` must be valid for reading and `dest` for writing `n` bytes, and `dest` must not be above
/// `src` in an overlap.
unsafe fn copy_forward(dest: *mut u8, src: *const u8, n: usize) {
    let mut i = 0;
    if co_aligned(dest as usize, src as usize) {
        while i < n && (dest as usize + i) % WORD != 0 {
            unsafe { *dest.add(i) = *src.add(i) };
            i += 1;
        }
        while i + WORD <= n {
            unsafe { *dest.add(i).cast::<u64>() = *src.add(i).cast::<u64>() };
            i += WORD;
        }
    }
    while i < n {
        unsafe { *dest.add(i) = *src.add(i) };
        i += 1;
    }
}

/// Copies `n` bytes from the end, as a `memmove` to a higher address does.
///
/// # Safety
///
/// As [`copy_forward`], with `dest` not below `src` in an overlap.
unsafe fn copy_backward(dest: *mut u8, src: *const u8, n: usize) {
    let mut i = n;
    if co_aligned(dest as usize, src as usize) {
        while i > 0 && (dest as usize + i) % WORD != 0 {
            i -= 1;
            unsafe { *dest.add(i) = *src.add(i) };
        }
        while i >= WORD {
            i -= WORD;
            unsafe { *dest.add(i).cast::<u64>() = *src.add(i).cast::<u64>() };
        }
    }
    while i > 0 {
        i -= 1;
        unsafe { *dest.add(i) = *src.add(i) };
    }
}

/// # Safety
///
/// As C's `memcpy`.
#[no_mangle]
pub unsafe extern "C" fn avm_sim_memcpy(dest: *mut u8, src: *const u8, n: usize) -> *mut u8 {
    unsafe { copy_forward(dest, src, n) };
    dest
}

/// # Safety
///
/// As C's `memmove`.
#[no_mangle]
pub unsafe extern "C" fn avm_sim_memmove(dest: *mut u8, src: *const u8, n: usize) -> *mut u8 {
    if (dest as usize).wrapping_sub(src as usize) >= n {
        unsafe { copy_forward(dest, src, n) };
    } else {
        unsafe { copy_backward(dest, src, n) };
    }
    dest
}

/// # Safety
///
/// As C's `memset`.
#[no_mangle]
pub unsafe extern "C" fn avm_sim_memset(s: *mut u8, c: c_int, n: usize) -> *mut u8 {
    let byte = c as u8;
    let word = u64::from_ne_bytes([byte; WORD]);
    let mut i = 0;
    while i < n && (s as usize + i) % WORD != 0 {
        unsafe { *s.add(i) = byte };
        i += 1;
    }
    while i + WORD <= n {
        unsafe { *s.add(i).cast::<u64>() = word };
        i += WORD;
    }
    while i < n {
        unsafe { *s.add(i) = byte };
        i += 1;
    }
    s
}

/// # Safety
///
/// As C's `memcmp`.
#[no_mangle]
pub unsafe extern "C" fn avm_sim_memcmp(a: *const u8, b: *const u8, n: usize) -> c_int {
    let mut i = 0;
    if co_aligned(a as usize, b as usize) {
        while i < n && (a as usize + i) % WORD != 0 {
            let (x, y) = unsafe { (*a.add(i), *b.add(i)) };
            if x != y {
                return c_int::from(x) - c_int::from(y);
            }
            i += 1;
        }
        // Skips equal words; the bytes of the first word that differs are compared below.
        while i + WORD <= n && unsafe { *a.add(i).cast::<u64>() == *b.add(i).cast::<u64>() } {
            i += WORD;
        }
    }
    while i < n {
        let (x, y) = unsafe { (*a.add(i), *b.add(i)) };
        if x != y {
            return c_int::from(x) - c_int::from(y);
        }
        i += 1;
    }
    0
}
