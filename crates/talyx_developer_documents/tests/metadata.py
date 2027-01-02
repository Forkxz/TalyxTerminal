"""Differential history planning/checkpoint selection and actual original stores.
All files and generated records here are synthetic disposable fixtures."""
from __future__ import annotations
import hashlib
import json
import os
import random
import sys
import tempfile
from pathlib import Path
from threading import RLock

from talyx_sdk import ContractError
from modules.developer.backend.documents.native_domain import NativeDocuments,native_domain
from modules.developer.backend.documents.checkpoints import CheckpointStore,source_identity
from modules.developer.backend.projects import history
from modules.developer.backend.projects.history import FileHistory,_retention_python

PATH="TALYX_DEVELOPER_DOCUMENTS_NATIVE"
HASH="TALYX_DEVELOPER_DOCUMENTS_NATIVE_SHA256"

def failure(fn,code):
    try:fn()
    except ContractError as e:assert e.code==code,e.code
    else:raise AssertionError("Expected original contract refusal")

def oracle(lib):
    native=NativeDocuments(lib,hashlib.sha256(lib.read_bytes()).hexdigest())
    rng=random.Random(793)
    for case in range(1500):
        files=[[{"revisionId":str(f)+":"+str(i),"version":str(rng.randrange(6)),"createdAt":str(rng.randrange(4)),"size":rng.randrange(25)}
                 for i in range(rng.randrange(12))] for f in range(rng.randrange(7))]
        cap,n=rng.randrange(50),rng.randrange(1,8)
        assert native.history_plan(files,cap,n)==_retention_python(files,cap,n),files
    for case in range(500):
        keys=rng.sample([str(i) for i in range(30)],rng.randrange(30))
        assert native.checkpoint_order(keys)==sorted(range(len(keys)),key=lambda i:keys[i])
        selected=[rng.choice(keys) for _ in range(5)] if keys else []
        assert native.checkpoint_select(keys,selected)==[i for i,k in enumerate(keys) if k in selected]
        assert native.checkpoint_select(keys,None)==list(range(len(keys)))
        assert native.history_select(keys,"missing") is None
        if keys:assert native.history_select(keys,keys[-1])==len(keys)-1
    failure(lambda:native.checkpoint_order(["x","x"]),"invalid_input")
    failure(lambda:native.checkpoint_select(["x"],["not present"]),"source_unavailable")
    raws=[b"",b"\xef\xbb\xbf",b"\xef\xbb\xbf"*2,b"\0","😀\r\n".encode(),b"\xff",b"\xed\xa0\x80"]
    for _ in range(500):raws.append(bytes(rng.randrange(256) for _ in range(rng.randrange(14))))
    for raw in raws:
        try:
            py=raw.decode("utf-8")
            if "\0" in py:raise UnicodeError()
        except UnicodeError:
            try:native.decode_source(raw,keep_bom=True)
            except UnicodeError:pass
            else:raise AssertionError("Original rejected raw revision")
        else:assert native.decode_source(raw,keep_bom=True)==py
    print(json.dumps({"historyPlanCases":1500,"checkpointSelectionCases":500,"keepBomDecodeCases":len(raws),"allExact":True}))

def mode(root,lib=None):
    root.mkdir()
    if lib:
        os.environ[PATH]=str(lib);os.environ[HASH]=hashlib.sha256(lib.read_bytes()).hexdigest()
    else:os.environ.pop(PATH,None);os.environ.pop(HASH,None)
    native_domain.cache_clear()
    assert bool(native_domain())==bool(lib)
    history.MAX_PROJECT=15;history.MAX_REVISIONS=3
    hist=FileHistory(root,RLock())
    source=root/"source.py";source.write_bytes(b"never touch this")
    project="fixture"
    states=[]
    # Same bytes referenced by two files and eviction at both byte and
    # per-file count limits. Original index and blob writers remain sole owner.
    for name,content in [("a",b"abcde"),("b",b"abcde"),("a",b"second"),("a",b"3"),("b",b"last"),("a",b"four"),("a",b"fifth"),("b",b"\xef\xbb\xbfhi")]:
        hist.capture(project,name,content,"fixture")
        index=hist._index(project)
        retained={key:[(r["version"],r["size"]) for r in f["revisions"]] for key,f in index["files"].items()}
        used={v for revisions in retained.values() for v,size in revisions}
        blobs=hist._directory(project)/"blobs"
        assert {p.name for p in blobs.iterdir()}==used
        assert all(hashlib.sha256(p.read_bytes()).hexdigest()==p.name for p in blobs.iterdir())
        assert source.read_bytes()==b"never touch this"
        states.append(retained)
    for name in ["a","b"]:
        listed=hist.list(project,name)["revisions"]
        for revision in listed:
            content=hist.read(project,name,revision["revisionId"],keep_bom=True)
            assert hashlib.sha256(content["content"].encode()).hexdigest()==content["version"]
        failure(lambda:hist.read(project,name,"no such revision"),"source_unavailable")
    # An exact fixed checkpoint input has the same canonical bytes/digest in
    # both modes, with opaque nested metadata and wide source version intact.
    store=CheckpointStore(root)
    snapshots=[{"capturedDocumentId":"doc:"+name,"source":{"kind":"file","uri":"file:///fixture/"+name},
                "name":name,"content":"😀\r\n"+name,"baseContent":"before","version":2,"sourceVersion":2**100,"codeOrigin":{"z":2**100,"a":name}}
               for name in ["b.py","a.py"]]
    saved=store.create("same-submission",[{"fixture":"request"}],snapshots)
    ref=saved["checkpoint"]
    path=store.root/(ref["checkpointId"]+".json")
    exact=path.read_bytes()
    wanted=source_identity(snapshots[0]["source"])
    assert [d["sourceKey"] for d in store.read(ref,[wanted,wanted])["documents"]]==[wanted]
    failure(lambda:store.read(ref,["missing"]),"source_unavailable")
    failure(lambda:store.create("duplicate",[],[snapshots[0],snapshots[0]]),"invalid_input")
    failure(lambda:store.create("same-submission",[],snapshots),"conflict")
    assert store.create("same-submission",[{"fixture":"request"}],snapshots)==saved
    store.release(ref);assert not path.exists()
    failure(lambda:store.read(ref),"source_unavailable")
    return states,exact

if __name__=="__main__":
    lib=Path(sys.argv[1]).resolve()
    oracle(lib)
    with tempfile.TemporaryDirectory(prefix="talyx-developer-metadata-") as tmp:
        old=mode(Path(tmp)/"old");new=mode(Path(tmp)/"new",lib)
        assert old==new
    native_domain.cache_clear()
    print(json.dumps({"actualOriginalStoreMatched":True,"historyCaptures":len(old[0]),"sharedBlobEvictionExact":True,"checkpointBytesExact":True,"sourceUntouched":True,"abi":3}))
