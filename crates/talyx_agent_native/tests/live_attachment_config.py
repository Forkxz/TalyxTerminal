"""Real original Host/Worker explicit local user attachment and archive paths.
Only disposable synthetic bytes/archives under fixture root, no model, tools,
provider/network, external file, or actual user data.
"""
from __future__ import annotations
import asyncio,base64,json,os,shutil,sqlite3,sys,tempfile,time,zipfile
from pathlib import Path
ROOT=Path(__file__).resolve().parents[3]
sys.path[:0]=[str(ROOT),str(ROOT/"sdk"),str(ROOT/"modules")]
from live_original_agent import AUDIT,prepare_native_fixture
from tests.platform.harness import prepare,running
from host.instance import HostInstance
import httpx,websockets
MARKER='''
from agent.backend.service import AgentService
previous=AgentService.__init__
def fixture_init(self,*args,**kwargs):
    previous(self,*args,**kwargs)
    core=self.store._native_core
    assert self.changes._native is core
    if core is not None:
        assert core.BUNDLE_ABI==3 and callable(core.attachment_chunk_prepare) and callable(core.config_prune)
        with Path(os.environ["TALYX_AGENT_NATIVE_AUDIT"]).open("a") as f:f.write(f"native_attachment_change_config {os.getpid()}\\n")
AgentService.__init__=fixture_init
'''
async def wait_task(p,task):
    deadline=asyncio.get_running_loop().time()+30
    while True:
        v=p.host.tasks.get(task)
        if v["state"]!="running":return v
        if asyncio.get_running_loop().time()>deadline:raise TimeoutError("Original archive task timed out")
        await asyncio.sleep(.05)
