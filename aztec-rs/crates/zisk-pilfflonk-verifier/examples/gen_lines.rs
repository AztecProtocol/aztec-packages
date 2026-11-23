//! Writes `src/fixed/lines.rs`:
//! `cargo run --release --example gen_lines --features host > src/fixed/lines.rs`.

fn main() {
    print!("{}", zisk_pilfflonk_verifier::host_pairing::lines_source());
}
