#include "barretenberg/vm2/simulation/gadgets/merkle_check.hpp"
#include "barretenberg/vm2/simulation/lib/protocol_hash.hpp"

#include <cassert>
#include <stdexcept>
#include <vector>

namespace bb::avm2::simulation {

/**
 * @brief Assert membership of a leaf in a Merkle tree, i.e., verify that the leaf value,
 * leaf index, and the sibling path lead to the given root. Size of the tree is implicitly
 * given by the sibling path length.
 * @note A precondition is that sibling_path.size() <= 64
 *
 * @throws std::runtime_error if the membership check fails.
 *
 * @param domain_separator The per-tree DOM_SEP__*_MERKLE constant for this invocation.
 * @param leaf_value The value of the leaf to check.
 * @param leaf_index The index of the leaf to check.
 * @param sibling_path The sibling path to the leaf to check.
 * @param root The root of the Merkle tree.
 */
void MerkleCheck::assert_membership(uint64_t domain_separator,
                                    const FF& leaf_value,
                                    uint64_t leaf_index,
                                    std::span<const FF> sibling_path,
                                    const FF& root)
{
    // Gadget breaks if tree_height > 64 (leaf_index is of type uint64_t)
    BB_ASSERT_LTE(sibling_path.size(), static_cast<size_t>(64), "Merkle path length must be less than or equal to 64");

    FF curr_value = leaf_value;
    uint64_t curr_index = leaf_index;
    for (const auto& sibling : sibling_path) {
        bool index_is_even = (curr_index % 2 == 0);

        curr_value = index_is_even ? protocol_hash(poseidon2, { FF(domain_separator), curr_value, sibling })
                                   : protocol_hash(poseidon2, { FF(domain_separator), sibling, curr_value });

        // Halve the index (to get the parent index) as we move up the tree.
        curr_index >>= 1;
    }

    if (curr_index != 0) {
        throw std::runtime_error("Merkle check's final node index must be 0");
    }
    if (curr_value != root) {
        throw std::runtime_error("Merkle read check failed");
    }

    std::vector<FF> sibling_vec(sibling_path.begin(), sibling_path.end());
    events.emit({
        .merkle_hash_domain_separator = domain_separator,
        .leaf_value = leaf_value,
        .leaf_index = leaf_index,
        .sibling_path = std::move(sibling_vec),
        .root = root,
    });
}

/**
 * @brief Assert the membership of the current leaf value (same logic as assert_membership()).
 * Write the new leaf value in the tree, i.e., compute the new root of the tree after the
 * insertion of the new leaf value. Size of the tree is implicitly given by the sibling path length.
 *
 * @note A precondition is that sibling_path.size() <= 64
 *
 * @throws std::runtime_error if the membership check fails.
 *
 * @param domain_separator The per-tree DOM_SEP__*_MERKLE constant for this invocation.
 * @param current_value The value of the current leaf.
 * @param new_value The value of the new leaf.
 * @param leaf_index The index of the leaf to write.
 * @param sibling_path The sibling path to the leaf to write.
 * @param current_root The root of the Merkle tree before the write.
 * @return The new root of the Merkle tree after the write.
 */
FF MerkleCheck::write(uint64_t domain_separator,
                      const FF& current_value,
                      const FF& new_value,
                      uint64_t leaf_index,
                      std::span<const FF> sibling_path,
                      const FF& current_root)
{
    // Gadget breaks if tree_height > 64 (leaf_index is of type uint64_t)
    BB_ASSERT_LTE(sibling_path.size(), static_cast<size_t>(64), "Merkle path length must be less than or equal to 64");

    FF read_value = current_value;
    FF write_value = new_value;
    uint64_t curr_index = leaf_index;

    for (const auto& sibling : sibling_path) {
        bool index_is_even = (curr_index % 2 == 0);

        read_value = index_is_even ? protocol_hash(poseidon2, { FF(domain_separator), read_value, sibling })
                                   : protocol_hash(poseidon2, { FF(domain_separator), sibling, read_value });
        write_value = index_is_even ? protocol_hash(poseidon2, { FF(domain_separator), write_value, sibling })
                                    : protocol_hash(poseidon2, { FF(domain_separator), sibling, write_value });

        // Halve the index (to get the parent index) as we move up the tree.
        curr_index >>= 1;
    }

    if (curr_index != 0) {
        throw std::runtime_error("Merkle check's final node index must be 0");
    }
    if (read_value != current_root) {
        throw std::runtime_error("Merkle read check failed");
    }

    std::vector<FF> sibling_vec(sibling_path.begin(), sibling_path.end());
    events.emit({
        .merkle_hash_domain_separator = domain_separator,
        .leaf_value = current_value,
        .new_leaf_value = new_value,
        .leaf_index = leaf_index,
        .sibling_path = std::move(sibling_vec),
        .root = current_root,
        .new_root = write_value,
    });

    return write_value;
}

} // namespace bb::avm2::simulation
