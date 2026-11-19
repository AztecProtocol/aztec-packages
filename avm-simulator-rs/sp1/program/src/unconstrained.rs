//! Advised values from SP1's unconstrained mode, for both programs.

use avm_sim_crypto::advice::{Advisor, Request};

/// Computes advised values in SP1's unconstrained mode, whatever they are. SP1 executes that mode
/// without proving it and undoes its memory writes when it ends, so the value leaves through the
/// hint stream and the proven execution reads it back; the caller checks it.
pub struct Unconstrained;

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
