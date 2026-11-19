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

mod unconstrained;
mod words;

use avm_sim_guest::GuestError;
use unconstrained::Unconstrained;

fn check<T>(result: Result<T, GuestError>) -> T {
    result.unwrap_or_else(|e| panic!("avm-sim guest error {}: {e:?}", e.code()))
}

pub fn main() {
    let input = sp1_zkvm::io::read_vec();

    println!("cycle-tracker-report-start: decode");
    let input = check(avm_sim_guest::decode_input(words::as_words(&input)));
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
