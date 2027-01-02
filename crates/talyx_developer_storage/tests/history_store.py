"""Exact actual FileHistory original/native physical bytes and failure ordering."""
from __future__ import annotations
import hashlib
import json
import os
import sys
import tempfile
from pathlib import Path
from threading import RLock
from types import SimpleNamespace
from unittest.mock import patch

from talyx_sdk import ContractError
from modules.developer.backend.native_storage import native_storage
from modules.developer.backend.projects import history as impl
from modules.developer.backend.projects.history import FileHistory
PATH="TALYX_DEVELOPER_STORAGE_NATIVE"; HASH="TALYX_DEVELOPER_STORAGE_NATIVE_SHA256"; GATE="TALYX_DEVELOPER_STORAGE_DISPOSABLE"
def mode(lib=None):
    if lib:os.environ[PATH]=str(lib);os.environ[HASH]=hashlib.sha256(lib.read_bytes()).hexdigest();os.environ[GATE]="yes"
    else:
        for key in (PATH,HASH,GATE):os.environ.pop(key,None)
    native_storage.cache_clear();assert bool(native_storage())==bool(lib)
def digest(data):return hashlib.sha256(data).hexdigest()
def refused(fn,code):
    try:fn()
    except ContractError as error:
        assert error.code==code,(error.code,code);return (error.code,error.message)
    raise AssertionError(code)
def failed(fn):
    try:fn()
    except OSError as error:return type(error).__name__,str(error)
    raise AssertionError("Expected injected original I/O error")

