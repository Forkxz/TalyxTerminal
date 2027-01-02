"""Assemble a deterministic Developer bundle from already-qualified locked libraries.

No compilation, installer, Host launch or network. Only explicit pinned source
checkout and five artifact hashes, copied into a fresh output directory.
"""
from __future__ import annotations
import argparse
import hashlib
import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

# Run as a module-independent tool from the repo root without SDK dependencies.
ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT))
from modules.developer.backend.native_bundle import (
    DOMAINS, MANIFEST_NAME, SCHEMA_VERSION, TARGET, artifact_name,
    runtime_target, _exact_file, _hex,
)


def git(*args: str) -> str:
    return subprocess.check_output(["git", *args], cwd=ROOT, text=True).strip()


def assemble(artifact_dir: Path, pins: dict, output: Path, source_commit: str):
    if runtime_target() != TARGET:
        raise RuntimeError("This Developer native bundle assembler is qualified only for Linux x86_64 CPython3.12")
    if not _hex(source_commit, 40) or git("rev-parse", "HEAD") != source_commit:
        raise RuntimeError("Developer native bundle source does not match requested exact commit")
    crates = [f"crates/talyx_developer_{domain}" for domain in DOMAINS]
    if git("status", "--porcelain", "--untracked-files=all", "--", "modules/developer", *crates):
        raise RuntimeError("Developer source/module/crates must be clean at the exact source commit")
    if not isinstance(pins, dict) or set(pins) != set(DOMAINS) or not all(_hex(value, 64) for value in pins.values()):
        raise RuntimeError("Explicit verified SHA pins are required for all five Developer domains")
    # Validate all before creating output. No search/import/discovery of any arbitrary library.
    artifact_dir = artifact_dir.resolve(strict=True)
    output = output.absolute()
    if output.exists():
        raise RuntimeError("Developer native bundle output already exists; choose a fresh directory")
    domains = {}
    for domain, (abi, kind) in DOMAINS.items():
        file = artifact_name(domain)
        artifact = artifact_dir / file
        _exact_file(artifact, pins[domain])
        crate = f"crates/talyx_developer_{domain}"
        lock = ROOT / crate / "Cargo.lock"
        domains[domain] = {"file": file, "abi": abi, "kind": kind, "sha256": pins[domain],
                           "crateTree": git("rev-parse", f"HEAD:{crate}"),
                           "cargoLockSha256": hashlib.sha256(lock.read_bytes()).hexdigest()}
    manifest = {"schemaVersion": SCHEMA_VERSION, "moduleId": "developer",
                "source": {"commit": source_commit, "tree": git("rev-parse", "HEAD^{tree}"),
                           "profile": "dev", "rustTarget": "x86_64-unknown-linux-gnu"},
                "target": TARGET, "domains": domains}
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".developer-bundle-", dir=output.parent) as temp:
        stage = Path(temp) / "bundle"
        stage.mkdir()
        for domain in DOMAINS:
            file = artifact_name(domain)
            shutil.copyfile(artifact_dir / file, stage / file)
            _exact_file(stage / file, pins[domain])
        payload = (json.dumps(manifest, sort_keys=True, indent=2) + "\n").encode("utf-8")
        (stage / MANIFEST_NAME).write_bytes(payload)
        # Only a fresh caller-selected output; never replace an existing artifact bundle.
        if output.exists():
            raise RuntimeError("Developer native bundle output appeared while assembling")
        stage.rename(output)
    return {"manifest": str(output / MANIFEST_NAME), "sha256": hashlib.sha256(payload).hexdigest(),
            "source": manifest["source"], "domains": domains}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--artifact-dir", type=Path, required=True)
    parser.add_argument("--pins", type=Path, required=True, help="Verified domain->SHA256 JSON, all five")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--source-commit", required=True)
    args = parser.parse_args()
    print(json.dumps(assemble(args.artifact_dir, json.loads(args.pins.read_text(encoding="utf-8")),
                              args.output, args.source_commit), sort_keys=True))

if __name__ == "__main__":
    main()
