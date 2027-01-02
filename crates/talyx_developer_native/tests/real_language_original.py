"""Genuine original Quant-owned disposable source, original Host window
private language socket, actual installed basedpyright, native controller.
Only static synthetic text is analyzed; never run source, install packages,
start a notebook, use market data, IDE/debug or external network."""
from __future__ import annotations
import asyncio
import hashlib
import json
from pathlib import Path
import sys
import tempfile
from urllib.parse import urlencode

import httpx
import websockets

from real_host import Native
from tests.platform.harness import real_modules
from tests.platform.test_window import Window

SOURCE = """class Fixture:
    score: int = 7
    def sample(self) -> int:
        return self.score
item = Fixture()
value = item.score
undefined_fixture_name + 1
item.
"""

class OriginalWindowNative(Native):
    def __init__(self, binary, platform, workspace, window, session):
        super().__init__(binary,platform,workspace)
        self.window,self.session=window,session

    async def result(self, request):
        assert request["scope"] == self.scope
        endpoint=request["endpoint"]
        self.requests.append(endpoint)
        if endpoint["kind"]=="action":
            assert endpoint["name"].startswith("developer.")
            value=await self.window.call(endpoint["name"],endpoint["input"],ws=self.workspace)
        else:
            assert endpoint["path"].startswith(("/projects","/documents","/language/resolve"))
            async with httpx.AsyncClient(trust_env=False,timeout=30) as client:
                response=await client.request(endpoint["method"],
                    f"http://127.0.0.1:{self.platform.port}/m/developer{endpoint['path']}",
                    json=endpoint["body"],headers={"x-talyx-session":self.session,"x-talyx-workspace":self.workspace})
                assert response.is_success,response.status_code
                value=response.json()
        return {"status":"ok","value":value}

