use crate::fields::{DotAcc, Field, Goldilocks};
use core::array;
use core::fmt::{Display, Formatter, Result};
use core::iter::{Product, Sum};
use core::ops::{Add, AddAssign, Index, IndexMut, Mul, MulAssign, Neg, Sub, SubAssign};

#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug)]
pub struct CubicExtensionField<F: Display> {
    pub value: [F; 3],
}

impl<F: Display> Index<usize> for CubicExtensionField<F> {
    type Output = F;

    #[inline]
    fn index(&self, idx: usize) -> &F {
        &self.value[idx]
    }
}

impl<F: Display> IndexMut<usize> for CubicExtensionField<F> {
    #[inline]
    fn index_mut(&mut self, idx: usize) -> &mut F {
        &mut self.value[idx]
    }
}

impl<F: Display> Display for CubicExtensionField<F> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        // Format the elements in the array as [a, b, c]
        write!(f, "[{}, {}, {}]", self.value[0], self.value[1], self.value[2])
    }
}

impl CubicExtensionField<Goldilocks> {
    pub fn zero() -> Self {
        Self { value: field_to_array(Goldilocks::ZERO) }
    }
    pub fn one() -> Self {
        Self { value: field_to_array(Goldilocks::ONE) }
    }
    pub fn two() -> Self {
        Self { value: field_to_array(Goldilocks::TWO) }
    }
    pub fn neg_one() -> Self {
        Self { value: field_to_array(Goldilocks::NEG_ONE) }
    }

    pub fn is_zero(&self) -> bool {
        self.value.iter().all(|&x| x.is_zero())
    }

    #[inline(always)]
    pub fn square(&self) -> Self {
        Self { value: cubic_square(&self.value) }
    }

    #[inline]
    pub fn pow(&self, mut exp: u64) -> Self {
        // result = 1
        let mut result = Self::one();
        // temp = self
        let mut base = *self;
        // while there are bits left in exp
        while exp > 0 {
            // if the low bit is set, multiply it into result
            if exp & 1 == 1 {
                result *= base;
            }
            // square the base each round
            base = base.square();
            // shift off the bit we just processed
            exp >>= 1;
        }
        result
    }

    pub fn inverse(&self) -> Self {
        Self { value: cubic_inv(&self.value) }
    }

    pub fn from_array(arr: &[Goldilocks]) -> Self {
        // Ensure the array has the correct size
        debug_assert!(arr.len() == 3, "Array must have length 3");

        let mut value: [Goldilocks; 3] = Default::default();
        value.copy_from_slice(arr);

        Self { value }
    }

    #[inline]
    pub fn sub_from_scalar(self, scalar: Goldilocks) -> Self {
        // destructure for clarity
        let [v0, v1, v2] = self.value;
        let zero = Goldilocks::ZERO;
        CubicExtensionField { value: [scalar - v0, zero - v1, zero - v2] }
    }
}

impl Add for CubicExtensionField<Goldilocks> {
    type Output = Self;

    #[inline]
    fn add(self, rhs: Self) -> Self {
        let mut res = self.value;
        for (r, rhs_val) in res.iter_mut().zip(rhs.value) {
            *r += rhs_val;
        }
        Self { value: res }
    }
}

impl Add<Goldilocks> for CubicExtensionField<Goldilocks> {
    type Output = Self;

    #[inline]
    fn add(self, rhs: Goldilocks) -> Self {
        let mut res = self.value;
        res[0] += rhs;
        Self { value: res }
    }
}

impl AddAssign for CubicExtensionField<Goldilocks> {
    fn add_assign(&mut self, rhs: Self) {
        *self = *self + rhs;
    }
}

impl AddAssign<Goldilocks> for CubicExtensionField<Goldilocks> {
    fn add_assign(&mut self, rhs: Goldilocks) {
        *self = *self + rhs;
    }
}

impl Sum for CubicExtensionField<Goldilocks> {
    fn sum<I: Iterator<Item = Self>>(iter: I) -> Self {
        let zero = Self { value: field_to_array(Goldilocks::ZERO) };
        iter.fold(zero, |acc, x| acc + x)
    }
}

impl Sub for CubicExtensionField<Goldilocks> {
    type Output = Self;

    #[inline]
    fn sub(self, rhs: Self) -> Self {
        let mut res = self.value;
        for (r, rhs_val) in res.iter_mut().zip(rhs.value) {
            *r -= rhs_val;
        }
        Self { value: res }
    }
}

impl Sub<Goldilocks> for CubicExtensionField<Goldilocks> {
    type Output = Self;

    #[inline]
    fn sub(self, rhs: Goldilocks) -> Self {
        let mut res = self.value;
        res[0] -= rhs;
        Self { value: res }
    }
}

