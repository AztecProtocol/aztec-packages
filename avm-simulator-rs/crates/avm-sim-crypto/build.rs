//! Chooses the field multiplication: the zkVM's 256-bit modular multiplication precompile in SP1
//! guests built with the `sp1` feature and in ZisK guests built with the `zisk` feature, software
//! everywhere else. With a precompile it sets `cfg(zkvm = "sp1")` or `cfg(zkvm = "zisk")`, which
//! selects the precompile's module, and `cfg(mul_mod_precompile)`, for the code that computes
//! differently when one is there.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(zkvm, values(\"sp1\", \"zisk\"))");
    println!("cargo::rustc-check-cfg=cfg(mul_mod_precompile)");
    let target = |key: &str| std::env::var(key).unwrap_or_default();
    let feature = |name: &str| std::env::var_os(format!("CARGO_FEATURE_{name}")).is_some();
    let os = target("CARGO_CFG_TARGET_OS");
    let vendor = target("CARGO_CFG_TARGET_VENDOR");
    let zkvm = match (os.as_str(), vendor.as_str()) {
        ("zkvm", "succinct") if feature("SP1") => Some("sp1"),
        ("zkvm", "zisk") if feature("ZISK") => Some("zisk"),
        _ => None,
    };
    if let Some(zkvm) = zkvm {
        println!("cargo::rustc-cfg=zkvm=\"{zkvm}\"");
        println!("cargo::rustc-cfg=mul_mod_precompile");
    }
}
