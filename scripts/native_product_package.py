"""Build-time exact Linux native preview. No runtime Git/Cargo or checkout.
Original Python Host/SDK and provider compatibility remain; matching external
CPython3.12 dependencies are required. Manifest is integrity, not signing.
"""
from __future__ import annotations
import argparse, hashlib, importlib.metadata, io, json, platform, re, shutil, stat, subprocess, sys, tarfile, zipfile
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
MANIFEST="native-preview-manifest.json"
TARGET="linux-x86_64-cpython-312"
ARTIFACTS={
 "talyx-native-shell":("talyx_native_shell","talyx-native-shell"),
 "native-runtime/talyx-worker-supervisor":("talyx_worker_supervisor","talyx-worker-supervisor"),
 "native-runtime/talyx-restart-controller":("talyx_worker_supervisor","talyx-restart-controller"),
 "native-runtime/libtalyx_kernel_waiting.so":("talyx_kernel_waiting","libtalyx_kernel_waiting.so"),
 "native-workspace-repository.so":("talyx_workspace_repository","libtalyx_workspace_repository.so"),
 "native-host-settings.so":("talyx_host_settings","libtalyx_host_settings.so"),
 "native-host-records.so":("talyx_host_records","libtalyx_host_records.so")}
STORE={"native-workspace-repository":"talyx_workspace_repository","native-host-settings":"talyx_host_settings","native-host-records":"talyx_host_records"}
SOURCE=("host","kernel","sdk","contracts","docs","scripts","vocabulary","tools","modules/__init__.py",
 "modules/chart","modules/market","pyproject.toml","uv.lock","LICENSE","NOTICE","crates/talyx_native_shell/tests/native_market_fixture_worker.py",
 "tests/fixtures/market/__init__.py","tests/fixtures/market/replay.py")
MAX_FILE=100*1024*1024
PINE_UPSTREAM="pynesys_pynecore-6.10.7-cp312-cp312-manylinux2014_x86_64.manylinux_2_17_x86_64.manylinux_2_28_x86_64.whl"
PINE_UPSTREAM_SHA="379aff2719a7225f68b40de4e954f5da0ef78009d3c44e24dcad826a52da97a7"
PINE_UPSTREAM_URL="https://files.pythonhosted.org/packages/28/78/bdb9f027c40554dde20635ce968072e38c86fc18dcc40f323eadbc570aac/"+PINE_UPSTREAM
PINE_PATCHED_SHA="f732e7aef72a799e0b114368a74ac60e3b58e60bbe27758c3336e66cfdf85500"
PINE_PATCHED="pynesys_pynecore-6.10.7-8talyx-cp312-cp312-manylinux2014_x86_64.manylinux_2_17_x86_64.manylinux_2_28_x86_64.whl"

def digest(path):
    with path.open("rb") as f:return hashlib.file_digest(f,"sha256").hexdigest()
def runtime_versions():
    names={re.sub(r"[-_.]+","-",d.metadata["Name"]).lower() for d in importlib.metadata.distributions() if d.metadata.get("Name")}
    return {n:importlib.metadata.version(n) for n in sorted(names)}
def inventory(root):
    files={}
    for p in sorted(root.rglob("*")):
        rel=p.relative_to(root).as_posix();mode=p.lstat().st_mode
        if stat.S_ISDIR(mode):continue
        if not stat.S_ISREG(mode) or p.is_symlink() or p.stat().st_nlink!=1 or p.stat().st_size>MAX_FILE:
            raise RuntimeError(f"Unexpected package entry {rel}")
        if rel!=MANIFEST:files[rel]=digest(p)
    return files
def verify(root,*,runtime=True):
    if root.resolve()!=root or root.is_symlink():raise RuntimeError("Use exact extracted native preview directory")
    m=json.loads((root/MANIFEST).read_bytes())
    if m.get("schema")!=1 or m.get("target")!=TARGET or (sys.platform,platform.machine(),sys.implementation.cache_tag)!=("linux","x86_64","cpython-312"):
        raise RuntimeError("Native preview requires Linux x86_64 CPython3.12")
    if inventory(root)!=m["files"]:raise RuntimeError("Native preview package content/inventory changed")
    engine=m["chartEngine"]
    if (engine["upstreamSha256"]!=PINE_UPSTREAM_SHA or engine["patchedSha256"]!=PINE_PATCHED_SHA
        or m["files"].get("preview-artifacts/"+PINE_PATCHED)!=PINE_PATCHED_SHA
        or any(m["files"].get(name)!=sha for name,sha in engine["files"].items())):
        raise RuntimeError("Exact packaged original patched Chart engine identity changed")
    if runtime:
        actual=runtime_versions()
        missing=[f"{k}=={v}" for k,v in m["pythonDistributions"].items() if actual.get(k)!=v]
        if missing:raise RuntimeError("Matching Python environment required; absent/mismatched: "+", ".join(missing[:12]))
    return m
