# avm-simulator-rs

A Rust implementation of the AVM fast simulator. The core is `no_std` + `alloc` so that it can run as a
guest program inside a RISC-V zkVM.

This simulator is **unconstrained**: like the C++ fast simulator, it trusts the answers of its world-state
and contract DBs. A proof of its execution only shows that the outputs follow from whatever the hints
claimed.
