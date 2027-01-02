"""Original dual-lock multi-file transaction on actual disposable files.
Compare real filesystem bytes and buffer/event effects after partial failures."""
from __future__ import annotations
import asyncio
import hashlib
import json
import os
import sys
import tempfile
from pathlib import Path
from unittest.mock import patch

from talyx_sdk import ContractError
from modules.developer.backend.native_storage import native_storage
from modules.developer.backend.documents import service as document_module
from modules.developer.backend.documents.service import DocumentService
from modules.developer.backend.projects.service import ProjectService

PATH="TALYX_DEVELOPER_STORAGE_NATIVE"
HASH="TALYX_DEVELOPER_STORAGE_NATIVE_SHA256"
GATE="TALYX_DEVELOPER_STORAGE_DISPOSABLE"

def mode(lib=None):
    if lib:
        os.environ[PATH]=str(lib);os.environ[HASH]=hashlib.sha256(lib.read_bytes()).hexdigest();os.environ[GATE]="yes"
    else:
        for key in (PATH,HASH,GATE):os.environ.pop(key,None)
    native_storage.cache_clear()

class Developer:
    def __init__(self):self.events=[]
    def publish(self,event,payload):self.events.append((event,payload))

async def fixture(root):
    root.mkdir();project=root/"project";project.mkdir()
    paths=[project/name for name in ("a.py","b.py","new.py","fail.py")]
    original=[b"\xef\xbb\xbfa\r\n",b"b\n",None,b"fail\n"]
    for path,content in zip(paths,original):
        if content is not None:path.write_bytes(content)
    svc=ProjectService(root/"state");p=svc.open(str(project))
    dev=Developer();docs=DocumentService(dev,svc,root/"state")
    opened=[await docs.open({"source":{"kind":"file","uri":path.as_uri()}}) for path in paths]
    edits=[{"documentId":record["documentId"],"expectedVersion":record["version"],"expectedSourceVersion":record["sourceVersion"],"content":content}
           for record,content in zip(opened,["new-a\n",None,"\ufeffcreated\r\n","new-fail\n"])]
    baseline=len(dev.events)
    return docs,dev,paths,original,opened,edits,baseline,p["projectId"]

def current(paths):return [path.read_bytes() if path.exists() else None for path in paths]
def snapshot(docs,opened):
    return [{key:docs.snapshot(docs.record(item["documentId"]))[key] for key in ("content","baseContent","version","sourceVersion","dirty","conflict","externalState")} for item in opened]

