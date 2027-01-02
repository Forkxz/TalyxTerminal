"""Genuine original authenticated SDK tasks/runs and native SQLite records.
Disposable echo fixture only; actual source/run capability is the existing
fixed repository fixture, never arbitrary user code or provider.
"""
from __future__ import annotations
import json,os,socket,sqlite3,sys,tempfile,time,threading
from pathlib import Path
from host.app import Host,HostConfig
from host.instance import HostInstance,HostAlreadyRunning
from host.native_host_records import NativeRecords,freeze
from host.secrets import MemorySecrets
from host.server import HostServer,create_app
from tests.platform.harness import prepare
from live_native_host_settings import bridge,call,stop
ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"scripts"))
import native_shell_preview as launcher

def child(profile,fd,selected):
    data=profile/"host-data"
    with socket.socket(fileno=fd) as reserved:
        port=reserved.getsockname()[1];origin=f"http://127.0.0.1:{port}/"
        assert reserved.getsockname()[0]=="127.0.0.1"
        lock=HostInstance(data);lock.acquire({"port":port,"uiUrl":origin})
        store=NativeRecords(profile,lock) if selected else None
        try:
            host=Host(HostConfig(data_dir=data,user_dir=data,official_root=profile/"fixture-modules",
                only={"echo"},port=port,ui_url=origin,secrets_store=MemorySecrets(),signal_port=-1,native_host_records=store))
            server=HostServer(create_app(host),port,origin)
            threading.Thread(target=lambda:(os.read(0,1),setattr(server,"should_exit",True)),daemon=True).start()
            server.run(sockets=[reserved]);return 0 if server.started else 1
        finally:
            if store:store.close()
            lock.close()

def start(profile,selected):
    import subprocess,httpx
    with socket.socket() as reserved:
        reserved.bind(("127.0.0.1",0));port=reserved.getsockname()[1]
        proc=subprocess.Popen([sys.executable,__file__,"child",str(profile),str(reserved.fileno()),str(int(selected))],
          cwd=ROOT,env=launcher.child_environment(profile),pass_fds=(reserved.fileno(),),stdin=subprocess.PIPE,
          stdout=subprocess.PIPE,stderr=subprocess.STDOUT,start_new_session=True)
    deadline=time.monotonic()+60
    with httpx.Client(trust_env=False,timeout=.5) as client:
        while time.monotonic()<deadline:
            if proc.poll() is not None:raise RuntimeError(proc.communicate()[0].decode()[-2500:])
            try:
                if client.get(f"http://127.0.0.1:{port}/api/platform/health").status_code==200:
                    with bridge(port) as ws:
                        rows=call(ws,"platform.modules.list",{})
                        if any(r["id"]=="echo" and r["state"]=="ready" for r in rows):
                            return proc,port
            except (OSError,ValueError,httpx.HTTPError,TimeoutError,AssertionError):pass
            time.sleep(.1)
    launcher.stop(proc);raise RuntimeError("Original echo Host readiness failed")

def await_task(ws,task,desired):
    deadline=time.monotonic()+12
    while time.monotonic()<deadline:
        row=call(ws,"platform.tasks.get",task)
        if row["state"] in desired:return row
        time.sleep(.1)
    raise AssertionError(("Task did not settle",row,desired))

def durable(profile):
    with sqlite3.connect(profile/"host-data/platform/calls/calls.sqlite3") as db:
        return [(i,run,day,bytes(raw)) for i,run,day,raw in db.execute("SELECT id,run,day,record FROM calls ORDER BY rowid")]

def direct_boundaries(profile, artifact):
    import asyncio
    from datetime import datetime, UTC, timedelta
    from host import records
    from host.records import Tasks, Runs, CallLog
    from talyx_sdk.errors import ContractError
    lock=HostInstance(profile/"host-data");lock.acquire({})
    native=NativeRecords(profile,lock)
    try:
        log=CallLog(profile/"host-data/platform/calls",native=native)
        async def go():
            module={"origin":"module","module":"echo","workspaceId":"synthetic"}
            calls=[]
            tasks=Tasks(lambda m,i:calls.append((m,i)),native=native)
            t=tasks.start(module,"echo.count")["taskId"]
            tasks.progress("foreign",t,2);assert tasks.get(t)["progress"] is None
            tasks.progress("echo",t,{"i":1});assert tasks.get(t)["progress"]=={"i":1}
            await tasks.cancel(t);assert calls==[("echo",t)]
            tasks.end("foreign",t,{},None);assert tasks.get(t)["state"]=="running"
            tasks.end("echo",t,{"done":1},None);assert tasks.get(t)["state"]=="completed"
            runs=Runs(lambda:"fixture",log)
            run=runs.start(module,"synthetic",{"note":"native untouched"})
            caller=runs.caller(run["token"]);assert caller["run"]["context"]=={"note":"native untouched"}
            for i in range(3):
                log.begin(caller,"echo.whoami",b"{}",f"direct-{i}")
            for i in reversed(range(3)):
                log.end(f"direct-{i}",None)
            log.end("direct-1",None)
            assert [v["callId"] for v in await runs.calls(module,run["runId"])]==[f"direct-{i}" for i in range(3)]
            assert [v["callId"] for v in await log.lookup(["direct-2","direct-0"])]==["direct-2","direct-0"]
            try:await runs.calls({"module":"foreign"},run["runId"])
            except ContractError:pass
            else:raise AssertionError("Foreign owner read")
            runs.end(module,run["runId"])
            try:runs.caller(run["token"])
            except ContractError:pass
            else:raise AssertionError("Retired run credential accepted")
            old=records.ENDED_SECONDS;records.ENDED_SECONDS=-1
            try:
                tasks.start(module,"echo.count")
                try:tasks.get(t)
                except ContractError:pass
                else:raise AssertionError("Expired task remained")
                runs.start(module,"synthetic",None)
                try:await runs.calls(module,run["runId"])
                except ContractError:pass
                else:raise AssertionError("Expired run remained")
            finally:records.ENDED_SECONDS=old
            await log.written()
            log.sweep(datetime.now(UTC)+timedelta(days=31))
            try:await log.lookup(["direct-0"])
            except ContractError:pass
            else:raise AssertionError("Old native CallLog retention not swept")
        asyncio.run(go())
    finally:
        native.close();lock.close()

