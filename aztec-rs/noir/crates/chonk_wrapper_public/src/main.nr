//! Verifies the Chonk proof of a transaction with public calls and exposes the kernel's output, as
//! the public transaction base circuit does before its own logic.
use types::constants::{
    CHONK_PROOF_LENGTH, CHONK_VK_LENGTH_IN_FIELDS,
    PRIVATE_TO_PUBLIC_KERNEL_CIRCUIT_PUBLIC_INPUTS_LENGTH, PROOF_TYPE_CHONK,
};

fn main(
    vk: [Field; CHONK_VK_LENGTH_IN_FIELDS],
    proof: [Field; CHONK_PROOF_LENGTH],
    public_inputs: pub [Field; PRIVATE_TO_PUBLIC_KERNEL_CIRCUIT_PUBLIC_INPUTS_LENGTH],
    key_hash: pub Field,
) {
    std::verify_proof_with_type(vk, proof, public_inputs, key_hash, PROOF_TYPE_CHONK);
}
