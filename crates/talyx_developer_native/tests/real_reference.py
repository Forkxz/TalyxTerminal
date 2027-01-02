"""Actual scoped original Developer reference source, catalog, guide, and logs.
Disposable Worker only; no generated module, IDE/debug or external URL opened."""
from __future__ import annotations
import asyncio
import json
from pathlib import Path
import sys
import tempfile
from tests.platform.harness import REPO, running
from real_host import Native

async def exercise(binary,root):
    project=root/"fixture_project";project.mkdir()
    (project/"talyx.module.json").write_text('{"id":"developer","name":"Developer"}',encoding="utf-8")
    async with running(root,official_root=REPO/"modules",only={"developer"},wait=("developer",),data_dir=root/"data",user_dir=root/"user") as host:
        workspace=await host.workspace("Disposable native reference")
        v=Native(binary,host,workspace)
        actual=[]
        async def handoffs():
            for _ in range(35):
                h=v.intent("take_handoff")
                if h is None:return v.state()
                assert h["scope"]==v.scope
                o=h["operation"];kind=o["kind"]
                if kind=="reference_definitions": action,args="platform.modules.definitions",{}
                elif kind=="reference_catalog": action,args="platform.ai.catalog",{"cursor":o["cursor"]}
                elif kind=="reference_guide": action,args="platform.ai.guide",{"module":o["module"],"topic":o.get("topic"),"cursor":o["cursor"]}
                elif kind=="logs":
                    assert o["moduleId"]=="developer"
                    action,args="platform.modules.logs",{"id":o["moduleId"],"tail":300,"maxChars":12000}
                else:raise AssertionError(kind)
                result=await host.call(action,args,workspace=workspace)
                actual.append((action,args,result))
                receipt={"status":"ok","value":result}
                assert not v.intent("complete_handoff",scope={**v.scope,"epoch":0},handoffId=h["id"],outcome=receipt)["accepted"]
                assert v.intent("complete_handoff",scope=v.scope,handoffId=h["id"],outcome=receipt)["accepted"]
                assert not v.intent("complete_handoff",scope=v.scope,handoffId=h["id"],outcome=receipt)["accepted"]
            raise AssertionError("Too many reference handoffs")
        try:
            v.intent("restore");await v.drain()
            v.intent("help");s=await v.drain()
            index=next(i for i,x in enumerate(s["portal"]["help"]) if x["source"]["kind"]=="contribution" and x["source"]["sourceKey"]=="process")
            v.intent("view_help",index=index);s=await v.drain()
            selected=s["portal"]["references"]["active"]
            assert selected["source"]==s["portal"]["help"][index]["source"]
            original=await host.call("developer.documents.read_source",{"source":selected["source"],"full":True},workspace=workspace)
            assert original["content"]==selected["content"] and len(selected["content"])>100
            assert not s["documents"] and v.intent("paint")["shapes"]>20
            v.intent("reference_editor");s=await v.drain()
            assert s["documents"][s["activeDocumentId"]]["snapshot"]["readOnly"]
            v.intent("reference_close")
            v.intent("reference_catalog");await v.drain();s=await handoffs()
            assert s["portal"]["references"]["catalogReady"]
            groups=s["portal"]["references"]["groups"]
            g,i=next((g,i) for g,group in enumerate(groups) for i,x in enumerate(group["items"]) if x["target"]["kind"]=="guide" and x["target"]["module"]=="developer")
            v.intent("reference_item",group=g,index=i);s=await handoffs()
            guide=s["portal"]["references"]["active"]
            assert guide["language"]=="markdown" and guide["source"] is None
            pages=[result["text"] for action,args,result in actual if action=="platform.ai.guide"]
            assert guide["content"]=="".join(pages) and len(guide["content"])>100
            assert v.intent("paint")["shapes"]>20
            v.intent("reference_editor",expect=False)
            v.intent("reference_close")
            v.intent("open_project",directory=str(project));s=await v.drain()
            pid=next(p["projectId"] for p in s["projects"] if p["rootUri"]==project.as_uri())
            v.intent("module_status",id=pid);s=await v.drain()
            assert s["portal"]["status"][pid]["runtime"]["state"]=="ready"
            v.intent("module_operation",id=pid,operation="logs",confirmed=True);s=await handoffs()
            logs=s["portal"]["references"]["logs"]
            assert logs==actual[-1][2] and logs["moduleId"]=="developer" and logs["state"]=="ready"
            assert len(logs["lines"])<=300 and s["portal"]["references"]["showLogs"]
            assert v.intent("paint")["shapes"]>20
            v.intent("logs_refresh");s=await handoffs()
            assert s["portal"]["references"]["logs"]==actual[-1][2]
            print(json.dumps({"sourceViewerExact":True,"viewerDidNotOpenEditor":True,"explicitEditorReadOnly":True,
                              "actualCatalogGroups":len(groups),"guidePages":len(pages),"guideExact":True,
                              "actualLogsRefreshExact":True,"logLineCount":len(logs["lines"]),"foreignAndReplayRejected":True,
                              "platformActions":[a for a,_,_ in actual],"paintShapes":v.intent("paint")["shapes"]}))
        finally:v.close()
if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="native-dev-reference-") as tmp:
        asyncio.run(exercise(str(Path(sys.argv[1]).resolve()),Path(tmp)))
