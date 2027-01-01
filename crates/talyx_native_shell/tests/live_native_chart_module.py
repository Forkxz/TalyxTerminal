"""Real isolated Host/official Chart module ownership and read-only operation fence."""
import asyncio
import json
import os
from pathlib import Path
import sys
import tempfile
from urllib.parse import urlencode
from uuid import uuid4
import websockets
from websockets.exceptions import ConnectionClosed, InvalidStatus

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"tests/platform"))
from harness import prepare,running,route,window_state
from talyx_sdk.errors import ContractError

async def wait_for(predicate):
    async with asyncio.timeout(15):
        while not predicate():await asyncio.sleep(.025)

async def closed(sock):
    async with asyncio.timeout(15):
        try:await sock.recv()
        except ConnectionClosed:return
        raise AssertionError("Unexpected module receipt")

async def bridge(p):
    base=f"ws://127.0.0.1:{p.port}"
    sock=await websockets.connect(base+"/ws/bridge",origin=f"http://127.0.0.1:{p.port}")
    return sock,json.loads((await sock.recv()).split(b"\n")[0])

def identity(p,stamp,ws,saved,**extra):
    module=next(m for m in p.host.definitions() if m["id"]=="chart")
    return {"workspaceId":ws,"snapshotId":saved["snapshotId"],"revision":saved["revision"],"bootId":stamp["bootId"],
        "pid":module["pid"],"digest":module["digest"],**extra}

async def claim(p,path,stamp,body):
    sock=await websockets.connect(f"ws://127.0.0.1:{p.port}/ws/{path}",additional_headers={"x-talyx-session":stamp["session"]})
    await sock.send(json.dumps(body))
    try:return sock,json.loads(await sock.recv())
    except ConnectionClosed:
        await sock.close()
        return None

async def heartbeat(sock,receipt):
    sequence=0
    while True:
        sequence+=1
        await sock.send(json.dumps({"op":"check","generation":receipt["generation"],"sequence":sequence}))
        assert json.loads(await sock.recv())=={"generation":receipt["generation"],"sequence":sequence,"writeAuthorized":False}
        await asyncio.sleep(.4)

