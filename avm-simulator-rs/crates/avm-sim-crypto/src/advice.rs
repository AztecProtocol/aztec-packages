//! Values computed outside the proof and checked inside it.
//!
//! A zkVM proves every instruction its guest executes, but some values are much cheaper to check
//! than to compute. A BN254 field inverse takes tens of thousands of RISC-V instructions to compute
//! and one multiplication to check. [`advise`] (or the [`advice!`](crate::advice!) macro) obtains
//! such a value from an [`Advisor`] and returns it only once a check accepts it. A value that fails
//! the check or does not decode stops the program: in a zkVM, no valid proof of that execution
//! exists. The check must therefore accept only the right value.
//!
//! The advisor decides where the computation runs, and the program chooses the advisor:
//! - [`InPlace`] runs it in place, for native builds and tests;
//! - on SP1 it runs in SP1's unconstrained mode, whose execution is not proven, and the value
//!   returns through SP1's hint stream (see the SP1 program in `sp1/program`);
//! - on a zkVM without such a mode, a native run can record each value and the zkVM run read them
//!   back from its input, in the same order.
//!
//! The crates of the simulator stay free of zkVM dependencies: the advisor is a trait object passed
//! down from the program.

/// Where advised values are computed.
pub trait Advisor {
    /// Fills `out` with the encoding of an advised value. `compute` writes the honest encoding into
    /// its argument; the advisor may run it anywhere, or obtain the bytes some other way. The caller
    /// checks whatever ends up in `out`.
    fn advise(&self, out: &mut [u8], compute: &mut dyn FnMut(&mut [u8]));
}

/// Runs every computation in place.
#[derive(Clone, Copy, Debug, Default)]
pub struct InPlace;

impl Advisor for InPlace {
    fn advise(&self, out: &mut [u8], compute: &mut dyn FnMut(&mut [u8])) {
        compute(out);
    }
}

/// The largest encoding of an advised value.
pub const MAX_ADVICE_BYTES: usize = 64;

/// A value that can be advised: it has a fixed-size encoding, and decoding rejects bytes that do
/// not encode a valid value.
pub trait Advice: Sized {
    /// The size of the encoding, at most [`MAX_ADVICE_BYTES`].
    const BYTES: usize;
    /// Writes the encoding into `out`, which is [`Advice::BYTES`] long.
    fn encode(&self, out: &mut [u8]);
    /// `None` if `bytes` is not the encoding of a valid value.
    fn decode(bytes: &[u8]) -> Option<Self>;
}

/// Obtains a value from `advisor`, computed by `compute` where the advisor runs it, and returns it
/// once `check` accepts it.
///
/// # Panics
///
/// If the advised bytes do not decode or the value fails `check`. That only happens when the
/// advisor returns something other than what `compute` produces, which in a zkVM means a dishonest
/// prover: stopping the program leaves no valid proof.
pub fn advise<T: Advice>(
    advisor: &dyn Advisor,
    compute: impl FnOnce() -> T,
    check: impl FnOnce(&T) -> bool,
) -> T {
    let mut buffer = [0u8; MAX_ADVICE_BYTES];
    let Some(out) = buffer.get_mut(..T::BYTES) else {
        panic!("advice encodings are at most {MAX_ADVICE_BYTES} bytes")
    };
    let mut compute = Some(compute);
    advisor.advise(out, &mut |out| {
        if let Some(compute) = compute.take() {
            compute().encode(out);
        }
    });
    match T::decode(out) {
        Some(value) if check(&value) => value,
        _ => panic!("advice rejected"),
    }
}

/// Obtains a value from an [`Advisor`] and returns it once a check accepts it (see [`advise`]):
///
/// ```
/// # use avm_sim_crypto::{Fr, advice, advice::InPlace};
/// let x = Fr::from_u64(3);
/// let inverse = advice!(&InPlace, compute: x.inverse().unwrap_or(Fr::ZERO),
///                       check: |inverse| *inverse * x == Fr::ONE);
/// assert_eq!(inverse * x, Fr::ONE);
/// ```
#[macro_export]
macro_rules! advice {
    ($advisor:expr, compute: $compute:expr, check: |$value:ident| $check:expr $(,)?) => {
        $crate::advice::advise($advisor, || $compute, |$value| $check)
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Fr;

    /// Returns fixed bytes instead of running the computation, as a dishonest prover could.
    struct Fixed([u8; 32]);

    impl Advisor for Fixed {
        fn advise(&self, out: &mut [u8], _compute: &mut dyn FnMut(&mut [u8])) {
            out.copy_from_slice(&self.0);
        }
    }

    fn encoding(v: Fr) -> [u8; 32] {
        let mut bytes = [0u8; 32];
        v.encode(&mut bytes);
        bytes
    }

    #[test]
    fn in_place_runs_the_computation() {
        let x = Fr::from_u64(5);
        let inverse = advice!(&InPlace, compute: x.inverse().unwrap_or(Fr::ZERO),
                              check: |inverse| *inverse * x == Fr::ONE);
        assert_eq!(inverse * x, Fr::ONE);
    }

    #[test]
    fn a_correct_advised_value_is_accepted() {
        let x = Fr::from_u64(5);
        let right = x.inverse().unwrap_or(Fr::ZERO);
        let advisor = Fixed(encoding(right));
        assert_eq!(advise(&advisor, || Fr::ZERO, |v| *v * x == Fr::ONE), right);
    }

    #[test]
    #[should_panic(expected = "advice rejected")]
    fn a_wrong_value_is_rejected() {
        let x = Fr::from_u64(5);
        let advisor = Fixed(encoding(Fr::from_u64(2)));
        advise(&advisor, || Fr::ZERO, |v| *v * x == Fr::ONE);
    }

    #[test]
    #[should_panic(expected = "advice rejected")]
    fn a_non_canonical_encoding_is_rejected() {
        // The modulus itself is not a valid field element.
        let mut bytes = [0u8; 32];
        for (chunk, limb) in bytes.chunks_exact_mut(8).zip(Fr::MODULUS_LIMBS) {
            chunk.copy_from_slice(&limb.to_le_bytes());
        }
        advise(&Fixed(bytes), || Fr::ZERO, |_| true);
    }

    #[test]
    fn field_elements_round_trip() {
        for v in [Fr::ZERO, Fr::ONE, -Fr::ONE, Fr::from_u128(u128::MAX)] {
            assert_eq!(Fr::decode(&encoding(v)), Some(v));
        }
        assert_eq!(Fr::decode(&[0u8; 31]), None);
    }
}
