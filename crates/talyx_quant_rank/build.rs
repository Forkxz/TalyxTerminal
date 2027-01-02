//! Match Python's LF-normalized source hash without binary paths or timestamps.
use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf};
fn main() {
    let mut hash = Sha256::new();
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    for name in ["Cargo.lock", "Cargo.toml", "build.rs", "src/lib.rs"] {
        println!("cargo:rerun-if-changed={name}");
        let raw = fs::read(root.join(name)).unwrap();
        hash.update(name.as_bytes());
        hash.update(b"\n");
        hash.update(raw.into_iter().filter(|b| *b != b'\r').collect::<Vec<_>>());
        hash.update(b"\n");
    }
    println!(
        "cargo:rustc-env=TALYX_QUANT_RANK_SOURCE_HASH={:x}",
        hash.finalize()
    );
}
