"""Actual original ProjectService and CheckpointStore synthetic failure parity.
No real user paths. Native mode uses the same locks and portable primitives."""
from __future__ import annotations
import hashlib
import json
import os
import sys
import tempfile
from pathlib import Path
from unittest.mock import patch

from talyx_sdk import ContractError
from modules.developer.backend.native_storage import native_storage
from modules.developer.backend.projects import service as projects_module
from modules.developer.backend.projects.service import ProjectService
from modules.developer.backend.documents import checkpoints as checkpoint_module
from modules.developer.backend.documents.checkpoints import CheckpointStore

PATH="TALYX_DEVELOPER_STORAGE_NATIVE"
HASH="TALYX_DEVELOPER_STORAGE_NATIVE_SHA256"
GATE="TALYX_DEVELOPER_STORAGE_DISPOSABLE"

def mode(lib=None):
    if lib:
        os.environ[PATH]=str(lib);os.environ[HASH]=hashlib.sha256(lib.read_bytes()).hexdigest();os.environ[GATE]="yes"
    else:
        for key in (PATH,HASH,GATE):os.environ.pop(key,None)
    native_storage.cache_clear()

def digest(data):return hashlib.sha256(data).hexdigest()
def refusal(fn,code):
    try:fn()
    except ContractError as e:
        assert e.code==code,(e.code,code)
        return e.code
    else:raise AssertionError(f"Expected {code}")

def fixture(root,lib=None):
    mode(lib);assert bool(native_storage())==bool(lib)
    root.mkdir();project=root/"project";project.mkdir()
    source=project/"a.py";source.write_bytes(b"\xef\xbb\xbfalpha\r\n")
    other=root/"outside.txt";other.write_text("outside sentinel",encoding="utf8")
    svc=ProjectService(root/"data");p=svc.open(str(project));id=p["projectId"]
    steps=[]
    before=svc.read(id,"a.py")
    saved=svc.write(id,"a.py","新😀\r\n",before["version"])
    assert saved["version"]==digest(source.read_bytes()) and saved["status"]=="saved"
    steps.append((saved,source.read_bytes().hex()))
    stale=svc.write(id,"a.py","stale",before["version"])
    assert stale["status"]=="conflict" and source.read_bytes()=="新😀\r\n".encode()
    steps.append(stale)
    missing=svc.write(id,"nested/new.py","first\r\n",None)
    assert missing["status"]=="saved" and (project/"nested/new.py").read_bytes()==b"first\r\n"
    steps.append(missing)
    steps.append(refusal(lambda:svc.write(id,"nested","invalid",None),"invalid_input"))
    steps.append(refusal(lambda:svc.write(id,"../outside.txt","invalid",None),"invalid_input"))
    ref=svc._reference(other)
    steps.append(refusal(lambda:svc.write(ref["projectId"],other.name,"invalid",digest(other.read_bytes())),"permission_denied"))
    assert other.read_text()=="outside sentinel"
    # Actual new file appears while original authorized parent mkdir completes.
    old_mkdir=Path.mkdir
    race_parent=project/"appearing"
    def mkdir(target,*args,**kwargs):
        result=old_mkdir(target,*args,**kwargs)
        if target==race_parent:(race_parent/"new.py").write_bytes(b"appeared")
        return result
    with patch.object(Path,"mkdir",mkdir):
        race=svc.write(id,"appearing/new.py","never overwrite",None)
    assert race["status"]=="conflict" and (race_parent/"new.py").read_bytes()==b"appeared"
    steps.append(race)
    # Actual external disk edit after the original temporary write, before
    # final digest/path comparison. Use same primitive hook in both modes.
    old_open=Path.open
    def intercept(path,*args,**kwargs):
        stream=old_open(path,*args,**kwargs)
        if path.parent==project and path.name.startswith(".a.py.") and path.suffix==".tmp":
            class Writer:
                def __enter__(self):stream.__enter__();return self
                def __exit__(self,*exc):return stream.__exit__(*exc)
                def write(self,data):
                    result=stream.write(data)
                    source.write_bytes(b"external after temp")
                    return result
            return Writer()
        return stream
    with patch.object(Path,"open",intercept):
        conflict=svc.write(id,"a.py","never replace current",digest(source.read_bytes()))
    assert conflict["status"]=="conflict" and source.read_bytes()==b"external after temp"
    assert not list(project.glob(".a.py.*.tmp"))
    steps.append(conflict)
    # Original platform atomic replace failure leaves source and removes temp.
    with patch.object(projects_module,"replace_atomic",side_effect=OSError("fixture atomic refusal")):
        try:svc.write(id,"a.py","uncommitted",digest(source.read_bytes()))
        except OSError as e:assert str(e)=="fixture atomic refusal"
        else:raise AssertionError("Atomic failure swallowed")
    assert source.read_bytes()==b"external after temp" and not list(project.glob(".a.py.*.tmp"))
    # Actual partial temporary write failure must never modify the source.
    def failed_open(path,*args,**kwargs):
        stream=old_open(path,*args,**kwargs)
        if path.parent==project and path.name.startswith(".a.py.") and path.suffix==".tmp":
            class PartialWriter:
                def __enter__(self):stream.__enter__();return self
                def __exit__(self,*exc):return stream.__exit__(*exc)
                def write(self,data):
                    stream.write(data[:2]);stream.flush()
                    raise OSError("fixture partial temporary write")
            return PartialWriter()
        return stream
    with patch.object(Path,"open",failed_open):
        try:svc.write(id,"a.py","partial write",digest(source.read_bytes()))
        except OSError as e:assert str(e)=="fixture partial temporary write"
        else:raise AssertionError("Partial write failure swallowed")
    assert source.read_bytes()==b"external after temp" and not list(project.glob(".a.py.*.tmp"))
    # Original history error is reported but does not block the successful
    # original replacement. Verify exact result field and saved bytes.
    with patch.object(svc.history,"capture",side_effect=OSError("fixture history withheld")):
        warning=svc.write(id,"a.py","history warning\n",digest(source.read_bytes()))
    assert warning["status"]=="saved" and warning.get("historyWarning")
    assert source.read_bytes()==b"history warning\n";steps.append(warning)
    # Actual original project root identity replaced; original guard remains.
    project.rename(root/"old-project");project.mkdir()
    (project/"a.py").write_text("replacement",encoding="utf8")
    steps.append(refusal(lambda:svc.write(id,"a.py","never overwrite",digest(b"replacement")),"source_replaced"))
    assert (project/"a.py").read_text()=="replacement"
    cp=CheckpointStore(root/"data")
    snapshot={"capturedDocumentId":"doc:fixed","source":{"kind":"file","uri":"file:///fixture/a.py"},
              "name":"a.py","content":"😀\r\n","baseContent":"saved","version":2,"sourceVersion":2**100}
    first=cp.create("fixed-submission",[{"fixture":True}],[snapshot])
    record_path=cp.root/(first["checkpoint"]["checkpointId"]+".json")
    exact=record_path.read_bytes()
    assert cp.create("fixed-submission",[{"fixture":True}],[snapshot])==first and record_path.read_bytes()==exact
    steps.append(refusal(lambda:cp.create("fixed-submission",[],[snapshot]),"conflict"))
    with patch.object(checkpoint_module,"atomic_json",side_effect=OSError("fixture checkpoint atomic refusal")):
        steps.append(refusal(lambda:cp.create("failed-submission",[],[snapshot]),"checkpoint_failed"))
    assert not (cp.root/(cp.key("failed-submission")+".json")).exists()
    assert record_path.read_bytes()==exact and cp.read(first["checkpoint"])["documents"][0]["content"]=="😀\r\n"
    # Retain original immutable data on a wrong reference.
    steps.append(refusal(lambda:cp.read({**first["checkpoint"],"digest":"0"*64}),"checkpoint_damaged"))
    assert record_path.read_bytes()==exact
    assert other.read_text()=="outside sentinel"
    return steps,exact