async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-module-owner-") as directory:
        d=Path(directory)
        official=prepare(d/"modules",("market",))
        (official/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
        async with running(d,official_root=official,wait=("market","chart")) as p:
            host=p.host
            ws=await p.workspace("Native module owner fixture")
            chart=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":"okx:BTC/USDT","timeframe":"1m"}},workspace=ws)
            cid=chart["chartId"]; rev=chart["revision"]
            await route(p,"chart","POST","/charts/save",ws,{"charts":[{"chartId":cid,"revision":rev}]})
            opaque={"panelType":"chart.main","state":{"version":1,"layout":{"charts":[cid],"active":cid},
                    "revisions":{cid:rev},"opaque":[None,{"keep":1}]}}
            state=window_state({"id":"chart","kind":"module:chart","state":opaque})
            saved=await host.workspaces.save({"name":"Native module owner fixture","workspace":state},ws)
            original=await host.workspaces.load(saved["snapshotId"])
            base=f"ws://127.0.0.1:{p.port}"
            sockets=[];beats=[];restart_sockets=[]
            async def present():
                b,s=await bridge(p);sockets.append(b)
                pair=await claim(p,"native-window-owner",s,identity(p,s,ws,saved))
                assert pair is not None
                sockets.append(pair[0]);beats.append(asyncio.create_task(heartbeat(*pair)))
                return b,s,pair
            async def module(s,pair,**extra):
                body=identity(p,s,ws,saved,ownerGeneration=pair[1]["generation"],chartId=cid,chartRevision=rev)
                body.update(extra)
                result=await claim(p,"native-chart-module",s,body)
                if result is not None:sockets.append(result[0])
                return result
            async def op(module,sequence,phase,operation,action="read_chart",**extra):
                sock,receipt=module
                body={"generation":receipt["generation"],"sequence":sequence,"op":phase,"operationId":operation,
                      "action":action,"chartRevision":rev,**extra}
                await sock.send(json.dumps(body))
                actual=json.loads(await sock.recv())
                data=actual.pop("data",None)
                assert actual=={**body,"writeAuthorized":False},actual
                return data
            async def deny(module,phase,sequence,operation,action="read_chart",**extra):
                sock,receipt=module
                body={"generation":receipt["generation"],"sequence":sequence,"op":phase,
                    "operationId":operation,"action":action,"chartRevision":rev,**extra}
                await sock.send(json.dumps(body));await closed(sock)
                await wait_for(lambda:not host.workspaces.native_chart_module_owners)
            try:
                if "--rust" in sys.argv:
                    env=dict(os.environ,TALYX_NATIVE_DISPOSABLE_HOST="yes",TALYX_NATIVE_TEST_HOST=base+"/ws/bridge",
                             TALYX_NATIVE_TEST_ORIGIN=f"http://127.0.0.1:{p.port}")
                    proc=await asyncio.create_subprocess_exec("cargo","test","--locked","--offline","--manifest-path",
                        str(ROOT/"crates/talyx_native_shell/Cargo.toml"),"--test","native_shell","actual_native_chart_module",
                        "--","--ignored","--nocapture",env=env)
                    try:assert await asyncio.wait_for(proc.wait(),180)==0
                    finally:
                        if proc.returncode is None:proc.kill();await proc.wait()
                    await wait_for(lambda:not host.workspaces.native_chart_module_owners and not host.workspaces.native_window_owners)
                b,s,pair=await present()
                assert await module(s,pair,chartRevision=rev+1) is None
                assert await module(s,pair,chartId="wrong") is None
                assert await module(s,pair,pid=1) is None
                assert await module(s,pair,ownerGeneration="0"*32) is None
                other,other_stamp=await bridge(p);sockets.append(other)
                assert await module(other_stamp,pair) is None
                try:
                    await websockets.connect(base+"/m/chart/streams/native-chart-module?talyx-session="+s["session"]+"&talyx-workspace="+ws)
                except InvalidStatus as exc:assert exc.response.status_code==403
                else:raise AssertionError("Generic proxy bypassed module owner")
                # Exercise actual private worker independently: only the trusted
                # Host-side secret permits this test connection. Worker independently
                # fences confirmed reads and refuses every write even without Host map.
                routes=p.process("chart").ready_info["routes"]
                direct=await websockets.connect(f"ws://127.0.0.1:{routes['port']}/streams/native-chart-module",
                    additional_headers={"x-talyx-route-secret":routes["secret"],"x-talyx-workspace":ws,"x-talyx-module":"chart"})
                sockets.append(direct)
                await direct.send(json.dumps({"ownerGeneration":pair[1]["generation"],"chartId":cid,"chartRevision":rev}))
                direct_pair=(direct,json.loads(await direct.recv()))
                assert direct_pair[1]["streamReady"]
                assert await module(s,pair) is None
                direct_id=uuid4().hex
                await op(direct_pair,1,"prepare",direct_id)
                assert (await op(direct_pair,2,"commit",direct_id,confirmed=True))["chartId"]==cid
                direct_id=uuid4().hex
                await op(direct_pair,3,"prepare",direct_id,"write_chart")
                await direct.send(json.dumps({"generation":direct_pair[1]["generation"],"sequence":4,"op":"commit",
                    "operationId":direct_id,"action":"write_chart","chartRevision":rev,"confirmed":True}))
                await closed(direct)
                async with asyncio.timeout(15):
                    while (await p.call("market.subscribers"))["sessions"]:await asyncio.sleep(.05)
                races=await asyncio.gather(module(s,pair),module(s,pair))
                assert sum(x is not None for x in races)==1
                active=next(x for x in races if x is not None)
                assert active[1]["streamReady"] and (await p.call("market.subscribers"))["sessions"]>=1
                assert not host.workspaces.sessions and not host.workspaces.native_chart_previews
                # Actual worker-side independent owner cannot be bypassed.
                routes=p.process("chart").ready_info["routes"]
                direct=await websockets.connect(f"ws://127.0.0.1:{routes['port']}/streams/native-chart-module",
                    additional_headers={"x-talyx-route-secret":routes["secret"],"x-talyx-workspace":ws,"x-talyx-module":"chart"})
                sockets.append(direct)
                await direct.send(json.dumps({"ownerGeneration":pair[1]["generation"],"chartId":cid,"chartRevision":rev}))
                await closed(direct)
                operation=uuid4().hex
                assert await op(active,1,"prepare",operation) is None
                data=await op(active,2,"commit",operation,confirmed=True)
                assert data["chartId"]==cid and data["document"]["id"]==cid and data["revision"]==rev
                write=uuid4().hex
                assert await op(active,3,"prepare",write,"write_chart") is None
                assert await op(active,4,"cancel",write,"write_chart") is None
                await deny(active,"prepare",5,operation) # completed operation id replay
                active=await module(s,pair)
                await deny(active,"prepare",2,uuid4().hex) # skipped sequence
                active=await module(s,pair)
                operation=uuid4().hex;await op(active,1,"prepare",operation)
                await deny(active,"commit",2,uuid4().hex,confirmed=True) # mismatched op id
                active=await module(s,pair)
                operation=uuid4().hex;await op(active,1,"prepare",operation)
                await deny(active,"commit",2,operation,confirmed=False)
                active=await module(s,pair)
                operation=uuid4().hex;await op(active,1,"prepare",operation,"write_chart")
                await deny(active,"commit",2,operation,"write_chart",confirmed=True) # hard write denial
                active=await module(s,pair)
                await deny(active,"prepare",1,uuid4().hex,generation="0"*32)
                active=await module(s,pair);operation=uuid4().hex
                await op(active,1,"prepare",operation)
                # Native module flow does not become latest ordinary Chart window.
                try:await p.call("chart.navigate_chart",{"chartId":cid,"op":"reset_view"},workspace=ws)
                except ContractError as exc:assert exc.code=="ui_required",exc
                else:raise AssertionError("Module preflight hijacked Electron navigation")
                normal_url=base+f"/m/chart/streams/chart/{cid}?"+urlencode({"talyx-session":other_stamp["session"],"talyx-workspace":ws})
                async with websockets.connect(normal_url) as normal:
                    await normal.recv();await closed(active[0])
                    nav=asyncio.create_task(p.call("chart.navigate_chart",{"chartId":cid,"op":"reset_view"},workspace=ws))
                    async with asyncio.timeout(10):
                        while True:
                            item=json.loads(await normal.recv())
                            if item.get("type")=="navigate":
                                await route(p,"chart","POST","/panel/ack",ws,{"requestId":item["requestId"],"ok":True,"result":{"autoScale":True}})
                                break
                    assert (await nav)["chartId"]==cid
                await wait_for(lambda:not host.workspaces.chart_window_streams and not host.workspaces.native_chart_module_owners)
                b2,s2,pair2=await present()
                active=await module(s2,pair2);old_pid=identity(p,s2,ws,saved)["pid"]
                p.process("chart").job.terminate();await closed(active[0])
                await wait_for(lambda:p.process("chart").state=="ready" and p.process("chart").endpoint.pid!=old_pid)
                assert await module(s2,pair2) is None
                b3,s3,pair3=await present();active=await module(s3,pair3)
                operation=uuid4().hex;await op(active,1,"prepare",operation)
                # Ordinary Chart mutation wins and invalidates independent worker stream before DB write.
                edited=await p.call("chart.write_chart",{"operation":{"op":"edit","chartId":cid,"baseRevision":rev,
                    "changes":[{"kind":"drawing","tool":"hline","points":[{"time":"2026-12-31T00:00:00Z","price":117.0}]}]}},workspace=ws)
                assert edited["revision"]>rev
                await closed(active[0])
                await wait_for(lambda:not host.workspaces.native_chart_module_owners)
                assert await module(s3,pair3) is None # saved chart revision stale
                assert await host.workspaces.load(saved["snapshotId"])==original
                # Original close restores the saved chart, then real reopen.
                await p.call("platform.workspace.close",{"workspaceId":ws})
                await p.call("platform.workspace.open",{"snapshotId":saved["snapshotId"],"show":False})
                b4,s4,pair4=await present()
                restart_module=await module(s4,pair4)
                assert restart_module is not None
                restart_sockets=[b4,pair4[0],restart_module[0]]
                assert (await p.call("market.subscribers"))["sessions"]>=1
                old_boot=s4["bootId"];old_owner=pair4[1]["generation"]
                print("Verified real worker stream, exact scope/epoch/revision, native module race and independent worker refusal, read commit, write preflight/cancel/denial, replay/mismatch/unconfirmed denial, ordinary routing and DB change, worker restart.",flush=True)
            finally:
                for beat in beats:beat.cancel()
                await asyncio.gather(*beats,return_exceptions=True)
                await asyncio.gather(*(sock.close() for sock in sockets if sock not in restart_sockets),return_exceptions=True)
        await closed(restart_module[0])
        await asyncio.gather(*(sock.close() for sock in restart_sockets),return_exceptions=True)
        # Genuine Host restart against the same disposable persisted profile, no fake boot.
        async with running(d,official_root=official,wait=("market","chart")) as p:
            b,s=await bridge(p)
            try:
                assert s["bootId"]!=old_boot
                assert not p.host.workspaces.native_chart_module_owners
                assert await p.host.workspaces.load(saved["snapshotId"])==original
                # Old presentation is not carried across Host restart.
                assert await claim(p,"native-chart-module",s,identity(p,s,ws,saved,
                    bootId=old_boot,ownerGeneration=old_owner,chartId=cid,chartRevision=rev)) is None
                new_owner=await claim(p,"native-window-owner",s,identity(p,s,ws,saved))
                assert new_owner is not None and new_owner[1]["generation"]!=old_owner
                beat=asyncio.create_task(heartbeat(*new_owner))
                try:
                    fresh=await claim(p,"native-chart-module",s,identity(p,s,ws,saved,
                        ownerGeneration=new_owner[1]["generation"],chartId=cid,chartRevision=rev))
                    assert fresh is not None and fresh[1]["streamReady"]
                    await fresh[0].close()
                finally:
                    beat.cancel();await asyncio.gather(beat,return_exceptions=True);await new_owner[0].close()
                print("Verified actual Host shutdown with live module, changed boot on restart, stale owner rejection and fresh re-admission; persisted opaque snapshot unchanged.",flush=True)
            finally:await b.close()

if __name__=="__main__":asyncio.run(main())