def fixture(root,lib=None):
    mode(lib);root.mkdir()
    source=root/"source.txt";source.write_text("source sentinel")
    store=FileHistory(root/"state",RLock());project="fixture";directory=store._directory(project)
    counter=0;clock=0
    def fixed_uuid():
        nonlocal counter;counter+=1
        return SimpleNamespace(hex=f"{counter:032x}")
    def fixed_now():
        nonlocal clock;clock+=1
        return f"2027-01-02T20:00:{clock:02d}+00:00"
    def physical():
        idx=directory/"index.json"
        blobs=directory/"blobs"
        return (idx.read_bytes() if idx.is_file() else None,{p.name:p.read_bytes() for p in blobs.iterdir() if p.is_file()} if blobs.exists() else {})
    def verify():
        index=store._index(project)
        used={item["version"] for f in index["files"].values() for item in f["revisions"]}
        raw,blobs=physical()
        assert set(blobs)==used and all(digest(data)==name for name,data in blobs.items())
        assert source.read_text()=="source sentinel"
        return physical()
    states=[]
    with patch.object(impl,"uuid4",fixed_uuid), patch.object(impl,"_revision_now",fixed_now), patch.object(impl,"MAX_PROJECT",15), patch.object(impl,"MAX_REVISIONS",3):
        for name,data in [("nested\\a",b"abcde"),("b",b"abcde"),("nested/a",b"abcde"),
                          ("nested/a",b"second"),("nested/a",b"3"),("b",b"last"),
                          ("nested/a",b"four"),("nested/a",b"fifth"),("b",b"\xef\xbb\xbfhi")]:
            store.capture(project,name,data,"fixture")
            states.append(verify())
        for relative in ("nested/a","b"):
            for revision in store.list(project,relative)["revisions"]:
                result=store.read(project,relative,revision["revisionId"],keep_bom=True)
                assert digest(result["content"].encode())==result["version"]
            states.append(store.list(project,relative))
            states.append(refused(lambda:store.read(project,relative,"missing"),"source_unavailable"))
        # Dedup read and no-op capture leave exact persisted bytes.
        before=physical();store.capture(project,"b",b"\xef\xbb\xbfhi","duplicate")
        assert physical()==before
        # Blob failure must not advance index or create partial history.
        atomic=impl.atomic_bytes
        def fail_blob(path,data):
            if path.parent.name=="blobs":raise PermissionError("blob unavailable")
            atomic(path,data)
        with patch.object(impl,"atomic_bytes",fail_blob):
            states.append(failed(lambda:store.capture(project,"new",b"novel","blob failure")))
        assert physical()==before
        # Original commit order writes blob before index: failed index keeps
        # existing index byte-exact; orphan stays until next successful save.
        orphan=digest(b"orphan")
        def fail_index(path,data):
            if path.name=="index.json":raise PermissionError("index unavailable")
            atomic(path,data)
        with patch.object(impl,"atomic_bytes",fail_index):
            states.append(failed(lambda:store.capture(project,"new",b"orphan","index failure")))
        assert physical()[0]==before[0] and physical()[1][orphan]==b"orphan"
        states.append(physical())
        store.capture(project,"new",b"kept","cleanup")
        assert orphan not in physical()[1]
        states.append(verify())
        # Actual cleanup happens only after successful atomic index commit.
        extra=directory/"blobs"/digest(b"obsolete")
        extra.write_bytes(b"obsolete")
        unlink=Path.unlink
        def fail_cleanup(path,*args,**kwargs):
            if path==extra:raise PermissionError("cleanup unavailable")
            return unlink(path,*args,**kwargs)
        with patch.object(impl,"MAX_PROJECT",1000), patch.object(impl,"MAX_REVISIONS",100), patch.object(Path,"unlink",fail_cleanup):
            states.append(failed(lambda:store.capture(project,"new",b"after","cleanup failure")))
        assert extra.exists() and store.read(project,"new",store.list(project,"new")["revisions"][0]["revisionId"])["content"]=="after"
        states.append(physical())
        store.capture(project,"new",b"final","cleanup retry via original next capture")
        assert not extra.exists()
        states.append(verify())
        # Oversize source creates no revision; original empty source entry/index policy unchanged.
        with patch.object(impl,"MAX_FILE",4):
            store.capture(project,"oversize",b"five!","too large")
            assert store.list(project,"oversize")["revisions"]==[]
        states.append(verify())
        # Physical revision integrity and binary refusal; only synthetic blobs.
        store.capture(project,"binary",b"\xff","invalid")
        bad=store.list(project,"binary")["revisions"][0]["revisionId"]
        states.append(refused(lambda:store.read(project,"binary",bad),"binary_resource"))
        store.capture(project,"nul",b"a\x00b","invalid")
        bad=store.list(project,"nul")["revisions"][0]["revisionId"]
        states.append(refused(lambda:store.read(project,"nul",bad),"binary_resource"))
        store.capture(project,"bom",b"\xef\xbb\xbfhi","bom")
        rev=store.list(project,"bom")["revisions"][0]["revisionId"]
        assert store.read(project,"bom",rev)["content"]=="hi"
        assert store.read(project,"bom",rev,keep_bom=True)["content"]=="\ufeffhi"
        blob=directory/"blobs"/digest(b"\xef\xbb\xbfhi")
        original_blob=blob.read_bytes();blob.write_bytes(b"damaged")
        states.append(refused(lambda:store.read(project,"bom",rev),"invalid_material"))
        blob.write_bytes(original_blob)
        states.append(verify())
        states.append(refused(lambda:store.list("../outside","x"),"invalid_input"))
        reopened=FileHistory(root/"state",RLock())
        assert reopened.read(project,"bom",rev,keep_bom=True)["content"]=="\ufeffhi"
        states.append(physical())
    return states
if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="talyx-developer-history-storage-") as temp:
        root=Path(temp);lib=Path(sys.argv[1]).resolve()
        original=fixture(root/"original");native=fixture(root/"native",lib)
        assert original==native,(original,native)
        print(json.dumps({"actualOriginalNativeExact":True,"comparedOutcomes":len(native),"indexAndBlobBytesExact":True,
                          "sharedDedupAndRetention":True,"blobFailurePreserved":True,"indexFailureOriginalOrphanPolicy":True,
                          "cleanupFailureAfterCommit":True,"binaryCorruptionAndProjectKeyRefused":True,"sourceUntouched":True}))
    mode()