async def cases(root,lib=None):
    mode(lib)
    root.mkdir()
    observations=[]
    docs,dev,paths,original,opened,edits,baseline,pid=await fixture(root/"success")
    applied=await docs.replace_files(edits[:3],None)
    assert len(applied)==3 and current(paths)==[b"new-a\n",None,b"\xef\xbb\xbfcreated\r\n",b"fail\n"]
    assert len(dev.events)-baseline==3 and all(event[1]["kind"]=="saved" for event in dev.events[baseline:])
    observations.append((current(paths),snapshot(docs,opened)))
    docs,dev,paths,original,opened,edits,baseline,pid=await fixture(root/"admission")
    initial=snapshot(docs,opened)
    edits[3]["expectedSourceVersion"]="incorrect"
    try:await docs.replace_files(edits,None)
    except ContractError as e:assert e.code=="conflict"
    else:raise AssertionError("Stale admission accepted")
    assert current(paths)==original and snapshot(docs,opened)==initial and len(dev.events)==baseline
    # Earlier edit, deletion, and creation are all rolled back if final save
    # fails. No buffer/event publish until all writes commit.
    docs,dev,paths,original,opened,edits,baseline,pid=await fixture(root/"rollback")
    initial=snapshot(docs,opened);write=docs.projects.write
    def fail_last(project,relative,content,expected):
        if relative=="fail.py":raise OSError("fixture final write failure")
        return write(project,relative,content,expected)
    with patch.object(docs.projects,"write",fail_last):
        try:await docs.replace_files(edits,None)
        except OSError as e:assert str(e)=="fixture final write failure"
        else:raise AssertionError("Final write failure swallowed")
    assert current(paths)==original and snapshot(docs,opened)==initial and len(dev.events)==baseline
    observations.append((current(paths),snapshot(docs,opened)))
    # First file was changed again by an external actor; preserve that
    # content but still restore deleted file and remove newly created file.
    docs,dev,paths,original,opened,edits,baseline,pid=await fixture(root/"external-mismatch")
    initial=snapshot(docs,opened);write=docs.projects.write
    def external_last(project,relative,content,expected):
        if relative=="fail.py":
            paths[0].write_bytes(b"external after our write")
            raise OSError("fixture final write failure")
        return write(project,relative,content,expected)
    with patch.object(docs.projects,"write",external_last):
        try:await docs.replace_files(edits,None)
        except ContractError as e:
            assert e.code=="conflict" and e.details["files"]==[str(paths[0].resolve())]
        else:raise AssertionError("Rollback digest mismatch swallowed")
    expected=[b"external after our write",original[1],None,original[3]]
    assert current(paths)==expected and snapshot(docs,opened)==initial and len(dev.events)==baseline
    observations.append((current(paths),snapshot(docs,opened)))
    # Original rollback I/O error for first file must not stop other rollbacks.
    docs,dev,paths,original,opened,edits,baseline,pid=await fixture(root/"rollback-io")
    initial=snapshot(docs,opened);write=docs.projects.write
    atomic=document_module.write_atomic
    def fail_one_restore(path,data):
        if path==paths[0].resolve():raise OSError("fixture rollback IO failure")
        return atomic(path,data)
    with patch.object(docs.projects,"write",fail_last),patch.object(document_module,"write_atomic",fail_one_restore):
        try:await docs.replace_files(edits,None)
        except ContractError as e:
            assert e.code=="conflict" and e.details["files"]==[str(paths[0].resolve())]
        else:raise AssertionError("Rollback IO failure swallowed")
    assert current(paths)==[b"new-a\n",original[1],None,original[3]]
    assert snapshot(docs,opened)==initial and len(dev.events)==baseline
    observations.append((current(paths),snapshot(docs,opened)))
    # The deletion target changes outside the batch after admission; reject
    # its unlink and roll back an earlier committed replacement.
    docs,dev,paths,original,opened,edits,baseline,pid=await fixture(root/"delete-race")
    initial=snapshot(docs,opened);write=docs.projects.write
    def external_before_delete(project,relative,content,expected):
        result=write(project,relative,content,expected)
        if relative=="a.py":paths[1].write_bytes(b"external delete target")
        return result
    with patch.object(docs.projects,"write",external_before_delete):
        try:await docs.replace_files(edits,None)
        except ContractError as e:assert e.code=="conflict"
        else:raise AssertionError("Changed deletion target was removed")
    assert current(paths)==[original[0],b"external delete target",None,original[3]]
    assert snapshot(docs,opened)==initial and len(dev.events)==baseline
    observations.append((current(paths),snapshot(docs,opened)))
    # Real file-history restore uses exact BOM bytes, original CAS, and
    # asynchronous post-write refresh only after success.
    docs,dev,paths,original,opened,edits,baseline,pid=await fixture(root/"history")
    svc=docs.projects;old=svc.read(pid,"a.py")
    assert svc.write(pid,"a.py","updated\n",old["version"])["status"]=="saved"
    listed=svc.file_history(pid,"a.py")["revisions"]
    revision=listed[-1]["revisionId"]
    calls=[]
    async def after(path):calls.append(path)
    svc.after_write=after
    stale=await svc.restore_revision(pid,"a.py",revision,"incorrect")
    assert stale["status"]=="conflict" and not calls and paths[0].read_bytes()==b"updated\n"
    restored=await svc.restore_revision(pid,"a.py",revision,hashlib.sha256(b"updated\n").hexdigest())
    assert restored["status"]=="saved" and calls==[paths[0].resolve()] and paths[0].read_bytes()==original[0]
    observations.append((stale,restored,current(paths)))
    return observations

async def main(root,lib):
    old=await cases(root/"old");native=await cases(root/"native",lib)
    assert old==native,(old,native)
    mode()
    print(json.dumps({"originalNativeExact":True,"actualSuccessfulEditDeleteCreate":True,"staleAdmissionNoWrites":True,
                      "actualLateFailureAllEarlierChangesRolledBack":True,"externalRollbackMismatchPreservedOtherRestored":True,
                      "rollbackIOFailureOtherRestored":True,"deletionRacePreserved":True,"noPartialBufferPublish":True,
                      "historyRestoreBOMCASAndCallbackExact":True}))

if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="talyx-developer-batch-") as tmp:
        asyncio.run(main(Path(tmp),Path(sys.argv[1]).resolve()))
