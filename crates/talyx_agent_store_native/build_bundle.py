"""Build the Agent-specific local native store artifact (not a product installer).

Run with the intended Worker CPython. The output must not already exist.
Cargo uses the committed lockfile, offline mode, explicit target directory and
one compile lane. No binary fetch, pip installation, or modification to the
original module tree occurs. Shell/build packaging owns deployment.
"""
from __future__ import annotations

import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

CRATE = Path(__file__).resolve().parent
ROOT = CRATE.parents[1]
LOADER = ROOT / "modules/agent/backend/native_bundle.py"

def source_digest():
    h = hashlib.sha256()
    files = [CRATE/"Cargo.toml", CRATE/"Cargo.lock", *sorted((CRATE/"src").rglob("*.rs"))]
    for path in files:
        name = path.relative_to(CRATE).as_posix().encode()
        data = path.read_bytes()
        for item in (name, data):
            h.update(len(item).to_bytes(8,"big"));h.update(item)
    return h.hexdigest()

def load_metadata():
    spec = importlib.util.spec_from_file_location("_agent_bundle_metadata", LOADER)
    metadata = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(metadata)
    return metadata

def build(output, target, profile):
    if output.exists() or output.is_symlink():
        raise RuntimeError("Agent bundle output must be a new local directory")
    if sys.implementation.name != "cpython":
        raise RuntimeError("Use the original Worker CPython to build")
    metadata = load_metadata()
    identity = metadata.runtime_identity()
    suffix = identity["extensionSuffix"]
    if not suffix or "/" in suffix or "\\" in suffix:
        raise RuntimeError("CPython extension suffix unavailable")
    if output.is_relative_to(target) or target.is_relative_to(output):
        raise RuntimeError("Keep Agent build target and bundle artifact separate")
    env = dict(os.environ, PYO3_PYTHON=sys.executable, CARGO_TARGET_DIR=str(target))
    # No source or provider secrets are used. Remap local paths in native binary.
    mappings = {
        ROOT.resolve(): "/repo", target.resolve(): "/target",
        Path(env.get("CARGO_HOME", Path.home()/".cargo")).resolve(): "/cargo",
        Path(env.get("RUSTUP_HOME", Path.home()/".rustup")).resolve(): "/rustup",
        Path.home().resolve(): "/user",
    }
    flags = [f"--remap-path-prefix={path}={alias}" for path,alias in sorted(mappings.items(),key=lambda pair:len(str(pair[0])))]
    env.pop("RUSTFLAGS", None)
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    before = source_digest()
    env["TALYX_AGENT_BUNDLE_SOURCE_SHA256"] = before
    args = ["cargo","build","--manifest-path",str(CRATE/"Cargo.toml"),"--locked","--offline","-j1"]
    if profile == "release":
        args.append("--release")
    subprocess.run(args, env=env, cwd=CRATE, check=True)
    if before != source_digest():
        raise RuntimeError("Agent Rust source changed during build")
    built = "talyx_agent_store_native.dll" if sys.platform=="win32" else ("libtalyx_agent_store_native.dylib" if sys.platform=="darwin" else "libtalyx_agent_store_native.so")
    binary = target/profile/built
    output.parent.mkdir(parents=True, exist_ok=True)
    staging = Path(tempfile.mkdtemp(prefix=".agent-store-", dir=output.parent))
    try:
        filename = metadata.MODULE + suffix
        shutil.copyfile(binary, staging/filename)
        # Isolated explicit import of the just-built digest-verified library.
        manifest = {
            "format":"talyx-agent-native-store", "abi":metadata.ABI,
            "runtime":identity, "binary":filename, "sha256":metadata.file_sha256(staging/filename),
            "sourceSha256":before, "capabilities":list(metadata.REQUIRED),
        }
        (staging/"manifest.json").write_text(json.dumps(manifest,sort_keys=True,indent=2)+"\n",encoding="utf-8")
        metadata.verify_manifest(staging)
        probe = """import importlib.util,sys
spec=importlib.util.spec_from_file_location('_agent_bundle_metadata',sys.argv[1])
m=importlib.util.module_from_spec(spec);spec.loader.exec_module(m)
path,manifest=m.verify_manifest(sys.argv[2])
spec=importlib.util.spec_from_file_location(m.MODULE,path)
module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module)
m.verify_module(module,manifest)
print('PASS Agent native ABI and all domain exports')"""
        subprocess.run([sys.executable,"-I","-c",probe,str(LOADER),str(staging)],check=True)
        if output.exists() or output.is_symlink():
            raise RuntimeError("Agent bundle output appeared during build")
        staging.rename(output)
    finally:
        if staging.exists():
            shutil.rmtree(staging)
    print(json.dumps(manifest,sort_keys=True))

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output",type=Path,required=True)
    parser.add_argument("--target-dir",type=Path,required=True)
    parser.add_argument("--profile",choices=("debug","release"),default="release")
    args=parser.parse_args()
    build(args.output.absolute(),args.target_dir.resolve(),args.profile)

if __name__=="__main__":
    main()
