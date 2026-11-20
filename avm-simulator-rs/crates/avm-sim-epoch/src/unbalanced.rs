//! The shape of the protocol's unbalanced trees (`computeUnbalancedMerkleTreeRoot`), which the
//! rollup's merges give: the root of `n >= 2` leaves is the node of the balanced tree of the
//! largest prefix of a power-of-two length below `n` and of the unbalanced tree of the rest.
//! Without leaves the root is zero; one leaf is its own root.

use avm_sim_crypto::Fr;

/// The number of leaves of an unbalanced tree's left subtree: the largest power of two below `n`,
/// for `n >= 2`.
fn split(n: usize) -> usize {
    1 << (usize::BITS - 1 - (n - 1).leading_zeros())
}

/// The root of the unbalanced tree of `leaves`, each node `node(left, right)` of its children.
pub fn root<H: Fn(Fr, Fr) -> Fr>(leaves: &[Fr], node: &H) -> Fr {
    match leaves {
        [] => Fr::ZERO,
        [leaf] => *leaf,
        _ => {
            let (left, right) = leaves.split_at(split(leaves.len()));
            node(root(left, node), root(right, node))
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    /// The nodes as expressions over the leaves, so that the shape can be read.
    #[test]
    fn the_left_subtree_is_the_largest_power_of_two_below_the_count() {
        let shape = |n: u64| {
            let leaves: Vec<Fr> = (1..=n).map(Fr::from_u64).collect();
            let nodes = core::cell::RefCell::new(Vec::new());
            let top = root(&leaves, &|l: Fr, r: Fr| {
                let mut nodes = nodes.borrow_mut();
                nodes.push((l, r));
                Fr::from_u64(100 + nodes.len() as u64)
            });
            (top, nodes.into_inner())
        };
        let f = Fr::from_u64;
        assert_eq!(shape(0), (Fr::ZERO, Vec::new()));
        assert_eq!(shape(1), (f(1), Vec::new()));
        assert_eq!(shape(4), (f(103), alloc::vec![(f(1), f(2)), (f(3), f(4)), (f(101), f(102))]));
        assert_eq!(
            shape(7).1,
            alloc::vec![
                (f(1), f(2)),
                (f(3), f(4)),
                (f(101), f(102)),
                (f(5), f(6)),
                (f(104), f(7)),
                (f(103), f(105)),
            ]
        );
    }
}