def main(out):
    with tempfile.TemporaryDirectory(prefix="talyx-native-market-preview-") as tmp:
        direct=Path(tmp);artifact=freeze(ROOT,direct)
        direct_boundaries(direct,artifact)
    with tempfile.TemporaryDirectory(prefix="talyx-native-market-preview-") as tmp:
        profile=Path(tmp);prepare(profile/"fixture-modules",("echo",));artifact=freeze(ROOT,profile)
        proc,port=start(profile,True)
        pids=[proc.pid]
        try:
            try:
                other=HostInstance(profile/"host-data");other.acquire({})
            except HostAlreadyRunning:pass
            else:raise AssertionError("Second Host acquired original profile")
            with bridge(port) as ws:
                wid=call(ws,"platform.workspace.open",{"name":"Synthetic records","show":False})["workspaceId"]
                t=call(ws,"echo.count",{"seconds":.8},wid)
                row=await_task(ws,t,{"completed"})
                assert row["module"]=="echo" and row["workspaceId"]==wid and row["result"]=={"text":"counted"} and row["progress"]=={"done":7}
                t2=call(ws,"echo.count",{"seconds":20},wid)
                call(ws,"platform.tasks.cancel",t2)
                canceled=await_task(ws,t2,{"cancelled"})
                assert canceled["error"]["code"]=="cancelled"
                t3=call(ws,"echo.count",{"seconds":20},wid)
                old=call(ws,"echo.whoami",{},wid)["pid"]
                call(ws,"platform.modules.reload",{"id":"echo"})
                failed=await_task(ws,t3,{"failed","cancelled"})
                assert failed["error"]["code"] in ("provider_restarted","cancelled"),failed
                deadline=time.monotonic()+20
                while time.monotonic()<deadline:
                    try:
                        fresh=call(ws,"echo.whoami",{},wid)["pid"]
                        if fresh!=old:break
                    except AssertionError:pass
                    time.sleep(.1)
                assert fresh!=old
                result=call(ws,"echo.run_code",{"folder":str(profile)},wid)
                identity=json.loads(result["answer"])
                assert identity["origin"]=="code" and identity["module"]=="echo" and identity["workspaceId"]==wid
                assert identity["run"]=={"id":result["runId"],"context":{"note":"from echo","n":7}}
                assert len(result["calls"])==1 and result["calls"][0]["capability"]=="echo.whoami" and result["calls"][0]["ok"] is True
                record=result["calls"][0]
                recent=call(ws,"platform.ai.calls",{"limit":100})
                assert any(r["callId"]==record["callId"] for r in recent)
                # User cannot mint module run credentials through this route.
                call(ws,"platform.runs.start",{"workspaceId":wid,"context":None},wid,error="permission_denied")
        finally:stop(proc)
        proof=json.loads((profile/"native-host-records-proof.json").read_text())
        assert proof["closed"] and proof["status"]["open"]==0
        assert proof["operations"]["task_start"]>=3 and proof["operations"]["run_start"]>=1 and proof["operations"]["append"]>=1 and proof["operations"]["lookup"]>=1
        baseline=durable(profile)
        raw=next(raw for i,run,day,raw in baseline if i==record["callId"])
        assert json.loads(raw)["caller"]["run"]["id"]==result["runId"]
        # Original default Host consumes the same DB and adds a fresh
        # genuine authenticated code record, then selected native again.
        for selected in (False,True):
            proc,port=start(profile,selected);pids.append(proc.pid)
            try:
                with bridge(port) as ws:
                    w=call(ws,"platform.workspace.open",{"name":"Fresh records","show":False})["workspaceId"]
                    result2=call(ws,"echo.run_code",{"folder":str(profile)},w)
                    assert result2["calls"][0]["ok"] and result2["calls"][0]["callId"]!=record["callId"]
            finally:stop(proc)
            rows=durable(profile)
            assert set(baseline).issubset(set(rows))
            baseline=rows
        out.write_text(json.dumps({"artifact":artifact,"actualHostPids":pids,"actualSDKWorkerRestart":old!=fresh,
          "actualTasksCompletedCancelled":True,"actualRetiredTaskState":failed["state"],"actualRetiredTaskError":failed["error"]["code"],
          "directExactExpiryRevocationForeignAndOrder":True,"originalCodeIdentityAndCalls":True,"originalUnauthorizedRunRefused":True,"defaultAndNativeDBCoexist":True,
          "recordCount":len(baseline),"nativeFirstProof":proof},indent=2))
        print("PASS actual original SDK task progress/completion/cancel/reload, code run caller/CallLog, original default/native restart DB",flush=True)

if __name__=="__main__":
    if sys.argv[1]=="child":raise SystemExit(child(Path(sys.argv[2]),int(sys.argv[3]),bool(int(sys.argv[4]))))
    main(Path(sys.argv[1]))
