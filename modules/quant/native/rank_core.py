"""Load the optional Quant-owned Rust rank domain.

The original NumPy implementation remains available on unbuilt source checkouts.
If the extension exists, enforce ABI and exact source freshness instead of
silently falling back from a broken or stale binary.
"""
from __future__ import annotations

import hashlib
import importlib
from pathlib import Path

ABI_VERSION = 6


def source_hash():
    for parent in Path(__file__).resolve().parents:
        root = parent / "crates" / "talyx_quant_rank"
        if (root / "Cargo.toml").is_file():
            digest = hashlib.sha256()
            files = ["Cargo.lock", "Cargo.toml", "build.rs"]
            files.extend(path.relative_to(root).as_posix() for path in (root / "src").rglob("*.rs"))
            for name in sorted(files):
                digest.update(name.encode())
                digest.update(b"\n")
                digest.update((root / name).read_bytes().replace(b"\r", b""))
                digest.update(b"\n")
            return digest.hexdigest()
    return None


def load():
    name = f"{__package__}._talyx_quant_rank"
    try:
        core = importlib.import_module(name)
    except ModuleNotFoundError as exc:
        if exc.name == name:
            return None
        raise
    if core.abi_version() != ABI_VERSION:
        raise RuntimeError("Quant Rust rank ABI mismatch; rebuild talyx_quant_rank.")
    local = source_hash()
    if local is not None and core.source_hash() != local:
        raise RuntimeError("Quant Rust rank binary is stale; rebuild talyx_quant_rank.")
    return core
