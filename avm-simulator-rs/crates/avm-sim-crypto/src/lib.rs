#![no_std]

use ark_ff::Field;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Fr(ark_bn254::Fr);

impl Fr {
    pub fn from_u64(v: u64) -> Self {
        Fr(ark_bn254::Fr::from(v))
    }
    pub fn square(&self) -> Self {
        Fr(self.0.square())
    }
}

impl core::ops::Mul for Fr {
    type Output = Fr;
    fn mul(self, rhs: Fr) -> Fr {
        Fr(self.0 * rhs.0)
    }
}
