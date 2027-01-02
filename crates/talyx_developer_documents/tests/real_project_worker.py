"""Actual original Developer portal metadata and project/tree state in both
backend modes. The synthetic module folders are never installed or launched:
only the original Developer worker is permitted to run."""
from __future__ import annotations
import asyncio
import hashlib
import json
import os
import sys
import tempfile
from pathlib import Path

from host.module_packages import ModuleSourcesStore,SourceRecord
from talyx_sdk.contract import build
from talyx_sdk.declare import Module
from tests.platform.harness import REPO,running

PATH="TALYX_DEVELOPER_DOCUMENTS_NATIVE"
HASH="TALYX_DEVELOPER_DOCUMENTS_NATIVE_SHA256"

def fixture_module(root,id,name):
    folder=root/id;folder.mkdir(parents=True)
    (folder/"talyx.module.json").write_text(json.dumps({"manifestVersion":5,"id":id,"name":name,
                              "version":"0.1.0","entries":{"backend":"backend.entry"}}),encoding="utf8")
    backend=folder/"backend";backend.mkdir()
    (backend/"__init__.py").write_text("",encoding="utf8")
    (backend/"entry.py").write_text(f"from talyx_sdk.declare import Module\nmodule = Module({id!r})\n",encoding="utf8")
    public=folder/"public";public.mkdir()
    (public/"contract.json").write_text(json.dumps(build(Module(id))),encoding="utf8")
    return folder

async def mode(root,lib=None):
    root.mkdir();data=root/"data";user=root/"user";installed=user/"installed-modules"
    installed.mkdir(parents=True)
    fixture_module(installed,"community_local","External Module")
    opened_module=fixture_module(installed,"community_opened","Registered External")
    source_store=ModuleSourcesStore(data/"platform"/"module-sources.json")
    source_store.set("community_local",SourceRecord(sourceType="local",installedAsset="fixture.zip"))
    source_store.set("community_opened",SourceRecord(sourceType="local",installedAsset="fixture.zip"))
    tree=root/"tree";tree.mkdir()
    for d in ["Z-folder","a-folder"]:(tree/d).mkdir()
    for f in ["a.py","ß.py","ss.py","Σ.py","ς.py","z.py"]:(tree/f).write_text("fixture\n",encoding="utf8")
    gone=root/"gone";gone.mkdir()
    changed=root/"changed";changed.mkdir()
    reference=root/"reference";reference.mkdir()
    ref=reference/"ref.py";ref.write_text("reference\n",encoding="utf8")
    if lib:os.environ[PATH]=str(lib);os.environ[HASH]=hashlib.sha256(lib.read_bytes()).hexdigest()
    else:os.environ.pop(PATH,None);os.environ.pop(HASH,None)
    async with running(root,official_root=REPO/"modules",only={"developer"},wait=("developer",),data_dir=data,user_dir=user) as host:
        assert set(host.host.supervisor.processes)=={"developer"},host.host.supervisor.processes.keys()
        # A local development folder created after Host catalog discovery is
        # not yet an installed module here. Existing Host sources() returns
        # fallback local metadata for all catalogued modules, even no record.
        fixture_module(installed,"local_dev","Local Dev")
        assert any("Native Developer document domain loaded ABI 3" in line for line in host.process("developer").output)==bool(lib)
        ws=await host.workspace("Disposable project portal")
        count=0
        async def call(name,value):
            nonlocal count;count+=1
            return await host.call("developer."+name,value,workspace=ws)
        async def open_project(p,name):return await call("projects.open",{"directory":str(p),"name":name})
        p=await open_project(tree,"Tree")
        await open_project(gone,"Gone")
        await open_project(changed,"Replaced")
        await open_project(opened_module,"Registered External")
        ref_doc=await call("documents.open",{"source":{"kind":"file","uri":ref.as_uri()},"reference":True})
        ref_snapshot=await call("documents.read",{"documentId":ref_doc["documentId"],"full":True})
        assert ref_snapshot["readOnly"]
        order=[e["path"] for e in (await call("projects.read_tree",{"projectId":p["projectId"]}))["entries"]]
        expected=sorted([child.name for child in tree.iterdir()],key=lambda name:(not (tree/name).is_dir(),name.casefold()))
        assert order==expected,order
        gone.rename(root/"gone-original")
        changed.rename(root/"changed-original");changed.mkdir()
        states={p["name"]:p["status"] for p in (await call("projects.list",{}))["projects"]}
        assert states=={"Tree":"available","Gone":"unavailable","Replaced":"replaced","Registered External":"available"},states
        portal=await call("portal.read",{})
        local=[{"name":row["name"],"module":row["moduleId"],"registered":row["projectId"] is not None,"status":row["status"]} for row in portal["projects"]]
        external=[(row["moduleId"],row["sourceType"]) for row in portal["externalModules"]]
        assert "community_local" not in [r["module"] for r in local]
        assert "local_dev" in [r["module"] for r in local]
        assert "community_opened" in [r["module"] for r in local] and external==[("community_local","local")],(local,external)
        assert all(r["name"]!="ref.py" for r in local)
        assert reference.is_dir() and ref.read_text()=="reference\n"
        assert set(host.host.supervisor.processes)=={"developer"}
        return {"calls":count,"treeOrder":order,"statuses":states,"portalLocal":local,"portalExternal":external,
                "referenceReadOnly":True,"fixtureModulesNotLaunched":True}

async def main(root,lib):
    old=await mode(root/"old")
    new=await mode(root/"new",lib)
    assert old==new,(old,new)
    print(json.dumps({"actualOriginalNativeExact":True,"eachWorker":new,"nativeLoaderVerified":True},ensure_ascii=False))

if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="talyx-developer-project-portal-") as temp:
        asyncio.run(main(Path(temp),Path(sys.argv[1]).resolve()))
