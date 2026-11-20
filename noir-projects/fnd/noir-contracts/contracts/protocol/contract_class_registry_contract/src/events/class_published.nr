use aztec::protocol::{
    constants::{CONTRACT_CLASS_LOG_HEADER_LENGTH, CONTRACT_CLASS_PUBLISHED_MAGIC_VALUE},
    contract_class_id::ContractClassId,
};
use aztec::protocol::traits::ToField;

/// A contract class publication, emitted as a contract class log whose payload is the class's packed public bytecode.
pub struct ContractClassPublished {
    pub contract_class_id: ContractClassId,
    pub version: Field,
    pub artifact_hash: Field,
    pub private_functions_root: Field,
}

impl ContractClassPublished {
    pub fn log_header(self) -> [Field; CONTRACT_CLASS_LOG_HEADER_LENGTH] {
        [
            // Since we are not yet emitting selectors we'll use this magic value to identify events emitted by the
            // ClassRegistry.
            CONTRACT_CLASS_PUBLISHED_MAGIC_VALUE,
            self.contract_class_id.to_field(),
            self.version,
            self.artifact_hash,
            self.private_functions_root,
        ]
    }
}