impl SubAssign for CubicExtensionField<Goldilocks> {
    #[inline]
    fn sub_assign(&mut self, rhs: Self) {
        *self = *self - rhs;
    }
}

impl SubAssign<Goldilocks> for CubicExtensionField<Goldilocks> {
    #[inline]
    fn sub_assign(&mut self, rhs: Goldilocks) {
        *self = *self - rhs;
    }
}

impl Mul for CubicExtensionField<Goldilocks> {
    type Output = Self;

    #[inline]
    fn mul(self, rhs: Self) -> Self {
        let a = self.value;
        let b = rhs.value;
        Self { value: cubic_mul(&a, &b) }
    }
}

impl Mul<Goldilocks> for CubicExtensionField<Goldilocks> {
    type Output = Self;

    #[inline]
    fn mul(self, rhs: Goldilocks) -> Self {
        Self { value: self.value.map(|x| x * rhs) }
    }
}

impl Product for CubicExtensionField<Goldilocks> {
    fn product<I: Iterator<Item = Self>>(iter: I) -> Self {
        let one = Self { value: field_to_array(Goldilocks::ONE) };
        iter.fold(one, |acc, x| acc * x)
    }
}

impl MulAssign for CubicExtensionField<Goldilocks> {
    #[inline]
    fn mul_assign(&mut self, rhs: Self) {
        *self = *self * rhs;
    }
}

impl MulAssign<Goldilocks> for CubicExtensionField<Goldilocks> {
    fn mul_assign(&mut self, rhs: Goldilocks) {
        *self = *self * rhs;
    }
}

impl Neg for CubicExtensionField<Goldilocks> {
    type Output = Self;

    #[inline]
    fn neg(self) -> Self {
        Self { value: self.value.map(Goldilocks::neg) }
    }
}

/// Extend a field `F` element `x` to an array of length 3
/// by filling zeros.
pub fn field_to_array(x: Goldilocks) -> [Goldilocks; 3] {
    let mut arr = array::from_fn(|_| Goldilocks::ZERO);
    arr[0] = x;
    arr
}

#[inline]
fn cubic_square(a: &[Goldilocks]) -> [Goldilocks; 3] {
    let c0 = a[0].square() + (a[2] * a[1]).double();
    let c1 = a[2].square() + (a[0] * a[1]).double() + (a[1] * a[2]).double();
    let c2 = a[1].square() + (a[0] * a[2]).double() + a[2].square();

    [c0, c1, c2]
}

/// `a * b` under `x^3 = x + 1`: c0 = a0 b0 + a2 b1 + a1 b2, c1 = a1 b0 + a0 b1 + a2 b1 + a1 b2 + a2 b2,
/// c2 = a2 b0 + a1 b1 + a0 b2 + a2 b2.
/// `acc += a * b`, the reduction deferred to `DotAcc::finish` with whatever else is summed in.
#[inline(always)]
pub fn cubic_mul_acc(acc: &mut [DotAcc; 3], a: &[Goldilocks; 3], b: &[Goldilocks; 3]) {
    let [a0, a1, a2] = *a;
    let [b0, b1, b2] = *b;
    acc[0].add(a0, b0);
    acc[0].add(a2, b1);
    acc[0].add(a1, b2);
    acc[1].add(a1, b0);
    acc[1].add(a0, b1);
    acc[1].add(a2, b1);
    acc[1].add(a1, b2);
    acc[1].add(a2, b2);
    acc[2].add(a2, b0);
    acc[2].add(a1, b1);
    acc[2].add(a0, b2);
    acc[2].add(a2, b2);
}

#[inline]
fn cubic_mul(a: &[Goldilocks], b: &[Goldilocks]) -> [Goldilocks; 3] {
    let mut acc = [DotAcc::default(); 3];
    cubic_mul_acc(&mut acc, a.try_into().unwrap(), b.try_into().unwrap());
    [acc[0].finish(), acc[1].finish(), acc[2].finish()]
}

fn cubic_inv(a: &[Goldilocks]) -> [Goldilocks; 3] {
    let aa = a[0].square();
    let ac = a[0] * a[2];
    let ba = a[1] * a[0];
    let bb = a[1].square();
    let bc = a[1] * a[2];
    let cc = a[2].square();

    let aaa = aa * a[0];
    let aac = aa * a[2];
    let abc = ba * a[2];
    let abb = ba * a[1];
    let acc = ac * a[2];
    let bbb = bb * a[1];
    let bcc = bc * a[2];
    let ccc = cc * a[2];

    let t = abc + abc + abc + abb - aaa - aac - aac - acc - bbb + bcc - ccc;

    let t_inv = t.inverse();
    let i0 = (bc + bb - aa - ac - ac - cc) * t_inv;
    let i1 = (ba - cc) * t_inv;
    let i2 = (ac + cc - bb) * t_inv;

    [i0, i1, i2]
}
