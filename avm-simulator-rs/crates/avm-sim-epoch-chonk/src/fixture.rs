//! Loads an epoch fixture directory as the input of the chonk-epoch program: what the routes share
//! ([`avm_sim_epoch::fixture`]) and each transaction's `chonk_proof`.

use std::path::Path;
use std::string::String;
use std::vec::Vec;

use avm_sim_epoch::fixture::Loaded;
use avm_sim_epoch::input::Frame;

/// The frames of the input of the fixture in `dir`, whose computed blocks must be the node's.
pub fn load(dir: &Path) -> Result<Vec<Frame>, String> {
    frames(&avm_sim_epoch::fixture::load(dir)?)
}

/// The frames of the input of `loaded`.
pub fn frames(loaded: &Loaded) -> Result<Vec<Frame>, String> {
    let files = loaded.tx_files(&["chonk_proof"])?;
    let txs = files.into_iter().map(|f| f.into_iter().map(Frame::Bytes).collect()).collect();
    loaded.frames(txs, Vec::new())
}
