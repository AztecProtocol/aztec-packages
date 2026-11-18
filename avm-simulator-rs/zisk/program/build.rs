//! With the `no-dma` feature, resolves the C memory functions to the program's own (`src/mem.rs`)
//! instead of ziskos's, which use ZisK's DMA precompiles.

fn main() {
    if std::env::var_os("CARGO_FEATURE_NO_DMA").is_some() {
        for name in ["memcpy", "memmove", "memset", "memcmp"] {
            println!("cargo:rustc-link-arg=--defsym={name}=avm_sim_{name}");
        }
    }
}