def copy_checked(root,manifest,name,destination):
    expected=manifest["files"].get(name);src=root/name
    if expected is None or not src.is_file() or src.is_symlink() or digest(src)!=expected:
        raise RuntimeError("Native preview artifact identity changed")
    destination.parent.mkdir(parents=True,exist_ok=True)
    with destination.open("xb") as out,src.open("rb") as f:shutil.copyfileobj(f,out)
    if digest(destination)!=expected:raise RuntimeError("Native preview artifact copy changed")
def freeze_runtime(root,profile,manifest):
    from native_product_runtime import FILES
    folder=profile/"native-runtime";folder.mkdir(mode=0o700);facts={}
    for key,(crate,name) in FILES.items():
        dst=folder/name;copy_checked(root,manifest,"preview-artifacts/native-runtime/"+name,dst);dst.chmod(0o500)
        facts[key]=digest(dst);facts[crate+"Lock"]=manifest["files"][f"crates/{crate}/Cargo.lock"]
    (folder/"manifest.json").write_text(json.dumps(facts,sort_keys=True));return facts
def freeze_store(root,profile,manifest,key):
    dst=profile/(key+".so");copy_checked(root,manifest,"preview-artifacts/"+dst.name,dst)
    facts={"abi":1,"binarySha256":digest(dst),"lockSha256":manifest["files"][f"crates/{STORE[key]}/Cargo.lock"]}
    (profile/(key+".json")).write_text(json.dumps(facts));return facts
def stage_pine(root,out,upstream):
    # Use the original repository's patch function and exact accepted source
    # hashes, not another engine or a mutable patch to the user's Python.
    import sys
    sys.path.insert(0,str(root))
    from scripts.build_chart_engine import patch_wheel_bytes,PATCH_ID
    if upstream.name!=PINE_UPSTREAM or digest(upstream)!=PINE_UPSTREAM_SHA:
        raise RuntimeError("Exact official Linux PyneCore wheel required at build")
    patched,hashes=patch_wheel_bytes(upstream.read_bytes(),expected_sha256=PINE_UPSTREAM_SHA,platform="linux_x86_64")
    if hashlib.sha256(patched).hexdigest()!=PINE_PATCHED_SHA:raise RuntimeError("Exact original patched Linux engine differs")
    (out/"preview-artifacts"/PINE_PATCHED).write_bytes(patched)
    seen=set()
    with zipfile.ZipFile(io.BytesIO(patched)) as z:
        for member in z.infolist():
            path=Path(member.filename)
            if member.is_dir():continue
            if (path.is_absolute() or ".." in path.parts or path.as_posix() in seen or member.file_size>MAX_FILE
                or path.parts[0] not in ("pynecore","pynesys_pynecore-6.10.7.dist-info")):
                raise RuntimeError("Unexpected exact patched Linux wheel entry")
            dst=out/path;dst.parent.mkdir(parents=True,exist_ok=True)
            with dst.open("xb") as stream:stream.write(z.read(member))
            if path.suffix==".so":dst.chmod(0o500)
            seen.add(path.as_posix())
    if any(digest(out/name)!=sha for name,sha in hashes.items()):raise RuntimeError("Patched engine extraction identity differs")
    return {"upstreamWheel":PINE_UPSTREAM,"upstreamUrl":PINE_UPSTREAM_URL,"upstreamSha256":PINE_UPSTREAM_SHA,
            "patchedWheel":PINE_PATCHED,"patchedSha256":PINE_PATCHED_SHA,"patchId":PATCH_ID,"files":hashes}

