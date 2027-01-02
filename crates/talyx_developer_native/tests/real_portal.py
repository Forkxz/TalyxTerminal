"""Actual original Developer portal/SDK refs/new template/package workflow.
The generated module and package exist only under a disposable Host. No
installation, IDE session, debug, or third-party command is started."""
from __future__ import annotations
import asyncio
import hashlib
import json
from pathlib import Path
import sys
import tempfile
import zipfile
from tests.platform.harness import REPO, running
from real_host import Native

async def exercise(binary,root):
    async with running(root,official_root=REPO/"modules",only={"developer"},wait=("developer",),data_dir=root/"data",user_dir=root/"user") as host:
        workspace=await host.workspace("Disposable native Developer portal")
        v=Native(binary,host,workspace)
        try:
            v.intent("restore")
            await v.drain()
            v.intent("portal")
            s=await v.drain()
            templates=s["portal"]["data"]["templates"]
            backend=next(x for x in templates if x["provider"]=="developer" and x["templateId"]=="backend_module")
            v.intent("help")
            s=await v.drain()
            help_index=next(i for i,x in enumerate(s["portal"]["help"]) if x["source"]["kind"]=="contribution" and x["source"]["sourceKey"]=="process")
            v.intent("open_help",index=help_index)
            s=await v.drain()
            sdk_doc=s["documents"][s["activeDocumentId"]]
            assert sdk_doc["snapshot"]["readOnly"] and len(sdk_doc["text"])>100
            v.intent("edit",id=sdk_doc["snapshot"]["documentId"],text="forbidden",expect=False)
            v.intent("create_module",provider="developer",template="not_a_template",name="Native Fixture",moduleId="native_dev_fixture",confirmed=True,expect=False)
            v.intent("create_module",provider=backend["provider"],template=backend["templateId"],name="Native Fixture",moduleId="native_dev_fixture",confirmed=False,expect=False)
            v.intent("create_module",provider=backend["provider"],template=backend["templateId"],name="Native Fixture",moduleId="native_dev_fixture",author="Fixture",confirmed=True)
            s=await v.drain()
            created=s["portal"]["created"]
            assert created and created["moduleId"]=="native_dev_fixture",s
            project=created["projectId"]
            directory=Path(created["directory"]).resolve()
            assert directory.is_relative_to(root.resolve()) and directory.is_dir()
            manifest=json.loads((directory/"talyx.module.json").read_text(encoding="utf8"))
            assert manifest["manifestVersion"]==5 and manifest["id"]=="native_dev_fixture"
            assert (directory/"public/contract.json").is_file()
            assert (directory/created["openFile"]).is_file()
            doc=s["activeDocumentId"]
            assert s["documents"][doc]["snapshot"]["context"]["projectId"]==project
            status=s["portal"]["status"][project]
            assert status["module"]["id"]=="native_dev_fixture" and status["runtime"] is None
            # An explicitly requested lifecycle handoff is prepared once for
            # original Shell authority, but this fixture never installs/runs it.
            v.intent("module_operation",id=project,operation="use",confirmed=False,expect=False)
            v.intent("module_operation",id=project,operation="use",confirmed=True)
            intent=v.intent("take_handoff")
            assert intent["scope"]==v.scope and intent["operation"]["kind"]=="install"
            assert intent["operation"]["directory"]==str(directory)
            assert v.intent("take_handoff") is None
            lost={"status":"error","error":{"code":"cancelled","message":"test did not authorize launch"}}
            assert not v.intent("complete_handoff",scope={**v.scope,"epoch":0},handoffId=intent["id"],outcome=lost)["accepted"]
            assert v.intent("complete_handoff",scope=v.scope,handoffId=intent["id"],outcome=lost)["accepted"]
            assert not v.intent("complete_handoff",scope=v.scope,handoffId=intent["id"],outcome=lost)["accepted"]
            assert v.intent("take_handoff") is None
            # IDE handoff preserves the original route but is never executed.
            v.intent("module_operation",id=project,operation="open_vs_code",confirmed=True)
            ide=v.intent("take_handoff")
            assert ide["operation"]["kind"]=="ide"
            assert ide["operation"]["route"]["method"]=="POST" and ide["operation"]["route"]["path"].endswith("/vscode")
            assert v.intent("complete_handoff",scope=v.scope,handoffId=ide["id"],outcome=lost)["accepted"]
            v.intent("module_operation",id=project,operation="debug_vs_code",confirmed=True,expect=False)
            # Original package action performs actual contract generation and archive;
            # native dirty guard refuses package before save.
            original=s["documents"][doc]["text"]
            v.intent("edit",id=doc,text=original+"\n# Native fixture only\n")
            v.intent("package_module",id=project,confirmed=True,expect=False)
            v.intent("save_project",id=project)
            s=await v.drain()
            assert "# Native fixture only" in (directory/created["openFile"]).read_text(encoding="utf8")
            v.intent("package_module",id=project,confirmed=True)
            s=await v.drain()
            package=s["portal"]["packaged"]
            assert package and package["moduleId"]=="native_dev_fixture",s
            archive=Path(package["file"]["path"]).resolve()
            assert archive.is_relative_to(directory) and archive.is_file()
            assert hashlib.sha256(archive.read_bytes()).hexdigest()==package["file"]["sha256"]
            with zipfile.ZipFile(archive) as zipped:
                assert f'native_dev_fixture/{created["openFile"]}' in zipped.namelist()
                assert "native_dev_fixture/public/contract.json" in zipped.namelist()
            # Original forget removes the listing only, not the fixture project.
            v.intent("forget_project",id=project,confirmed=False,expect=False)
            v.intent("forget_project",id=project,confirmed=True)
            s=await v.drain()
            assert all(p["projectId"]!=project for p in s["projects"])
            assert directory.exists() and archive.exists()
            print(json.dumps({"actualPortal":{"requests":len(v.requests),"templates":len(templates),"sdkReferenceReadOnly":True,
                                            "generatedModule":created["moduleId"],"archiveVerified":True,"filesCount":package["filesCount"],
                                            "projectRetainedAfterForget":True,"launchNeverExecuted":True,"paintShapes":v.intent("paint")["shapes"]}}))
        finally:
            v.close()

if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="native-dev-portal-") as tmp:
        asyncio.run(exercise(str(Path(sys.argv[1]).resolve()),Path(tmp)))