async def exercise(binary, root):
    async with real_modules(root,"quant","developer") as host:
        workspace=await host.workspace("Disposable original native language")
        base=f"ws://127.0.0.1:{host.port}"
        origin=host.host.config.ui_url.rstrip("/")
        async with websockets.connect(f"{base}/ws/bridge",origin=origin,proxy=None,max_size=None) as bridge:
            window=Window(bridge)
            session=(await window.start())["session"]
            common=await window.call("quant.read_resources",{"part":"common_code"},ws=workspace)
            project=Path(common["rootPath"]).resolve()
            assert project.is_relative_to(root.resolve()) and project.is_dir()
            source=project/"native_language_fixture.py";source.write_text(SOURCE,encoding="utf-8")
            expected=hashlib.sha256(source.read_bytes()).hexdigest()
            v=OriginalWindowNative(binary,host,workspace,window,session)
            try:
                v.intent("restore");await v.drain()
                v.intent("open_project",directory=str(project));state=await v.drain()
                v.intent("open_file",project=state["activeProjectId"],uri=source.as_uri());state=await v.drain()
                document_id=state["activeDocumentId"]
                assert state["documents"][document_id]["text"]==SOURCE
                v.intent("language",id=document_id)
                request=v.request()
                assert request["endpoint"]["path"]=="/language/resolve"
                original=await v.result(request)
                resolved=original["value"]
                assert resolved["session"] and resolved["uri"]==source.as_uri() and resolved["rootUri"]==project.as_uri()
                v.reply(request,original)
                connect=v.intent("language_command")
                ticket=connect["ticket"]
                assert connect["kind"]=="connect" and connect["path"]==f"/language/sessions/{resolved['session']}" and ticket["scope"]==v.scope
                query=urlencode({"talyx-session":session,"talyx-workspace":workspace})
                async with websockets.connect(f"{base}/m/developer{connect['path']}?{query}",proxy=None,origin=origin,max_size=None) as ws:
                    assert v.intent("language_connected",ticket=ticket)["accepted"]
                    async def pump():
                        commands=[]
                        while command:=v.intent("language_command"):
                            assert command["ticket"]==ticket and command["kind"]=="send"
                            commands.append(command["message"].get("method"))
                            await ws.send(json.dumps(command["message"]))
                        return commands
                    assert await pump()==["initialize"]
                    response=json.loads(await asyncio.wait_for(ws.recv(),60))
                    assert not v.intent("language_message",ticket={**ticket,"generation":ticket["generation"]+1},message=response)["accepted"]
                    assert v.intent("language_message",ticket=ticket,message=response)["accepted"]
                    assert await pump()==["initialized","textDocument/didOpen"]
                    observed_diag=[]
                    async def wait_for(predicate):
                        async def wait_loop():
                            while True:
                                msg=json.loads(await ws.recv())
                                accepted=v.intent("language_message",ticket=ticket,message=msg)["accepted"]
                                if msg.get("method")=="textDocument/publishDiagnostics":
                                    observed_diag.append((msg,accepted))
                                if predicate(msg,accepted):return msg
                        return await asyncio.wait_for(wait_loop(),60)
                    diagnostic=await wait_for(lambda msg,accepted:msg.get("method")=="textDocument/publishDiagnostics" and msg["params"]["uri"]==source.as_uri() and any("undefined_fixture_name" in d["message"] for d in msg["params"]["diagnostics"]))
                    version=diagnostic["params"].get("version")
                    if version==1:
                        assert any("undefined_fixture_name" in d["message"] and d["line"]==7 for d in v.state()["language"]["diagnosticDisplay"])
                        diagnostics_status="exact_version_displayed"
                    else:
                        assert not v.state()["language"]["diagnostics"]
                        diagnostics_status="version_missing_or_different_not_claimed_current"
                    # Read-only hover and completion using real analyzer results.
                    v.intent("language_feature",id=document_id,cursor=SOURCE.index("item.score")+len("item.sc"),feature="hover")
                    assert await pump()==["textDocument/hover"]
                    hover=await wait_for(lambda msg,accepted:accepted and "result" in msg and v.state()["language"]["feature"]=="hover")
                    assert "score" in json.dumps(hover["result"])
                    assert any("score" in block["text"] for block in v.state()["language"]["hoverContents"])
                    hover_shapes=v.intent("paint")["shapes"]; assert hover_shapes>0
                    v.intent("language_feature",id=document_id,cursor=len(SOURCE.rstrip("\n")),feature="completion")
                    assert await pump()==["textDocument/completion"]
                    completion=await wait_for(lambda msg,accepted:accepted and "result" in msg and v.state()["language"]["feature"]=="completion")
                    result=completion["result"];items=result["items"] if isinstance(result,dict) else result
                    labels=[item["label"] for item in items]
                    assert "score" in labels and "sample" in labels
                    paint=v.intent("paint")
                    assert paint["shapes"]>0
                    assert hashlib.sha256(source.read_bytes()).hexdigest()==expected
                    assert v.state()["documents"][document_id]["text"]==SOURCE
                    v.intent("language_stop")
                    close=v.intent("language_command")
                    assert close["kind"]=="close" and close["ticket"]==ticket
                    assert not v.intent("language_message",ticket=ticket,message=completion)["accepted"]
                    assert v.intent("language_command") is None
                # Original relay idle lifecycle removes its generated runtime
                # directory after the last window detaches. Inspect only tmp.
                async def cleanup():
                    while True:
                        dirs=[p for p in (root/"data").rglob("language") if p.is_dir()]
                        if dirs and all(not any(p.iterdir()) for p in dirs):return
                        await asyncio.sleep(.1)
                await asyncio.wait_for(cleanup(),15)
                print(json.dumps({"actualOriginalQuantLanguageSupport":True,"originalAuthenticatedWindowPrivateSocket":True,
                                  "genuineBasedpyright":True,"diagnosticsStatus":diagnostics_status,
                                  "diagnosticVersion":version,"hoverReceived":True,"hoverShapes":hover_shapes,"completionLabelsVerified":["score","sample"],
                                  "foreignAndRetiredTicketRejected":True,"nativePaintShapes":paint["shapes"],
                                  "syntheticSourceUnmodified":True,"originalRuntimeCleanup":True,"sourceExecuted":False}))
            finally:v.close()

if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="native-dev-original-language-") as temp:
        asyncio.run(exercise(str(Path(sys.argv[1]).resolve()),Path(temp)))
