#!/usr/bin/env python3
"""Build one reproducible-input Quant CPython rank bundle; no shared install."""
from __future__ import annotations
import argparse
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

CRATE=Path(__file__).resolve().parent
ROOT=CRATE.parents[1]
NATIVE=ROOT/"modules/quant/native"

def direct_import(name,path):
    spec=importlib.util.spec_from_file_location(name,path)
    mod=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod

META=direct_import("_rank_bundle_metadata",NATIVE/"rank_bundle.py")
def source_sha256():
    digest=META.source_digest(CRATE)
    if digest is None:
        raise RuntimeError("Quant rank source manifest missing")
    return digest

def build(output,target,profile):
    if output.exists()or output.is_symlink(): raise RuntimeError("Quant bundle output already exists")
    runtime=META.runtime_identity()
    if runtime["implementation"]!="cpython" or not runtime["extensionSuffix"]:raise RuntimeError("Requires CPython extension ABI")
    env=os.environ.copy()
    env["CARGO_TARGET_DIR"]=str(target);env["CARGO_BUILD_JOBS"]="1";env["PYO3_PYTHON"]=sys.executable
    env["CARGO_PROFILE_RELEASE_STRIP"]="symbols"
    env.pop("RUSTFLAGS",None)
    mapping={ROOT:"/repo",target:"/target",Path(env.get("CARGO_HOME",Path.home()/".cargo")).resolve():"/cargo",
             Path(env.get("RUSTUP_HOME",Path.home()/".rustup")).resolve():"/rustup",Path.home().resolve():"/user"}
    env["CARGO_ENCODED_RUSTFLAGS"]="\x1f".join(f"--remap-path-prefix={p}={a}" for p,a in sorted(mapping.items(),key=lambda item:len(str(item[0]))))
    before=source_sha256()
    cmd=["cargo","build","--manifest-path",str(CRATE/"Cargo.toml"),"--locked","--offline","--features","extension-module","-j1"]
    if profile=="release":cmd.append("--release")
    subprocess.run(cmd,env=env,cwd=CRATE,check=True)
    if before!=source_sha256():raise RuntimeError("Quant source changed during bundle build")
    filename="talyx_quant_rank.dll" if sys.platform=="win32" else ("libtalyx_quant_rank.dylib" if sys.platform=="darwin" else "libtalyx_quant_rank.so")
    built=target/profile/filename
    output.parent.mkdir(parents=True,exist_ok=True)
    staging=Path(tempfile.mkdtemp(prefix=".quant-rank-",dir=output.parent))
    try:
        binary=META.MODULE+runtime["extensionSuffix"]
        shutil.copyfile(built,staging/binary)
        # ABI read from exact loader constant, without importing the package.
        import ast
        abi=next(x.value.value for x in ast.parse((NATIVE/"rank_core.py").read_text()).body
                 if isinstance(x,ast.Assign) and any(isinstance(y,ast.Name) and y.id=="ABI_VERSION" for y in x.targets))
        manifest={"format":META.FORMAT,"abi":abi,"runtime":runtime,"binary":binary,
                  "sha256":META.file_sha256(staging/binary),"sourceSha256":before,"capabilities":list(META.REQUIRED)}
        (staging/"manifest.json").write_text(json.dumps(manifest,sort_keys=True,indent=2)+"\n",encoding="utf-8")
        META.verify_bundle(staging,abi,before)
        probe="""import importlib.util,sys
s=importlib.util.spec_from_file_location('_rank_meta',sys.argv[1]);m=importlib.util.module_from_spec(s);s.loader.exec_module(m)
path,manifest=m.verify_bundle(sys.argv[2],int(sys.argv[3]),sys.argv[4])
s=importlib.util.spec_from_file_location(m.MODULE,path);extension=importlib.util.module_from_spec(s);s.loader.exec_module(extension)
m.verify_module(extension,manifest)
print('PASS Quant rank native bundle ABI, exact source and all exports')"""
        subprocess.run([sys.executable,"-I","-c",probe,str(NATIVE/"rank_bundle.py"),str(staging),str(abi),before],check=True)
        if output.exists() or output.is_symlink():raise RuntimeError("Quant bundle destination appeared during build")
        staging.rename(output)
    finally:
        if staging.exists():shutil.rmtree(staging)
    print(json.dumps(manifest,sort_keys=True))

def main():
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--output",type=Path,required=True);ap.add_argument("--target-dir",type=Path,required=True)
    ap.add_argument("--profile",choices=("debug","release"),default="release")
    args=ap.parse_args();build(args.output.absolute(),args.target_dir.resolve(),args.profile)
if __name__=="__main__":main()
