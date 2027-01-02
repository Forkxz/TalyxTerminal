"""Assemble exact independent module releases for the explicit disposable product.
No selected provider, installed plugin, external source lookup or user profile.
Original per-module loaders remain the ABI/authentication authority.
"""
from __future__ import annotations
import hashlib,io,json,os,platform,shutil,stat,subprocess,sys,tarfile,zipfile
from pathlib import Path

PIN_PATH=Path(__file__).with_suffix(".json")
MODULES={"agent","developer","quant"}
MAX_MEMBER=32*1024*1024

def hash_file(path):
    with path.open("rb") as handle:return hashlib.file_digest(handle,"sha256").hexdigest()

def git(root,*args):
    return subprocess.check_output(["git","-C",str(root),*args])

def pins():
    value=json.loads(PIN_PATH.read_bytes())
    if (value["schema"]!=1 or set(value["modules"])!=MODULES or
        value["target"]!="linux-x86_64-cpython-312" or
        (sys.platform,platform.machine(),sys.implementation.cache_tag)!=("linux","x86_64","cpython-312")):
        raise RuntimeError("Unqualified native product module composition target")
    return value

def exact_source(root,module,meta):
    commit=meta["commit"];ui_commit=meta.get("uiCommit",commit)
    for ref,expected in ((f"{commit}^{{tree}}",meta["tree"]),
                         (f"{commit}:modules/{module}",meta["moduleTree"]),
                         (f"{ui_commit}:modules/{module}",meta["moduleTree"]),
                         (f"{ui_commit}:crates/talyx_{module}_native/src",meta["uiSourceTree"])):
        if git(root,"rev-parse","--verify",ref).decode().strip()!=expected:
            raise RuntimeError("Exact pinned source unavailable; fetch documented commits before launch")
    expected={}
    for row in git(root,"ls-tree","-r","-z",meta["moduleTree"]).split(b"\0"):
        if not row:continue
        head,rawpath=row.split(b"\t",1);mode,kind,blob=head.decode().split()
        path=Path(rawpath.decode())
        if mode!="100644" or kind!="blob" or path.is_absolute() or ".." in path.parts or path in expected:
            raise RuntimeError("Unsupported original pinned module source entry")
        expected[path]=blob
    return expected

def extract_source(root,module,destination,meta):
    expected=exact_source(root,module,meta)
    archive=git(root,"archive","--format=tar",meta["moduleTree"])
    written=set()
    destination.mkdir(mode=0o700)
    with tarfile.open(fileobj=io.BytesIO(archive)) as source:
        for member in source:
            path=Path(member.name)
            if member.isdir():continue
            if not member.isfile() or path not in expected or path in written or not (0<=member.size<=MAX_MEMBER):
                raise RuntimeError("Unexpected pinned module source archive member")
            raw=source.extractfile(member).read()
            blob=hashlib.sha1(f"blob {len(raw)}\0".encode()+raw).hexdigest()
            if blob!=expected[path]:raise RuntimeError("Pinned module source blob mismatch")
            target=destination/path;target.parent.mkdir(parents=True,exist_ok=True);target.write_bytes(raw);written.add(path)
    if written!=set(expected):raise RuntimeError("Incomplete exact module archive")

def exact_archive(path,digest):
    if path.is_symlink() or not path.is_file() or not 0<path.stat().st_size<=MAX_MEMBER:
        raise RuntimeError("Missing/nonregular native module artifact archive")
    raw=path.read_bytes()
    if hashlib.sha256(raw).hexdigest()!=digest:raise RuntimeError("Exact module artifact archive SHA mismatch")
    return raw

