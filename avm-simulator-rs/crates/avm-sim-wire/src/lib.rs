//! msgpack encoding of the AVM simulator's inputs and outputs, compatible with barretenberg's
//! (see Appendix B of the design document and `serialize/msgpack_impl/` in barretenberg).

mod codec;
mod diff;
pub mod msgpack;
mod types;

pub use codec::{Decode, DecodeError, Encode};
pub use diff::diff;

use avm_sim_core::types::{AvmProvingInputs, PublicInputs, TxSimulationResult};

fn read_value(bytes: &[u8]) -> Result<msgpack::Value, DecodeError> {
    msgpack::read(bytes).map_err(|e| DecodeError::new(format!("invalid msgpack: {e}")))
}

fn write_value(value: &msgpack::Value) -> Vec<u8> {
    let mut out = Vec::new();
    msgpack::write(&mut out, value);
    out
}

pub fn decode<T: Decode>(bytes: &[u8]) -> Result<T, DecodeError> {
    T::decode(&read_value(bytes)?)
}

pub fn encode<T: Encode>(value: &T) -> Vec<u8> {
    write_value(&value.encode())
}

/// Decodes the input file of `bb-avm avm_simulate --avm-inputs`.
pub fn decode_avm_proving_inputs(bytes: &[u8]) -> Result<AvmProvingInputs, DecodeError> {
    decode(bytes)
}

pub fn decode_public_inputs(bytes: &[u8]) -> Result<PublicInputs, DecodeError> {
    decode(bytes)
}

pub fn encode_public_inputs(public_inputs: &PublicInputs) -> Vec<u8> {
    encode(public_inputs)
}

/// Decodes a C++ `TxSimulationResult` (for example the output of `SimulateWithHints`).
pub fn decode_tx_simulation_result(bytes: &[u8]) -> Result<TxSimulationResult, DecodeError> {
    decode(bytes)
}

pub fn encode_tx_simulation_result(result: &TxSimulationResult) -> Vec<u8> {
    encode(result)
}
