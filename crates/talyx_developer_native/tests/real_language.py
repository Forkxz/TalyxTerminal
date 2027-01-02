"""Original Developer language resolution when no support provides an interpreter.
The Rust language protocol is separately tested with scoped deterministic frames."""
from __future__ import annotations
import asyncio, json, tempfile, sys
from pathlib import Path
from real_host import Native
from tests.platform.harness import running, REPO
from tests.unit.test_developer_language import FAKE_SERVER, Documents, Supports, research, Socket, until
from modules.developer.backend.language.service import LanguageService, server_environment
from modules.developer.backend.language.server import Connection

async def protocol_fixture(v, root, source, state):
    # The existing repository language-server fixture runs against the actual
    # original LanguageService/LanguageServer relay, not a mocked Rust result.
    # Deliberately NOT the real basedpyright server or a production WebSocket.
    script=root/"fake_language_fixture.py";script.write_text(FAKE_SERVER,encoding="utf8")
    log=root/"fake_language.log"
    document_id=state["activeDocumentId"]
    doc=state["documents"][document_id]["snapshot"]
    docs, supports=Documents(root),Supports()
    docs.records[document_id]=doc
    supports.answers[document_id]=research(sys.executable)
    service=LanguageService(docs,supports,root/"language",command=lambda:[sys.executable,"-B",str(script),str(log)],idle=0.2)
    try:
        v.intent("language",id=document_id)
        request=v.request()
        assert request["endpoint"]["path"]=="/language/resolve"
        result=await service.resolve(document_id)
        v.reply(request,{"status":"ok","value":result})
        connect=v.intent("language_command")
        ticket=connect["ticket"]
        assert connect["path"]==f"/language/sessions/{result['session']}"
        server=service.servers[result["session"]]
        sock=Socket();connection=Connection(sock)
        await server.start();await server.attach(connection)
        assert v.intent("language_connected",ticket=ticket)["accepted"]
        async def pump():
            count=0
            while command:=v.intent("language_command"):
                assert command["ticket"]==ticket
                assert command["kind"]=="send"
                await server.from_client(connection, command["message"])
                count+=1
            return count
        assert await pump()==1
        await until(lambda: bool(sock.received))
        response=sock.received.pop(0)
        assert v.intent("language_message",ticket=ticket,message=response)["accepted"]
        assert await pump()==2
        await until(lambda: any(m.get("method")=="textDocument/publishDiagnostics" for m in sock.received))
        # Existing fixture's versionless diagnostics are deliberately not
        # displayed as exact-current results; original real versions are tested in Rust.
        for response in sock.received:
            assert not v.intent("language_message",ticket=ticket,message=response)["accepted"]
        sock.received.clear()
        v.intent("language_feature",id=document_id,cursor=1,feature="completion")
        assert await pump()==1
        await until(lambda: any("result" in m for m in sock.received))
        for response in sock.received:
            if "result" in response:
                assert v.intent("language_message",ticket=ticket,message=response)["accepted"]
        assert v.state()["language"]["result"]["items"][0]["label"]=="data"
        assert v.intent("paint")["shapes"]>0
        v.intent("language_apply",id=document_id,index=0,confirmed=False,expect=False)
        v.intent("language_apply",id=document_id,index=0,confirmed=True)
        edited=await v.drain()
        assert edited["documents"][document_id]["text"]=="data = 1\n"
        assert await pump()==1
        v.intent("save",id=document_id);await v.drain()
        assert source.read_text()=="data = 1\n"
        v.intent("language_stop")
        assert v.intent("language_command")["kind"]=="close"
        await server.detach(connection)
        await until(lambda: server.process is None or server.process.returncode is not None)
        print(json.dumps({"originalLanguageRelay":True,"existingFixtureServer":True,"nativeCompletionReceived":True,"actualOriginalEditAndSave":True,"versionlessDiagnosticNotClaimedCurrent":True,"processCleaned":True,"basedpyright":False}))
    finally:
        await service.close()


async def run(binary,root):
    folder=root/"synthetic";folder.mkdir()
    source=folder/"a.py";source.write_text("x = 1\n",encoding="utf8")
    async with running(root, official_root=REPO/"modules", only={"developer"}, wait=("developer",)) as host:
        workspace=await host.workspace("Disposable language fixture")
        v=Native(binary,host,workspace)
        try:
            v.intent("restore");await v.drain()
            v.intent("open_project",directory=str(folder));s=await v.drain()
            v.intent("open_file",project=s["activeProjectId"],uri=source.as_uri());s=await v.drain()
            v.intent("language",id=s["activeDocumentId"]);s=await v.drain()
            assert s["language"]["status"]=="unavailable",s
            assert v.intent("language_command") is None
            print(json.dumps({"actualOriginalLanguageResolve":True,"noLanguageSupport":True,"socketNotCreated":True,"actualRequests":len(v.requests)}))
            await protocol_fixture(v,root,source,s)
        finally:v.close()

if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="talyx-native-language-") as temp:
        asyncio.run(run(str(Path(sys.argv[1]).resolve()),Path(temp)))
