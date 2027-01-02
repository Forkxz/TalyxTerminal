"""Load the optional Quant-owned Rust rank domain.

The original NumPy implementation remains available on unbuilt source checkouts.
If the extension exists, enforce ABI and exact source freshness instead of
silently falling back from a broken or stale binary.
"""
from __future__ import annotations

import importlib
import importlib.util
from functools import lru_cache
from pathlib import Path
from . import rank_bundle

ABI_VERSION = 10
_loaded_bundle_manifest = None


def source_hash():
    for parent in Path(__file__).resolve().parents:
        root = parent / "crates" / "talyx_quant_rank"
        if (root / "Cargo.toml").is_file():
            return rank_bundle.source_digest(root)
    return None


@lru_cache(maxsize=1)
def load():
    global _loaded_bundle_manifest
    name = f"{__package__}._talyx_quant_rank"
    directory = Path(__file__).resolve().parent / "_rank_bundle"
    if directory.exists() or directory.is_symlink():
        binary, manifest = rank_bundle.verify_bundle(directory, ABI_VERSION, source_hash())
        spec = importlib.util.spec_from_file_location(name, binary)
        if spec is None or spec.loader is None:
            raise RuntimeError("Unable to load verified Quant native bundle")
        core = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(core)
        rank_bundle.verify_module(core, manifest)
        _loaded_bundle_manifest = manifest
        return core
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

def provenance():
    """Original Worker-local selected runtime identity, no user or provider data."""
    core=load()
    if core is None:
        return {"mode":"python"}
    origin=Path(core.__file__).resolve()
    directory=Path(__file__).resolve().parent/"_rank_bundle"
    if origin.parent==directory:
        _, manifest = rank_bundle.verify_bundle(directory, ABI_VERSION, source_hash())
        if manifest != _loaded_bundle_manifest:
            raise RuntimeError("Quant rank bundle changed after this Worker loaded it")
        return {"mode":"bundle","abi":core.abi_version(),"sourceSha256":core.source_hash(),
                "sha256":manifest["sha256"],"runtime":manifest["runtime"]}
    return {"mode":"source-extension","abi":core.abi_version(),"sourceSha256":core.source_hash()}
