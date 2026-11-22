//! The epoch program's tx base for a private-only transaction. It verifies the transaction's Chonk
//! proof and the hiding kernel's VK in the VK tree, as the protocol's private tx base does, and
//! outputs the kernel's public inputs, the tx hash and the anchor block header's hash. Everything
//! else the protocol circuit does is left to the epoch program.
use types::{
    abis::kernel_circuit_public_inputs::PrivateToRollupKernelCircuitPublicInputs,
    constants::{
        CHONK_PROOF_LENGTH, CHONK_VK_LENGTH_IN_FIELDS, HIDING_KERNEL_TO_ROLLUP_VK_INDEX,
        PRIVATE_TO_ROLLUP_KERNEL_CIRCUIT_PUBLIC_INPUTS_LENGTH, PROOF_TYPE_CHONK,
    },
    proof::vk_data::VkData,
    traits::{Deserialize, Hash},
};

/// Returns the tx hash and the anchor block header's hash.
fn main(
    kernel_public_inputs: pub [Field; PRIVATE_TO_ROLLUP_KERNEL_CIRCUIT_PUBLIC_INPUTS_LENGTH],
    proof: [Field; CHONK_PROOF_LENGTH],
    vk_data: VkData<CHONK_VK_LENGTH_IN_FIELDS>,
) -> pub (Field, Field) {
    std::verify_proof_with_type(
        vk_data.vk.key,
        proof,
        kernel_public_inputs,
        vk_data.vk.hash,
        PROOF_TYPE_CHONK,
    );
    let kernel = PrivateToRollupKernelCircuitPublicInputs::deserialize(kernel_public_inputs);
    assert_eq(vk_data.leaf_index, HIDING_KERNEL_TO_ROLLUP_VK_INDEX);
    vk_data.validate_in_vk_tree(kernel.constants.vk_tree_root);
    (kernel.hash(), kernel.constants.anchor_block_header.hash())
}