async def main():
    assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT")=="yes"
    out=Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory(prefix="agent-attachment-config-live-") as td:
        root=Path(td);modules=prepare(root/"modules",())
        shutil.copytree(ROOT/"modules/agent",modules/"agent",ignore=shutil.ignore_patterns("__pycache__"))
        native_path=prepare_native_fixture(modules)
        (modules/"sitecustomize.py").write_text(AUDIT+"\n"+MARKER)
        audit=root/"audit.log";os.environ["TALYX_AGENT_NATIVE_AUDIT"]=str(audit)
        store=root/"data/modules/agent";store.mkdir(parents=True)
        (store/"exchange_rates.json").write_text(json.dumps({"date":"synthetic-offline","fetchedAt":time.time(),"perEuro":{"EUR":"1"}}))
        lock=HostInstance(root/"data");lock.acquire({"fixture":"native-local-attachment-config"})
        try:
            async with running(root,official_root=modules,wait=("agent",)) as p:
                ws=await p.workspace("Synthetic attachment workspace");foreign=await p.workspace("Synthetic foreign workspace")
                base=f"http://127.0.0.1:{p.port}";calls=[]
                async with websockets.connect(f"ws://127.0.0.1:{p.port}/ws/bridge",proxy=None,origin=base,max_size=None) as bridge:
                    welcome=json.loads((await bridge.recv()).partition(b"\n")[0]);assert welcome["t"]=="welcome";session=welcome["session"]
                    async with httpx.AsyncClient(base_url=base,trust_env=False,timeout=30) as client:
                        async def route(op,value,w=ws,refused=False):
                            r=await client.post("/m/agent/conversation",headers={"x-talyx-session":session,"x-talyx-workspace":w},json={"operation":op,"value":value})
                            calls.append([op,r.status_code]);assert (not r.is_success)==refused,r.text;return r.json()
                        cid=(await route("create",{}))["id"];other=(await route("create",{},foreign))["id"]
                        payload=b"synthetic only\n"*10000+b"tail"
                        v=await route("upload_start",{"conversationId":cid,"name":"fixture.txt","mime":"text/plain","size":len(payload)})
                        aid=v["id"];args={"conversationId":cid,"attachmentId":aid}
                        refuse=await route("upload_finish",args,refused=True);assert refuse["error"]["code"]=="conflict"
                        wrong=await route("upload_chunk",{**args,"conversationId":other,"offset":0,"data":"YQ=="},foreign,True);assert wrong["error"]["code"]=="target_gone"
                        bad=await route("upload_chunk",{**args,"offset":0,"data":"%%%"},refused=True);assert bad["error"]["code"]=="invalid_input"
                        for offset,chunk in [(0,payload[:128*1024]),(128*1024,payload[128*1024:])]:
                            r=await route("upload_chunk",{**args,"offset":offset,"data":base64.b64encode(chunk).decode()})
                            assert r["received"]==offset+len(chunk)
                        stale=await route("upload_chunk",{**args,"offset":0,"data":"YQ=="},refused=True);assert stale["error"]["code"]=="conflict"
                        complete=await route("upload_finish",args);assert complete["state"]=="complete" and complete["size"]==len(payload)
                        assert await route("upload_finish",args)==complete
                        assert (store/"attachments"/aid).read_bytes()==payload
                        rejected=await route("remove_attachment",{**args,"conversationId":other},foreign,True);assert rejected["error"]["code"]=="target_gone"
                    # Actual original user-only Host config inspect/export task,
                    # explicit local temp destinations (no real user archive).
                    inspected=await p.call("platform.migration.inspect_export",{})
                    assert any(v["id"]=="agent" for v in inspected["modules"]),inspected
                    assert any(v["owner"]=="agent" and v["id"]=="chat_history" for v in inspected["extras"])
                    archives=[]
                    for history in (False,True):
                        target=root/f"archive-{int(history)}.zip"
                        task=await p.call("platform.migration.export",{"outputPath":str(target),"selectedExtras":{"agent":["chat_history"]} if history else {}})
                        done=await wait_task(p,task["taskId"]);assert done["state"]=="completed",done
                        with zipfile.ZipFile(target) as archive:
                            names=archive.namelist();db_name="modules/agent/data/conversations.sqlite"
                            assert db_name in names
                            contains=f"modules/agent/data/attachments/{aid}" in names
                            assert contains==history
                            if history:assert archive.read(f"modules/agent/data/attachments/{aid}")==payload
                            # Extract only the known SQLite member into this
                            # fixture, no arbitrary archive extraction.
                            db=root/f"copy-{int(history)}.sqlite";db.write_bytes(archive.read(db_name))
                            with sqlite3.connect(db) as conn:
                                count=conn.execute("SELECT COUNT(*) FROM attachments WHERE id=?",(aid,)).fetchone()[0]
                            assert count==int(history)
                        archives.append({"history":history,"attachmentPresent":contains,"attachmentRows":count})
                    async with httpx.AsyncClient(base_url=base,trust_env=False,timeout=30) as client:
                        r=await client.post("/m/agent/conversation",headers={"x-talyx-session":session,"x-talyx-workspace":ws},json={"operation":"remove_attachment","value":args})
                        calls.append(["remove_attachment",r.status_code]);assert r.is_success,r.text
                        assert not (store/"attachments"/aid).exists()
                trace=audit.read_text().splitlines();pid=p.process("agent").process.pid
                assert not any(v.startswith("blocked ") for v in trace)
                if native_path:
                    assert f"native_store {pid} {native_path}" in trace and f"native_attachment_change_config {pid}" in trace
                else:assert f"native_attachment_change_config {pid}" not in trace
                proof={"native":bool(native_path),"routes":calls,"archiveChecks":archives,"rawUploadBytes":len(payload),
                       "foreignRefused":True,"staleRefused":True,"completeIdempotent":True,"actualRemoval":True,"audit":trace}
                out.write_text(json.dumps(proof,indent=2));print("PASS actual original Host/Agent Worker two upload chunks, stale/foreign refusal, exact bytes, complete/idempotent and removal, original user-only config inspect + pruned/full archive task; no external action")
        finally:lock.close()
if __name__=="__main__":asyncio.run(main())