if __name__=="__main__":
    lib=Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory(prefix="talyx-developer-source-storage-") as tmp:
        root=Path(tmp);old=fixture(root/"old");new=fixture(root/"native",lib)
        assert old==new,(old,new)
        preserved=root/"old"/"project"/"a.py"
        before=preserved.read_bytes()
        mode()
        svc=ProjectService(root/"bad-data");project=svc.open(str(preserved.parent))
        mode(lib);os.environ[HASH]="0"*64;native_storage.cache_clear()
        absent=root/"forbidden-create"
        try:svc.open(str(absent),create=True)
        except RuntimeError:pass
        else:raise AssertionError("Wrong registration artifact accepted")
        assert not absent.exists()
        try:svc.write(project["projectId"],"a.py","must not write",digest(before))
        except RuntimeError:pass
        else:raise AssertionError("Wrong artifact accepted")
        assert preserved.read_bytes()==before
        mode(lib);os.environ.pop(GATE);native_storage.cache_clear()
        store=CheckpointStore(root/"bad-checkpoint")
        try:store.create("bad",[],[])
        except RuntimeError:pass
        else:raise AssertionError("Missing gate accepted")
        assert not store.root.exists()
    mode()
    print(json.dumps({"originalNativeSourceResultsExact":True,"sourceCASBeforeAndAfterTempExact":True,"actualAppearingFileConflict":True,
                      "atomicFailureSourceIntactAndTempRemoved":True,"partialTempFailureSourceIntact":True,"originalPathAndRootIdentityGuards":True,"readOnlyRefusal":True,
                      "historyWarningExact":True,"checkpointBytesAndDigestExact":True,"immutableRetryAndFailureExact":True,
                      "wrongArtifactAndFixtureGateRefusedBeforeWrite":True}))
