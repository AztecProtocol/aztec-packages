use alloc::vec::Vec;

use crate::deep::Deep;
use crate::fields::{CubicExtensionField, Field, Goldilocks, PrimeField64};
use crate::verifier::{FriEvalGroup, FriEvalRef};

type E3 = CubicExtensionField<Goldilocks>;

fn g(x: u64) -> Goldilocks {
    Goldilocks::new(x.wrapping_mul(0x9E37_79B9_7F4A_7C15) % Goldilocks::ORDER_U64)
}

fn e(i: u64) -> E3 {
    E3 { value: [g(3 * i + 1), g(3 * i + 2), g(3 * i + 3)] }
}

fn base(x: Goldilocks) -> E3 {
    E3 { value: [x, Goldilocks::ZERO, Goldilocks::ZERO] }
}

#[test]
fn the_advised_formula_is_the_quotient_sum() {
    let groups = alloc::vec![
        FriEvalGroup {
            opening: 1,
            refs: alloc::vec![FriEvalRef::new(0, 0, 1, 0), FriEvalRef::new(1, 0, 3, 1)]
        },
        FriEvalGroup {
            opening: 0,
            refs: alloc::vec![FriEvalRef::new(0, 1, 1, 0), FriEvalRef::new(1, 3, 1, 2)]
        },
        FriEvalGroup { opening: 2, refs: alloc::vec![FriEvalRef::new(1, 4, 1, 3)] },
    ];
    let challenges: Vec<E3> = (0..8).map(|i| e(100 + i)).collect();
    let evals: Vec<E3> = (0..5).map(|i| e(200 + i)).collect();
    let vals =
        alloc::vec![alloc::vec![g(7), g(8)], alloc::vec![g(9), g(10), g(11), g(12), g(13), g(14)]];
    let xi = e(300);
    let opening_points = [-3i64, 5, 17];
    let n_bits = 6;
    let deep = Deep::new(&groups, 8, &challenges, &evals, &opening_points, xi, n_bits, &[2, 6]);

    let x = g(12345);
    let got = deep.eval(x, &vals).expect("nonzero denominators");

    // The reference: Horner on vf1 over groups of (sum (col - eval) vf2^col) / (x - s).
    let (vf1, vf2) = (challenges[6], challenges[7]);
    let w = Goldilocks::new(Goldilocks::W[n_bits as usize]);
    let mut want = E3::zero();
    let mut idx = 0;
    for (gi, group) in groups.iter().enumerate() {
        let mut acc = E3::zero();
        for r in &group.refs {
            let leaf = &vals[r.bucket as usize];
            let o = r.offset as usize;
            let col = if r.dim == 1 {
                base(leaf[o])
            } else {
                E3 { value: [leaf[o], leaf[o + 1], leaf[o + 2]] }
            };
            acc += (col - evals[idx]) * vf2.pow(r.col as u64);
            idx += 1;
        }
        let s = xi * w.exp_u64(opening_points[group.opening as usize] as u64 & ((1 << n_bits) - 1));
        let scaled = acc * (base(x) - s).inverse();
        want = if gi == 0 { scaled } else { want * vf1 + scaled };
    }
    assert_eq!(got, want);
}
