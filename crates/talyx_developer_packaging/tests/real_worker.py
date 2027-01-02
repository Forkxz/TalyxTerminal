"""Actual original Host/Developer create+package actions in both modes;
only the genuine Developer process runs, generated fixture not installed."""
from __future__ import annotations
import asyncio
import hashlib
import json
import os
import sys
import tempfile
import zipfile
from pathlib import Path

from tests.platform.harness import REPO,running

PATH="TALYX_DEVELOPER_PACKAGING_NATIVE"
HASH="TALYX_DEVELOPER_PACKAGING_NATIVE_SHA256"
GATE="TALYX_DEVELOPER_PACKAGING_DISPOSABLE"

def mode(lib=None):
    if lib:os.environ[PATH]=str(lib);os.environ[HASH]=hashlib.sha256(lib.read_bytes()).hexdigest();os.environ[GATE]="yes"
    else:
        for key in (PATH,HASH,GATE):os.environ.pop(key,None)

async def run_mode(root,lib=None):
    root.mkdir();mode(lib)
    async with running(root,official_root=REPO/"modules",only={"developer"},wait=("developer",)) as host:
        ws=await host.workspace("Disposable packaging")
        count=0
        async def call(name,value):
            nonlocal count;count+=1
            return await host.call("developer."+name,value,workspace=ws)
        created=await call("projects.create_module",{"name":"Fixture Module","moduleId":"native_package_fixture","templateProvider":"developer","templateId":"backend_module","author":"Fixture"})
        assert any("Native Developer packaging loaded ABI 1" in line for line in host.process("developer").output)==bool(lib)
        folder=Path(created["directory"])
        assert folder.is_relative_to(root)
        manifest=json.loads((folder/"talyx.module.json").read_text())
        assert manifest["id"]=="native_package_fixture" and manifest["manifestVersion"]==5
        assert (folder/"public"/"contract.json").is_file()
        source=folder/created["openFile"]
        doc=await call("documents.open",{"source":{"kind":"file","uri":source.as_uri(),"projectId":created["projectId"]}})
        changed=source.read_text()+"\n# actual native packaging fixture marker\n"
        edited=await call("documents.edit",{"documentId":doc["documentId"],"expectedVersion":doc["version"],"content":changed})
        saved=await call("documents.save",{"documentId":doc["documentId"],"expectedVersion":edited["version"]})
        assert saved["status"]=="saved"
        (folder/".git").mkdir();(folder/".git"/"excluded").write_text("skip")
        (folder/"x.tmp").write_text("skip")
        extra=root/"outside.txt";extra.write_text("external sentinel",encoding="utf8")
        if os.name!="nt":(folder/"external-link").symlink_to(extra)
        result=await call("projects.package_module",{"projectId":created["projectId"]})
        archive=Path(result["file"]["path"])
        assert archive.is_relative_to(folder) and hashlib.sha256(archive.read_bytes()).hexdigest()==result["file"]["sha256"]
        assert archive.stat().st_size==result["file"]["bytes"]
        with zipfile.ZipFile(archive) as zf:
            names=zf.namelist()
            assert zf.testzip() is None and len(names)==result["filesCount"]
            assert "native_package_fixture/"+created["openFile"] in names
            assert zf.read("native_package_fixture/"+created["openFile"]).decode()==changed
            assert not any(x.endswith("external-link") or ".git/" in x or x.endswith("x.tmp") for x in names)
            members={name:hashlib.sha256(zf.read(name)).hexdigest() for name in names}
        assert set(host.host.supervisor.processes)=={"developer"}
        assert not list(folder.parent.glob(".new-*")) and not list(archive.parent.glob(".pkg-*"))
        assert extra.read_text()=="external sentinel"
        return {"calls":count,"moduleId":manifest["id"],"members":members,"warnings":result["warnings"],
                "archiveDigestVerified":True,"fixtureModuleNotLaunched":True,"sourceEditSaved":True}

async def main(root,lib):
    old=await run_mode(root/"original")
    new=await run_mode(root/"native",lib)
    assert old==new,(old,new)
    print(json.dumps({"actualOriginalNativeExact":True,"eachWorker":new,"nativeLoaderVerified":True}))

if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="talyx-developer-real-packaging-") as tmp:
        asyncio.run(main(Path(tmp),Path(sys.argv[1]).resolve()))