def build(root,out,archives,wheel,pine_wheel):
    from native_product_composition import pins,exact_source,extract_source,exact_archive,bundle_files,hash_file
    from native_host_transport import WHEEL,WHEEL_SHA
    if out.exists() or out.resolve().is_relative_to(root):raise RuntimeError("Select a new external assembly directory")
    if subprocess.run(["git","-C",str(root),"diff","--quiet"]).returncode:raise RuntimeError("Stage exact product source before packaging")
    tree=subprocess.check_output(["git","-C",str(root),"write-tree"],text=True).strip()
    base=subprocess.check_output(["git","-C",str(root),"rev-parse","HEAD"],text=True).strip();cfg=pins()
    for crate in sorted({c for c,_ in ARTIFACTS.values()}):
        d=root/"crates"/crate
        command=["cargo","build","--release","--locked","--offline","-j","1","--manifest-path",str(d/"Cargo.toml"),"--target-dir",str(d/"target")]
        if crate=="talyx_native_shell":command+=["--no-default-features","--features","fixture-native-plugins","--bin","talyx-native-shell"]
        subprocess.run(command,cwd=root,check=True)
    out.mkdir(mode=0o700)
    raw=subprocess.check_output(["git","-C",str(root),"archive","--format=tar",tree,*SOURCE])
    with tarfile.open(fileobj=io.BytesIO(raw)) as source:
        for member in source:
            p=Path(member.name)
            if member.isdir():continue
            if not member.isfile() or p.is_absolute() or ".." in p.parts or member.size>MAX_FILE:raise RuntimeError("Unsupported staged preview source entry")
            dst=out/p;dst.parent.mkdir(parents=True,exist_ok=True)
            with dst.open("xb") as stream:stream.write(source.extractfile(member).read())
    module_files={}
    for module,meta in cfg["modules"].items():
        entries=exact_source(root,module,meta);extract_source(root,module,out/"modules"/module,meta)
        module_files[module]={p.as_posix():blob for p,blob in entries.items()}
        data=exact_archive(archives/meta["archive"],meta["archiveSha256"]);bundle_files(data,meta)
        dst=out/"preview-artifacts/archives"/meta["archive"];dst.parent.mkdir(parents=True,exist_ok=True);dst.write_bytes(data)
    if wheel.name!=WHEEL or hash_file(wheel)!=WHEEL_SHA:raise RuntimeError("Exact original Rust ASGI wheel required")
    shutil.copyfile(wheel,out/"preview-artifacts"/WHEEL)
    pine=stage_pine(root,out,pine_wheel)
    for name,(crate,file) in ARTIFACTS.items():
        src=root/"crates"/crate/"target/release"/file;dst=out/"preview-artifacts"/name
        dst.parent.mkdir(parents=True,exist_ok=True);shutil.copyfile(src,dst);dst.chmod(0o500)
        lockdst=out/"crates"/crate/"Cargo.lock";lockdst.parent.mkdir(parents=True,exist_ok=True)
        if not lockdst.exists():lockdst.write_bytes(subprocess.check_output(["git","-C",str(root),"show",f"{tree}:crates/{crate}/Cargo.lock"]))
    (out/"launch.sh").write_text("""#!/bin/sh
set -eu
cd "$(dirname "$0")"
unset PYTHONPATH
export PYTHONNOUSERSITE=1 PYTHONDONTWRITEBYTECODE=1
exec "${TALYX_PYTHON:-python3.12}" -B scripts/native_shell_preview.py --confirm-disposable --packaged-product "$@"
""");(out/"launch.sh").chmod(0o500)
    versions=runtime_versions()
    (out/"requirements-python.txt").write_text("\n".join(f"{k}=={v}" for k,v in versions.items())+"\n")
    (out/"README-NATIVE-PREVIEW.txt").write_text("""Talyx native Linux preview (synthetic workspace)
Requires Linux x86_64, working desktop OpenGL/Mesa, kernel pidfd and CPython
3.12 with the versions in requirements-python.txt. This archive does not
include a Python runtime. Use a matching existing environment or install
these dependencies yourself. The original hash-verified patched Linux PyneCore
wheel is included and loaded from package root by original workers; the
external Python installation is not changed. No Git, Cargo, checkout or
downloads at launch.
Run: TALYX_PYTHON=/path/to/python3.12 ./launch.sh
Optional: ./launch.sh --report /path/to/new-report.json
A fresh disposable five-pane workspace uses local synthetic data.
Close the window to stop its owned Host/workers and remove the private profile.
No real profile/provider credentials, signed installer, Mac/Windows acceptance
or production rollout. The manifest records provenance, not a publisher signature.
""")
    m={"schema":1,"target":TARGET,"shellBase":base,"shellSourceTree":tree,"modulePins":cfg,"moduleBlobs":module_files,"chartEngine":pine,"pythonVersion":sys.version.split()[0],"pythonDistributions":versions,"files":inventory(out)}
    (out/MANIFEST).write_text(json.dumps(m,indent=2,sort_keys=True));verify(out.resolve());return m
if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--output",type=Path,required=True);p.add_argument("--archives",type=Path,required=True);p.add_argument("--wheel",type=Path,required=True);p.add_argument("--pine-wheel",type=Path,required=True)
    a=p.parse_args();m=build(ROOT,a.output.resolve(),a.archives.resolve(),a.wheel.resolve(),a.pine_wheel.resolve())
    print(json.dumps({"files":len(m["files"]),"shellSourceTree":m["shellSourceTree"],"target":m["target"]}))
