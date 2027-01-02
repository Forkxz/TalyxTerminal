"""Quant-native rank local program bundle verification, not a trust grant."""
from __future__ import annotations

import hashlib
import json
import platform
import re
import sys
import sysconfig
from pathlib import Path

MODULE="_talyx_quant_rank"
FORMAT="talyx-quant-native-rank"
REQUIRED=(
    "abi_version","source_hash","rank_rows","row_correlation","rank_correlation","RankBasis",
    "economic_prices","trade_schedule","forward_labels","hold_rows","link_attribution",
    "group_attribution_inputs","period_close_returns","funding_intervals","combine_factors","rolling_ml_splits","ml_fit_preprocessor","ml_transform","ml_fold_rows",
    "allocation_calendar_schedule","allocation_stale_assets","allocation_execution_day","allocation_publication_pending",
    "alpha158_structural",
    "pit_fact_schedule","pit_effective_shares_schedule","pit_trailing_div_schedule",
)

def source_digest(root):
    root=Path(root)
    if not (root/"Cargo.toml").is_file():
        return None
    digest=hashlib.sha256()
    files=["Cargo.lock","Cargo.toml","build.rs"]
    files.extend(p.relative_to(root).as_posix() for p in (root/"src").rglob("*.rs"))
    for name in sorted(files):
        digest.update(name.encode());digest.update(b"\n")
        digest.update((root/name).read_bytes().replace(b"\r",b""));digest.update(b"\n")
    return digest.hexdigest()

def runtime_identity():
    return {"implementation":sys.implementation.name,"cacheTag":sys.implementation.cache_tag,
            "platform":sys.platform,"machine":platform.machine(),"extensionSuffix":sysconfig.get_config_var("EXT_SUFFIX")}

def file_sha256(path):
    with Path(path).open("rb") as f:
        return hashlib.file_digest(f,"sha256").hexdigest()

def verify_bundle(directory,abi,expected_source=None):
    directory=Path(directory)
    manifest=directory/"manifest.json"
    if directory.is_symlink() or not directory.is_dir() or manifest.is_symlink() or not manifest.is_file() or manifest.stat().st_size>65536:
        raise RuntimeError("Invalid Quant rank native bundle manifest")
    value=json.loads(manifest.read_text(encoding="utf-8"))
    runtime=runtime_identity();name=MODULE+(runtime["extensionSuffix"] or "")
    if (not isinstance(value,dict) or value.get("format")!=FORMAT or value.get("abi")!=abi
        or value.get("runtime")!=runtime or value.get("binary")!=name
        or value.get("capabilities")!=list(REQUIRED) or not runtime["extensionSuffix"]
        or not all(isinstance(value.get(key),str) and re.fullmatch("[0-9a-f]{64}",value[key]) for key in ("sha256","sourceSha256"))
        or (expected_source is not None and value["sourceSha256"]!=expected_source)):
        raise RuntimeError("Quant rank native bundle has incompatible ABI, source or runtime")
    binary=directory/name
    if binary.is_symlink() or not binary.is_file() or file_sha256(binary)!=value["sha256"]:
        raise RuntimeError("Quant rank native bundle binary digest mismatch")
    return binary,value

def verify_module(module,manifest):
    if (module.abi_version()!=manifest["abi"] or module.source_hash()!=manifest["sourceSha256"]
        or any(not hasattr(module,key) for key in REQUIRED)):
        raise RuntimeError("Quant rank native bundle has wrong embedded source or exports")
