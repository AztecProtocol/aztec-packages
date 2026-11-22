//! Products of consecutive shifts of a field element: `Π_{i < n} (k + i + y_i)`, with most `y_i`
//! zero, as a permutation argument's public-input factors are once scaled.

use crate::Fr;

/// The product `Π_{i < n} (k + i + y_i)`, one factor at a time: [`RisingProduct::mul_next`]
/// multiplies by the next shift `k + i`, [`RisingProduct::mul_next_plus`] by `k + i + y`.
///
/// With a zkVM's multiplication precompile, which takes operands up to `2^256`, the shift is kept
/// unreduced, so that the next one is an increment of its low limb; in ZisK a factor `k + i` is
/// then one call whose parameters stay in memory. At most `2^64` factors.
pub struct RisingProduct {
    #[cfg(zkvm = "zisk")]
    product: crate::zisk::RisingProduct,
    #[cfg(not(zkvm = "zisk"))]
    product: Fr,
    #[cfg(zkvm = "sp1")]
    shift: crate::fr::Unreduced,
    #[cfg(not(mul_mod_precompile))]
    shift: Fr,
}

impl RisingProduct {
    /// The empty product, whose first factor will be `k + y_0`.
    pub fn new(k: Fr) -> RisingProduct {
        RisingProduct {
            #[cfg(zkvm = "zisk")]
            product: crate::zisk::RisingProduct::new(k.to_canonical_limbs()),
            #[cfg(not(zkvm = "zisk"))]
            product: Fr::ONE,
            #[cfg(zkvm = "sp1")]
            shift: k.unreduced(),
            #[cfg(not(mul_mod_precompile))]
            shift: k,
        }
    }

    /// Multiplies by `k + i`, the next factor with `y_i = 0`.
    #[inline(always)]
    pub fn mul_next(&mut self) {
        #[cfg(zkvm = "zisk")]
        self.product.mul_next();
        #[cfg(zkvm = "sp1")]
        {
            self.product = self.shift.mul(self.product.unreduced());
            self.shift.increment();
        }
        #[cfg(not(mul_mod_precompile))]
        {
            self.product *= self.shift;
            self.shift += Fr::ONE;
        }
    }

    /// Multiplies by `k + i + y`, the next factor.
    #[inline(always)]
    pub fn mul_next_plus(&mut self, y: &Fr) {
        #[cfg(zkvm = "zisk")]
        self.product.mul_next_plus(y.limbs());
        #[cfg(zkvm = "sp1")]
        {
            self.product = self.shift.add(*y).mul(self.product.unreduced());
            self.shift.increment();
        }
        #[cfg(not(mul_mod_precompile))]
        {
            self.product *= self.shift + *y;
            self.shift += Fr::ONE;
        }
    }

    /// The product so far.
    #[cfg(zkvm = "zisk")]
    pub fn value(&self) -> Fr {
        Fr::from_reduced_limbs(*self.product.value())
    }

    /// The product so far.
    #[cfg(not(zkvm = "zisk"))]
    pub fn value(&self) -> Fr {
        self.product
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Multiplies `product` and `expected` by the same factors: `k + i`, or `k + i + y` for the
    /// indices of `ys`.
    fn check(k: Fr, ys: &[(usize, Fr)], n: usize) {
        let mut product = RisingProduct::new(k);
        let mut expected = Fr::ONE;
        let mut shift = k;
        for i in 0..n {
            match ys.iter().find(|(j, _)| *j == i) {
                Some((_, y)) => {
                    product.mul_next_plus(y);
                    expected *= shift + *y;
                }
                None => {
                    product.mul_next();
                    expected *= shift;
                }
            }
            shift += Fr::ONE;
        }
        assert_eq!(product.value(), expected, "k = {k}");
    }

    #[test]
    fn products_of_shifts() {
        let y = Fr::from_be_bytes_reduce(&[0x5a; 32]);
        let ys = [(1, y), (4, -y), (5, -Fr::ONE)];
        check(Fr::from_be_bytes_reduce(&[0xa5; 32]), &ys, 9);
        check(Fr::from_be_bytes_reduce(&[0xa5; 32]), &[], 0);
        // The low limb carries.
        let carry = Fr::from_canonical_limbs([u64::MAX - 2, 5, 0, 0]).unwrap_or_default();
        check(carry, &ys, 9);
        // The unreduced shift passes the modulus: `p - 2 + i`.
        check(-Fr::from_u64(2), &[(0, y), (3, y)], 6);
        check(-Fr::from_u64(2), &[], 2);
    }
}
