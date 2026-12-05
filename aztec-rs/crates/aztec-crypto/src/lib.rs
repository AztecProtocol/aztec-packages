//! Field and hash primitives for Aztec's zkVM guests.
//!
//! No code outside this crate names an arkworks type, so the backend can be replaced (for example
//! by a zkVM-accelerated field) without touching the simulator.
#![no_std]

extern crate alloc;

/// `x op &y` and `x op= &y` for a `Copy` field type, for generic code that borrows its operands.
macro_rules! borrowed_operand_ops {
    ($t:ty) => {
        impl core::ops::Add<&$t> for $t {
            type Output = $t;
            fn add(self, rhs: &$t) -> $t {
                self + *rhs
            }
        }
        impl core::ops::Sub<&$t> for $t {
            type Output = $t;
            fn sub(self, rhs: &$t) -> $t {
                self - *rhs
            }
        }
        impl core::ops::Mul<&$t> for $t {
            type Output = $t;
            fn mul(self, rhs: &$t) -> $t {
                self * *rhs
            }
        }
        impl core::ops::AddAssign<&$t> for $t {
            fn add_assign(&mut self, rhs: &$t) {
                *self = *self + *rhs;
            }
        }
        impl core::ops::SubAssign<&$t> for $t {
            fn sub_assign(&mut self, rhs: &$t) {
                *self = *self - *rhs;
            }
        }
        impl core::ops::MulAssign<&$t> for $t {
            fn mul_assign(&mut self, rhs: &$t) {
                *self = *self * *rhs;
            }
        }
    };
}

pub mod advice;
mod affine;
pub mod blake3;
pub mod bls12_381;
pub mod buckets;
mod fq;
mod fr;
mod g1;
pub mod grumpkin;
pub mod keccak;
mod limbs;
pub mod msm;
pub mod poseidon2;
pub mod rising;
pub mod sha256;
#[cfg(zkvm = "sp1")]
mod sp1;
#[cfg(zkvm = "zisk")]
mod zisk;

borrowed_operand_ops!(Fr);
borrowed_operand_ops!(Fq);

pub use blake3::blake3_compression;
pub use fq::Fq;
pub use fr::{Fr, FrKey};
pub use g1::{G1, G1Adder};
pub use grumpkin::Point;
pub use keccak::{Keccak256, keccak256, keccakf1600};
pub use sha256::{Sha256, sha256, sha256_compression};
