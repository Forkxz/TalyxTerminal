//! Match Python's LF-normalized source hash without binary paths or timestamps.
use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf};
fn source_files(root: &std::path::Path, dir: &std::path::Path, files: &mut Vec<String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            source_files(root, &path, files)
        } else if path.extension().is_some_and(|e| e == "rs") {
            files.push(
                path.strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        }
    }
}
fn main() {
    let mut hash = Sha256::new();
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let mut files = vec![
        "Cargo.lock".to_owned(),
        "Cargo.toml".to_owned(),
        "build.rs".to_owned(),
    ];
    println!("cargo:rerun-if-changed=src");
    source_files(&root, &root.join("src"), &mut files);
    files.sort();
    for name in files {
        println!("cargo:rerun-if-changed={name}");
        let raw = fs::read(root.join(&name)).unwrap();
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
