use crate::fields::{Field, PrimeField64, branch_hint, checked_inverse, reduce128};
use core::fmt;
use core::fmt::{Debug, Display, Formatter};
use core::hash::{Hash, Hasher};
use core::ops::{Add, AddAssign, Mul, MulAssign, Neg, Sub, SubAssign};

#[derive(Copy, Clone, Default)]
pub struct Goldilocks(u64);

impl Goldilocks {
    const P: u64 = 0xFFFF_FFFF_0000_0001;
    const NEG_ORDER: u64 = 0xFFFF_FFFF;
    pub const SHIFT: u64 = 7;
    /// `SHIFT^-1`, so coset points invert without a field inversion.
    pub const SHIFT_INV: u64 = 2635249152773512046;

    pub const W: [u64; 33] = [
        1,
        18446744069414584320,
        281474976710656,
        16777216,
        4096,
        64,
        8,
        2198989700608,
        4404853092538523347,
        6434636298004421797,
        4255134452441852017,
        9113133275150391358,
        4355325209153869931,
        4308460244895131701,
        7126024226993609386,
        1873558160482552414,
        8167150655112846419,
        5718075921287398682,
        3411401055030829696,
        8982441859486529725,
        1971462654193939361,
        6553637399136210105,
        8124823329697072476,
        5936499541590631774,
        2709866199236980323,
        8877499657461974390,
        3757607247483852735,
        4969973714567017225,
        2147253751702802259,
        2530564950562219707,
        1905180297017055339,
        3524815499551269279,
        7277203076849721926,
    ];

    /// Euclid's algorithm, zero for zero.
    #[inline]
    pub(crate) fn inverse_euclid(&self) -> Self {
        let mut t: u64 = 0;
        let mut r = Self::P;
        let mut newt = 1;
        // Canonical first: Euclid on the non-canonical zero `P` would return 1.
        let mut newr = self.as_canonical_u64();

        let mut q: u64;
        let mut aux1: u64;
        let mut aux2: u64;

        while newr != 0 {
            q = r / newr;
            aux1 = t;
            aux2 = newt;
            t = aux2;
            newt = Self::sub_internal(aux1, Self::mul_internal(q, aux2));

            aux1 = r;
            aux2 = newr;
            r = aux2;

            newr = Self::sub_internal(aux1, Self::mul_internal(q, aux2));
        }

        Goldilocks(t)
    }

    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    #[inline(always)]
    #[allow(dead_code)]
    fn add_internal(a: u64, b: u64) -> u64 {
        let (sum, over) = a.overflowing_add(b);
        let (mut sum, over) = sum.overflowing_add(u64::from(over) * Self::NEG_ORDER);
        if over {
            branch_hint();
            sum += Self::NEG_ORDER;
        }
        sum
    }

    #[inline(always)]
    #[allow(dead_code)]
    fn sub_internal(a: u64, b: u64) -> u64 {
        let (diff, under) = a.overflowing_sub(b);
        let (mut diff, under) = diff.overflowing_sub(u64::from(under) * Self::NEG_ORDER);
        if under {
            branch_hint();
            diff -= Self::NEG_ORDER;
        }
        diff
    }

    #[inline(always)]
    #[allow(dead_code)]
    fn neg_internal(a: u64) -> u64 {
        Self::sub_internal(0, a)
    }

    #[inline(always)]
    #[allow(dead_code)]
    fn mul_internal(a: u64, b: u64) -> u64 {
        reduce128(u128::from(a) * u128::from(b))
    }
}

impl PartialEq for Goldilocks {
    fn eq(&self, other: &Self) -> bool {
        self.as_canonical_u64() == other.as_canonical_u64()
    }
}

impl Eq for Goldilocks {}

impl Hash for Goldilocks {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.as_canonical_u64());
    }
}

impl Ord for Goldilocks {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        self.as_canonical_u64().cmp(&other.as_canonical_u64())
    }
}

impl PartialOrd for Goldilocks {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Display for Goldilocks {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        Display::fmt(&self.0, f)
    }
}

impl Debug for Goldilocks {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        Debug::fmt(&self.0, f)
    }
}

/// A sum of products reduced once, at [`DotAcc::finish`]: the 128-bit products accumulate with
/// their overflows counted, and each overflow is 2^128 = -2^32 (mod p). Exact for under 2^32 terms.
#[derive(Clone, Copy, Default)]
pub struct DotAcc {
    lo: u128,
    carries: u64,
}

impl DotAcc {
    #[inline(always)]
    pub fn add(&mut self, a: Goldilocks, b: Goldilocks) {
        let (sum, over) = self.lo.overflowing_add(u128::from(a.0) * u128::from(b.0));
        self.lo = sum;
        self.carries += u64::from(over);
    }

    #[inline(always)]
    pub fn finish(self) -> Goldilocks {
        Goldilocks(reduce128(self.lo)) - Goldilocks(self.carries << 32)
    }
}

impl Field for Goldilocks {
    const ZERO: Self = Self::new(0);
    const ONE: Self = Self::new(1);
    const TWO: Self = Self::new(2);
    const NEG_ONE: Self = Self::new(Self::ORDER_U64 - 1);

    /// The inverse, zero for zero. The inverse is advice, checked: see [`checked_inverse`].
    fn inverse(&self) -> Self {
        if self.is_zero() {
            return Self::ZERO;
        }
        checked_inverse(*self).expect("the inverse advice is not an inverse")
    }

    fn try_inverse(&self) -> Option<Self> {
        if self.is_zero() {
            return None;
        }

        Some(Self::new(self.inverse().0))
    }
}

impl PrimeField64 for Goldilocks {
    const ORDER_U64: u64 = Self::P;

    #[inline]
    fn as_canonical_u64(&self) -> u64 {
        let mut c = self.0;
        if c >= Self::ORDER_U64 {
            c -= Self::ORDER_U64;
        }
        c
    }

    #[inline(always)]
    fn from_u64(int: u64) -> Self {
        Self(int)
    }
}

impl Add for Goldilocks {
    type Output = Self;

    #[inline(always)]
    fn add(self, rhs: Self) -> Self {
        Self(Self::add_internal(self.0, rhs.0))
    }
}

impl AddAssign for Goldilocks {
    #[inline]
    fn add_assign(&mut self, rhs: Self) {
        self.0 = Self::add_internal(self.0, rhs.0);
    }
}

impl Sub for Goldilocks {
    type Output = Self;

    #[inline]
    fn sub(self, rhs: Self) -> Self {
        Self(Self::sub_internal(self.0, rhs.0))
    }
}

impl SubAssign for Goldilocks {
    #[inline]
    fn sub_assign(&mut self, rhs: Self) {
        self.0 = Self::sub_internal(self.0, rhs.0);
    }
}

impl Neg for Goldilocks {
    type Output = Self;

    #[inline]
    fn neg(self) -> Self::Output {
        Self(Self::neg_internal(self.0))
    }
}

impl Mul for Goldilocks {
    type Output = Self;

    #[inline]
    fn mul(self, rhs: Self) -> Self {
        Self(Self::mul_internal(self.0, rhs.0))
    }
}

impl MulAssign for Goldilocks {
    #[inline]
    fn mul_assign(&mut self, rhs: Self) {
        self.0 = Self::mul_internal(self.0, rhs.0)
    }
}
