"""Actual isolated Host and official Chart process; native candidate reservation only."""
import asyncio
import json
import os
from pathlib import Path
import sys
import tempfile
import websockets
from websockets.exceptions import ConnectionClosed, InvalidStatus

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"tests/platform"))
from harness import prepare, running, route, window_state


async def wait_for(predicate):
    async with asyncio.timeout(15):
        while not predicate(): await asyncio.sleep(.02)


async def closed(sock):
    async with asyncio.timeout(10):
        try: await sock.recv()
        except ConnectionClosed: return
        raise AssertionError("Unexpected reservation message")


async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-writer-") as directory:
        d=Path(directory)
        official=prepare(d/"modules",("market",))
        (official/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
        async with running(d,official_root=official,wait=("market","chart")) as p:
            host=p.host
            ws=await p.workspace("Native writer fixture")
            chart=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":"okx:BTC/USDT","timeframe":"1m"}},workspace=ws)
            cid=chart["chartId"]
            manifest=[{"chartId":cid,"revision":chart["revision"]}]
            await route(p,"chart","POST","/charts/save",ws,{"charts":manifest})
            opaque={"panelType":"chart.main","state":{"version":1,"layout":{"charts":[cid],"active":cid},
                    "revisions":{cid:chart["revision"]},"opaque":[None,{"keep":1}]}}
            state=window_state({"id":"chart","kind":"module:chart","state":opaque})
            saved=await host.workspaces.save({"name":"Native writer fixture","workspace":state},ws)
            original=await host.workspaces.load(saved["snapshotId"])
            base=f"ws://127.0.0.1:{p.port}"
            origin=f"http://127.0.0.1:{p.port}"
            sockets=[]
            async def bridge():
                sock=await websockets.connect(base+"/ws/bridge",origin=origin)
                sockets.append(sock)
                return sock,json.loads((await sock.recv()).split(b"\n")[0])
            def body(stamp, record=saved, **extra):
                module=next(m for m in host.definitions() if m["id"]=="chart")
                return {"workspaceId":ws,"snapshotId":record["snapshotId"],"revision":record["revision"],
                        "bootId":stamp["bootId"],"pid":module["pid"],"digest":module["digest"],**extra}
            async def candidate(stamp, record=saved, **extra):
                sock=await websockets.connect(base+"/ws/native-writer-reservation",additional_headers={"x-talyx-session":stamp["session"]})
                sockets.append(sock)
                await sock.send(json.dumps(body(stamp,record,**extra)))
                try:
                    assert json.loads(await sock.recv())=={"reserved":True,"writeAuthorized":False}
                    return sock
                except ConnectionClosed: return None
            async def worker():
                routes=p.process("chart").ready_info["routes"]
                sock=await websockets.connect(f"ws://127.0.0.1:{routes['port']}/streams/native-writer-reservation",
                additional_headers={"x-talyx-route-secret":routes["secret"],"x-talyx-workspace":ws,"x-talyx-module":"chart"})
                sockets.append(sock)
                await sock.send(json.dumps({"charts":manifest}))
                try:
                    assert json.loads(await sock.recv())=={"reserved":True,"writeAuthorized":False}
                    return sock
                except ConnectionClosed: return None
            try:
                env=dict(os.environ,TALYX_NATIVE_DISPOSABLE_HOST="yes",TALYX_NATIVE_TEST_HOST=base+"/ws/bridge",
                         TALYX_NATIVE_TEST_ORIGIN=origin)
                if "--rust" in sys.argv:
                    binary=os.environ.get("TALYX_NATIVE_TEST_BINARY")
                    command=([binary,"actual_native_writer_candidate","--ignored","--nocapture"] if binary else
                        ["cargo","test","--locked","--offline","--manifest-path",str(ROOT/"crates/talyx_native_shell/Cargo.toml"),
                         "--test","native_shell","actual_native_writer_candidate","--","--ignored","--nocapture"])
                    proc=await asyncio.create_subprocess_exec(*command,env=env)
                    try:
                        assert await asyncio.wait_for(proc.wait(),180)==0
                    finally:
                        if proc.returncode is None: proc.kill();await proc.wait()
                    await wait_for(lambda: not host.workspaces.native_writer_reservations)
                b1,s1=await bridge(); b2,s2=await bridge()
                try:
                    await websockets.connect(base+"/m/chart/streams/native-writer-reservation?talyx-session="+s1["session"]+"&talyx-workspace="+ws)
                except InvalidStatus as exc:
                    assert exc.response.status_code==403
                else:
                    raise AssertionError("Worker-only route exposed through user bridge")
                assert await candidate(s1,revision="0"*64) is None
                assert await candidate(s1,pid=1) is None
                # Independent Chart process has its own exclusive generation,
                # even when Host has not acquired anything.
                direct=await worker()
                assert direct is not None
                assert await worker() is None
                assert await candidate(s1) is None
                await direct.close()
                await asyncio.sleep(.15)
                races=await asyncio.gather(candidate(s1),candidate(s2))
                assert sum(x is not None for x in races)==1
                winner=0 if races[0] is not None else 1
                stream=races[winner]; owner=(b1,b2)[winner]; stamp=(s1,s2)[winner]
                assert not host.workspaces.sessions
                assert await worker() is None # backend independently fences competing native candidate
                await owner.close()
                await closed(stream)
                await wait_for(lambda: not host.workspaces.native_writer_reservations)
                # Crash/disconnect frees backend generation; next fresh bridge may reserve.
                b3,s3=await bridge()
                stream=await candidate(s3)
                assert stream is not None
                await stream.send('{"commit":true}')
                await closed(stream)
                await wait_for(lambda: not host.workspaces.native_writer_reservations)
                stream=await candidate(s3)
                assert stream is not None
                old_pid=body(s3)["pid"]
                p.process("chart").job.terminate()
                await closed(stream)
                await wait_for(lambda: not host.workspaces.native_writer_reservations)
                await wait_for(lambda: p.process("chart").state=="ready" and p.process("chart").endpoint.pid!=old_pid)
                assert await candidate(s3,pid=old_pid) is None
                stream=await candidate(s3)
                assert stream is not None
                # Original window stream has immediate precedence, including
                # while it mounts before workspace.shown.
                from urllib.parse import urlencode
                normal_url=base+f"/m/chart/streams/chart/{cid}?"+urlencode(
                    {"talyx-session":s2["session"] if winner==0 else s1["session"],"talyx-workspace":ws})
                async with websockets.connect(normal_url) as normal:
                    await normal.recv()
                    await closed(stream)
                    assert await candidate(s3) is None
                await wait_for(lambda: not host.workspaces.chart_window_streams and not host.workspaces.native_writer_reservations)
                stream=await candidate(s3)
                assert stream is not None
                renamed=await host.workspaces.rename_saved(saved["snapshotId"],"Renamed writer fixture",saved["revision"])
                await closed(stream)
                await wait_for(lambda: not host.workspaces.native_writer_reservations)
                assert await candidate(s3) is None
                stream=await candidate(s3,renamed)
                assert stream is not None
                # Ordinary Chart write is serviced normally and synchronously revokes
                # the backend generation before its DB write.
                edited=await p.call("chart.write_chart",{"operation":{"op":"edit","chartId":cid,"baseRevision":chart["revision"],
                    "changes":[{"kind":"drawing","tool":"hline","points":[{"time":"2026-12-31T00:00:00Z","price":117.0}]}]}},workspace=ws)
                await closed(stream)
                await wait_for(lambda: not host.workspaces.native_writer_reservations)
                assert await candidate(s3,renamed) is None
                assert edited["revision"]>chart["revision"]
                assert (await host.workspaces.load(saved["snapshotId"]))["workspace"]==original["workspace"]
                assert not host.workspaces.sessions
                print("Verified independent Host/Chart candidate race, dual lifetime, bridge death, worker crash/restart, stale generation, ordinary workspace/chart writes, mutation-payload refusal, opaque state.")
            finally:
                await asyncio.gather(*(sock.close() for sock in sockets),return_exceptions=True)

if __name__=="__main__": asyncio.run(main())
