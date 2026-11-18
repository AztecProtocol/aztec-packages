//! The AVM simulator's generic guest as an SP1 program. It reads an encoded `GuestInput`
//! (`avm_sim_guest::encode_input`) as 64-bit words, simulates the transaction and commits a summary of the result
//! (`avm_sim_guest::summarize_output`) as the public values; with the `full-output` feature it
//! commits the whole encoded `GuestOutput` instead. A guest error panics, so the program exits with a non-zero code and no
//! valid proof of it exists; a transaction revert is not an error, the revert code reports it.
//!
//! Advised values (field inverses, see `avm_sim_guest::advice`) are computed in SP1's
//! unconstrained mode and checked by the simulator.
//!
//! **Unconstrained**: the simulation trusts the DB answers of its input (see `avm-sim-guest`).
//!
//! The `cycle-tracker-report-*` lines attribute cycles to each stage in SP1's execution report
//! when the host enables `sp1-sdk`'s `profiling` feature; otherwise the executor just prints them.
#![no_main]
sp1_zkvm::entrypoint!(main);

use avm_sim_guest::GuestError;
use avm_sim_guest::advice::{Advisor, Request};

/// Computes advised values in SP1's unconstrained mode, whatever they are. SP1 executes that mode
/// without proving it and undoes its memory writes when it ends, so the value leaves through the
/// hint stream and the proven execution reads it back; the simulator checks it.
struct Unconstrained;

impl Advisor for Unconstrained {
    fn advise(&self, _request: Request<'_>, out: &mut [u8], compute: &mut dyn FnMut(&mut [u8])) {
        // SAFETY: the block between the two syscalls only computes and writes to the hint stream;
        // SP1 restores the registers and memory of the entry point when it exits.
        if unsafe { sp1_zkvm::lib::syscall_enter_unconstrained() } {
            compute(out);
            sp1_zkvm::io::hint_slice(out);
            unsafe { sp1_zkvm::lib::syscall_exit_unconstrained() };
        }
        // A hint read must go to memory never written before, which `read_vec` provides.
        let advice = sp1_zkvm::io::read_vec();
        assert_eq!(advice.len(), out.len(), "advice of the wrong size");
        out.copy_from_slice(&advice);
    }
}

fn check<T>(result: Result<T, GuestError>) -> T {
    result.unwrap_or_else(|e| panic!("avm-sim guest error {}: {e:?}", e.code()))
}

/// `bytes` as the 64-bit words it holds, where they are. SP1 reads each input to an address aligned
/// for words, so the words of an encoded input need no copy.
fn as_words(bytes: &[u8]) -> &[u64] {
    assert!(
        bytes.len().is_multiple_of(8) && bytes.as_ptr().cast::<u64>().is_aligned(),
        "the input is not whole words aligned for them"
    );
    // SAFETY: the pointer is aligned for `u64` and valid for reading `bytes.len()` bytes, which is
    // `bytes.len() / 8` words; any eight bytes are a valid `u64`, and the slice borrows `bytes`.
    unsafe { core::slice::from_raw_parts(bytes.as_ptr().cast(), bytes.len() / 8) }
}

pub fn main() {
    let input = sp1_zkvm::io::read_vec();

    println!("cycle-tracker-report-start: decode");
    let input = check(avm_sim_guest::decode_input(as_words(&input)));
    println!("cycle-tracker-report-end: decode");

    println!("cycle-tracker-report-start: simulate");
    let output = check(avm_sim_guest::simulate_with_advisor(&input, &Unconstrained));
    println!("cycle-tracker-report-end: simulate");

    #[cfg(feature = "full-output")]
    {
        println!("cycle-tracker-report-start: encode");
        let output = check(avm_sim_guest::encode_output(&output));
        println!("cycle-tracker-report-end: encode");

        println!("cycle-tracker-report-start: commit");
        sp1_zkvm::io::commit_slice(&output);
        println!("cycle-tracker-report-end: commit");
    }

    #[cfg(not(feature = "full-output"))]
    {
        println!("cycle-tracker-report-start: commit");
        sp1_zkvm::io::commit_slice(&avm_sim_guest::summarize_output(&output));
        println!("cycle-tracker-report-end: commit");
    }
}
