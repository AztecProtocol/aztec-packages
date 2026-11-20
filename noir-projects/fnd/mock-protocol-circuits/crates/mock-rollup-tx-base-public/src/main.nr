use mock_types::{
    AVM_V2_PROOF_LENGTH_IN_FIELDS, AvmCircuitPublicInputs, ChonkProofData, RollupPublicInputs,
};

fn main(
    chonk_proof_data: ChonkProofData,
    proof: [Field; AVM_V2_PROOF_LENGTH_IN_FIELDS],
    public_inputs: AvmCircuitPublicInputs,
) -> pub RollupPublicInputs {
    chonk_proof_data.verify();
    // The AVM proof is not verified: the circuit keeps the inputs only so that its ABI is unchanged.
    let _ = (proof, public_inputs);
    RollupPublicInputs::new(1)
}