def bundle_files(raw,meta):
    expected=meta["files"];members={}
    if meta["archive"].endswith(".zip"):
        with zipfile.ZipFile(io.BytesIO(raw)) as f:
            for entry in f.infolist():
                if (entry.filename not in expected or entry.filename in members or entry.is_dir()
                    or not 0<entry.file_size<=MAX_MEMBER):
                    raise RuntimeError("Unexpected native module ZIP member")
                members[entry.filename]=f.read(entry)
    else:
        with tarfile.open(fileobj=io.BytesIO(raw)) as f:
            for entry in f:
                if (entry.name not in expected or entry.name in members or not entry.isfile()
                    or not 0<entry.size<=MAX_MEMBER):
                    raise RuntimeError("Unexpected native module tar member")
                members[entry.name]=f.extractfile(entry).read()
    if set(members)!=set(expected) or any(hashlib.sha256(raw).hexdigest()!=expected[name] for name,raw in members.items()):
        raise RuntimeError("Native module artifact member SHA mismatch")
    return members

def freeze(root,profile,archives):
    config=pins()
    # No implicit downloads, no arbitrary import path; all original module
    # sources must already be present as exact pinned Git objects.
    if not archives.is_absolute() or archives.is_symlink() or not archives.is_dir():
        raise RuntimeError("Select the directory of the three exact release archives")
    folder=profile/"composition-input";folder.mkdir(mode=0o700)
    for module,meta in config["modules"].items():
        exact_source(root,module,meta)
        raw=exact_archive(archives/meta["archive"],meta["archiveSha256"])
        bundle_files(raw,meta)
        (folder/meta["archive"]).write_bytes(raw)
    if subprocess.run(["git","-C",str(root),"diff","--quiet"],check=False).returncode:
        raise RuntimeError("Stage exact product source before composing, no unrecorded source changes")
    for name,sha in config["sdkReferenceFiles"].items():
        if hash_file(root/name)!=sha:raise RuntimeError("Exact original SDK reference changed")
    evidence={**config,"shellHead":git(root,"rev-parse","HEAD").decode().strip(),
              "shellSourceTree":git(root,"write-tree").decode().strip(),"pinManifestSha256":hash_file(PIN_PATH)}
    (folder/"composition.json").write_text(json.dumps(evidence,sort_keys=True))
    return evidence

def freeze_packaged(root,profile,manifest):
    config=pins()
    if manifest["modulePins"]!=config:raise RuntimeError("Packaged product pin manifest mismatch")
    folder=profile/"composition-input";folder.mkdir(mode=0o700)
    for module,meta in config["modules"].items():
        raw=exact_archive(root/"preview-artifacts/archives"/meta["archive"],meta["archiveSha256"])
        bundle_files(raw,meta);(folder/meta["archive"]).write_bytes(raw)
        if not manifest["moduleBlobs"].get(module):raise RuntimeError("Missing packaged original source inventory")
    for name,sha in config["sdkReferenceFiles"].items():
        if hash_file(root/name)!=sha:raise RuntimeError("Exact packaged SDK reference changed")
    evidence={**config,"shellHead":manifest["shellBase"],"shellSourceTree":manifest["shellSourceTree"],
              "pinManifestSha256":hash_file(PIN_PATH),"packaged":True,"moduleBlobs":manifest["moduleBlobs"]}
    (folder/"composition.json").write_text(json.dumps(evidence,sort_keys=True));return evidence

def extract_packaged_source(root,module,destination,expected):
    source=root/"modules"/module;actual=set();destination.mkdir(mode=0o700)
    for file in source.rglob("*"):
        if file.is_symlink():raise RuntimeError("Packaged module source link refused")
        if file.is_dir():continue
        path=file.relative_to(source).as_posix()
        if path not in expected or not file.is_file() or file.stat().st_size>MAX_MEMBER:raise RuntimeError("Unexpected packaged original source file")
        raw=file.read_bytes();blob=hashlib.sha1(f"blob {len(raw)}\0".encode()+raw).hexdigest()
        if blob!=expected[path]:raise RuntimeError("Packaged original source blob mismatch")
        dst=destination/path;dst.parent.mkdir(parents=True,exist_ok=True)
        with dst.open("xb") as out:out.write(raw)
        actual.add(path)
    if actual!=set(expected):raise RuntimeError("Incomplete packaged original source inventory")

