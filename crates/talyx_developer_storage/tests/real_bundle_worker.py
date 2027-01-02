"""Genuine original Developer Worker observes all five native bundle backends.

Original authorized AI caller fixture, source/history/recovery and built-in
template/archive actions. No generated module launch or actual language/IDE.
"""
from __future__ import annotations
import asyncio
import hashlib
import json
import os
import sqlite3
import sys
import tempfile
import zipfile
from contextlib import closing
from pathlib import Path

from modules.developer.backend.native_bundle import (
    DOMAINS, MANIFEST_ENV, DIGEST_ENV, GATE_ENV, domain_prefix,
)
from tests.platform.harness import REPO, running
from tests.platform.test_processes import restart

def mode(manifest=None, expected=None):
    for domain in DOMAINS:
        prefix=domain_prefix(domain)
        for key in (prefix,prefix+"_SHA256",prefix.removesuffix("_NATIVE")+"_DISPOSABLE"):
            os.environ.pop(key,None)
    for key in (MANIFEST_ENV,DIGEST_ENV,GATE_ENV):
        os.environ.pop(key,None)
    if manifest:
        os.environ[MANIFEST_ENV]=str(manifest)
        os.environ[DIGEST_ENV]=expected
        os.environ[GATE_ENV]="yes"

def observed(host, manifest, expected):
    output="\n".join(host.process("developer").output)
    labels={"documents":"document domain", "journal":"journal", "packaging":"packaging", "storage":"storage", "language":"language"}
    for domain,(abi,_) in DOMAINS.items():
        assert (f"Native Developer {labels[domain]} loaded ABI {abi}" in output)==bool(manifest),domain
    assert ("Native Developer backend bundle loaded source=" in output)==bool(manifest)
    if manifest:
        value=json.loads(manifest.read_text())
        assert f"source={value['source']['commit']}" in output
        assert f"manifest={expected}" in output
        assert "domains=documents:3,journal:1,packaging:2,storage:7,language:2" in output

async def exercise(root,manifest=None,expected=None):
    root.mkdir();mode(manifest,expected)
    source=root/"project";source.mkdir()
    path=source/"model.py";initial=b"\xef\xbb\xbfcoefficient = 1\r\n";path.write_bytes(initial)
    official=root/"official";official.mkdir()
    (official/"developer").symlink_to(REPO/"modules"/"developer",target_is_directory=True)
    async with running(root,official_root=official,only={"developer"},wait=("developer",)) as host:
        observed(host,manifest,expected)
        ws=await host.workspace("Disposable Developer bundle")
        await host.call("platform.workspace.set_folder",{"workspaceId":ws,"path":str(source)})
        caller={"module":"agent","origin":"module","workspaceId":ws}
        async def ai(name,value):
            return await host.call("platform.ai.call",{"workspaceId":ws,"client":"editor","conversation":"saved","action":name,"input":value},caller=caller)
        opened=(await ai("developer.documents.open",{"source":{"kind":"file","uri":path.as_uri()}}))["result"]
        edited=await ai("developer.documents.edit",{"documentId":opened["documentId"],"expectedVersion":opened["version"],"content":"coefficient = 2\n"})
        saved=await ai("developer.documents.save",{"documentId":opened["documentId"],"expectedVersion":edited["result"]["version"]})
        assert saved["result"]["status"]=="saved" and path.read_bytes()==b"coefficient = 2\n"
        changes=(await ai("platform.changes.list",{"callIds":[edited["callId"],saved["callId"]]}))["result"]
        assert len(changes)==2 and all(c["kind"]=="updated" for c in changes)
        db=list((root/"data").rglob("document-changes.sqlite3"))
        assert len(db)==1
        with closing(sqlite3.connect(f"file:{db[0]}?mode=ro",uri=True)) as connection:
            rows=connection.execute("SELECT operation FROM changes ORDER BY operation").fetchall()
        assert rows==[("edit",),("save",)]
        later=b"coefficient = 3\n";path.write_bytes(later)
        await restart(host,"developer")
        observed(host,manifest,expected)
        await ai("platform.changes.revert",{"callId":saved["callId"],"direction":"undo"})
        assert path.read_bytes()==initial
        await ai("platform.changes.revert",{"callId":saved["callId"],"direction":"redo"})
        assert path.read_bytes()==later
        # Real template + archive through original selected Host contract, no install.
        created=await host.call("developer.projects.create_module",{"name":"Bundle Fixture","moduleId":"native_bundle_fixture",
                            "templateProvider":"developer","templateId":"backend_module","author":"Fixture"},workspace=ws)
        directory=Path(created["directory"])
        assert directory.is_relative_to(root)
        packed=await host.call("developer.projects.package_module",{"projectId":created["projectId"]},workspace=ws)
        archive=Path(packed["file"]["path"])
        assert hashlib.sha256(archive.read_bytes()).hexdigest()==packed["file"]["sha256"]
        with zipfile.ZipFile(archive) as file:
            assert file.testzip() is None
            members={name:hashlib.sha256(file.read(name)).hexdigest() for name in file.namelist()}
        assert len(members)==packed["filesCount"] and set(host.host.supervisor.processes)=={"developer"}
        return {"journalOperations":rows,"readOnlyObserver":True,"undoBOM":True,"redoLaterSource":True,
                "sourceBytes":path.read_bytes().hex(),"templateArchiveMembers":members,"generatedModuleNotLaunched":True}
async def main(root,manifest,expected):
    original=await exercise(root/"original")
    native=await exercise(root/"bundle",manifest,expected)
    assert original==native,(original,native)
    print(json.dumps({"actualOriginalNativeExact":True,"allFiveObservedAtActualWorkerStartup":True,
                      "allFiveObservedAfterActualRestart":True,"originalDefaultOff":True,
                      "languageLoadedButNoExternalLanguageServiceLaunched":True,"eachWorker":native}))
if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="talyx-developer-real-bundle-") as temp:
        asyncio.run(main(Path(temp),Path(sys.argv[1]).resolve(),sys.argv[2]))