def stage(root,profile,module,destination):
    config=pins();meta=config["modules"][module];folder=profile/"composition-input"
    evidence=json.loads((folder/"composition.json").read_bytes())
    if evidence["modules"]!=config["modules"] or evidence["pinManifestSha256"]!=hash_file(PIN_PATH):
        raise RuntimeError("Frozen product composition manifest mismatch")
    if evidence.get("packaged") is True:
        extract_packaged_source(root,module,destination,evidence["moduleBlobs"][module])
    else:
        extract_source(root,module,destination,meta)
    files=bundle_files(exact_archive(folder/meta["archive"],meta["archiveSha256"]),meta)
    target=destination/meta["destination"]
    target.mkdir(parents=True,mode=0o700)
    for name,raw in files.items():
        p=target/name
        if p.exists() or p.is_symlink():raise RuntimeError("Pinned source unexpectedly included binary artifact")
        p.write_bytes(raw);p.chmod(0o400)

def stage_sdk_references(root,profile):
    # Existing official SDK provider resolves these fixed original references
    # relative to its staged worker installation. Copy only the six approved
    # read-only documents, never the user profile or any arbitrary path.
    config=pins()
    evidence=json.loads((profile/"composition-input/composition.json").read_bytes())
    if evidence["sdkReferenceFiles"]!=config["sdkReferenceFiles"]:
        raise RuntimeError("Frozen SDK reference identity changed")
    for name,sha in config["sdkReferenceFiles"].items():
        path=root/name
        raw=path.read_bytes()
        if hashlib.sha256(raw).hexdigest()!=sha:raise RuntimeError("Exact original SDK reference mismatch")
        target=profile/name
        target.parent.mkdir(parents=True,exist_ok=True)
        with target.open("xb") as out:out.write(raw)
        target.chmod(0o400)

def apply_environment(official):
    # This is selected only by the explicit disposable product launcher,
    # never by a retained real profile or worker-supplied path.
    dev=official/"developer"/"native/product-bundle"/"developer-native-bundle.json"
    os.environ.update(TALYX_AGENT_NATIVE_STORE="1",TALYX_AGENT_NATIVE_BUNDLE="1",
        TALYX_NATIVE_DISPOSABLE_AGENT="yes",TALYX_DEVELOPER_NATIVE_BUNDLE=str(dev),
        TALYX_DEVELOPER_NATIVE_BUNDLE_SHA256=pins()["modules"]["developer"]["files"][dev.name],
        TALYX_DEVELOPER_NATIVE_BUNDLE_DISPOSABLE="yes")

def observed(profile,module,pid):
    """Actual owned SDK child mapped exactly the pinned module library bytes.
    No other process inspection or payload/secret/env logging."""
    meta=pins()["modules"].get(module)
    if meta is None:return None
    base=profile/"official"/module/meta["destination"]
    expected={str(base/n):sha for n,sha in meta["files"].items() if n.endswith(".so")}
    mapped=set()
    for line in Path(f"/proc/{pid}/maps").read_text().splitlines():
        parts=line.split(maxsplit=5)
        if len(parts)==6 and parts[5] in expected:mapped.add(parts[5])
    if mapped!=set(expected):raise RuntimeError(f"Actual ready {module} worker native artifacts not mapped")
    if any(hash_file(Path(p))!=sha for p,sha in expected.items()):raise RuntimeError("Actual mapped native artifact changed")
    return {"mode":"verified-native-bundle","workerPid":pid,"sourceCommit":meta["commit"],
            "moduleTree":meta["moduleTree"],"uiCommit":meta.get("uiCommit",meta["commit"]),"artifacts":{Path(p).name:sha for p,sha in expected.items()}}
