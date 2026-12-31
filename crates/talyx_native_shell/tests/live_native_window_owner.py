"""Actual Host/official Chart and native Rust owner lifecycle; disposable fixture only."""
import asyncio
import json
import os
from pathlib import Path
import sys
import tempfile
from urllib.parse import urlencode
import websockets
from websockets.exceptions import ConnectionClosed, InvalidStatus

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"tests/platform"))
from harness import prepare,running,route,window_state
from talyx_sdk.errors import ContractError


async def wait_for(predicate):
    async with asyncio.timeout(15):
        while not predicate(): await asyncio.sleep(.02)


async def closed(sock):
    async with asyncio.timeout(10):
        try: await sock.recv()
        except ConnectionClosed:return
        raise AssertionError("Unexpected owner operation receipt")


async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-owner-") as directory:
        d=Path(directory)
        official=prepare(d/"modules",("market",))
        (official/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
        async with running(d,official_root=official,wait=("market","chart")) as p:
            host=p.host
            ws=await p.workspace("Native owner fixture")
            chart=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":"okx:BTC/USDT","timeframe":"1m"}},workspace=ws)
            cid=chart["chartId"]
            manifest=[{"chartId":cid,"revision":chart["revision"]}]
            await route(p,"chart","POST","/charts/save",ws,{"charts":manifest})
            opaque={"panelType":"chart.main","state":{"version":1,"layout":{"charts":[cid],"active":cid},
                    "revisions":{cid:chart["revision"]},"opaque":[None,{"keep":1}]}}
            state=window_state({"id":"chart","kind":"module:chart","state":opaque})
            saved=await host.workspaces.save({"name":"Native owner fixture","workspace":state},ws)
            original=await host.workspaces.load(saved["snapshotId"])
            base=f"ws://127.0.0.1:{p.port}"
            origin=f"http://127.0.0.1:{p.port}"
            sockets=[]
            async def bridge():
                sock=await websockets.connect(base+"/ws/bridge",origin=origin)
                sockets.append(sock)
                return sock,json.loads((await sock.recv()).split(b"\n")[0])
            def body(stamp,record=saved,**extra):
                module=next(m for m in host.definitions() if m["id"]=="chart")
                return {"workspaceId":ws,"snapshotId":record["snapshotId"],"revision":record["revision"],
                    "bootId":stamp["bootId"],"pid":module["pid"],"digest":module["digest"],**extra}
            async def owner(stamp,record=saved,**extra):
                sock=await websockets.connect(base+"/ws/native-window-owner",additional_headers={"x-talyx-session":stamp["session"]})
                sockets.append(sock)
                await sock.send(json.dumps(body(stamp,record,**extra)))
                try:
                    receipt=json.loads(await sock.recv())
                    generation=receipt["generation"]
                    assert receipt=={"generation":generation,"writeAuthorized":False}
                    return sock,generation
                except ConnectionClosed:return None
            async def check(pair,sequence,**extra):
                sock,generation=pair
                await sock.send(json.dumps({"op":"check","generation":generation,"sequence":sequence,**extra}))
                assert json.loads(await sock.recv())=={"generation":generation,"sequence":sequence,"writeAuthorized":False}
            async def reject_operation(pair,**operation):
                await pair[0].send(json.dumps(operation))
                await closed(pair[0])
                await wait_for(lambda:not host.workspaces.native_window_owners)
            try:
                if "--rust" in sys.argv:
                    env=dict(os.environ,TALYX_NATIVE_DISPOSABLE_HOST="yes",TALYX_NATIVE_TEST_HOST=base+"/ws/bridge",
                        TALYX_NATIVE_TEST_ORIGIN=origin)
                    binary=os.environ.get("TALYX_NATIVE_TEST_BINARY")
                    command=([binary,"actual_native_window_owner","--ignored","--nocapture"] if binary else
                        ["cargo","test","--locked","--offline","--manifest-path",str(ROOT/"crates/talyx_native_shell/Cargo.toml"),
                        "--test","native_shell","actual_native_window_owner","--","--ignored","--nocapture"])
                    proc=await asyncio.create_subprocess_exec(*command,env=env)
                    try: assert await asyncio.wait_for(proc.wait(),180)==0
                    finally:
                        if proc.returncode is None: proc.kill();await proc.wait()
                    await wait_for(lambda:not host.workspaces.native_window_owners)
                # Optional actual process/display verification. No fake UI window is registered.
                if "--gui" in sys.argv:
                    from Xlib import X, display, protocol
                    from Xlib.ext import xtest
                    binary=os.environ["TALYX_NATIVE_GUI_BINARY"]
                    async def launch():
                        return await asyncio.create_subprocess_exec(binary,"--host",base+"/ws/bridge","--origin",origin,
                            "--open-snapshot",saved["snapshotId"],env=dict(os.environ,LIBGL_ALWAYS_SOFTWARE="1"))
                    async def presented(proc):
                        await wait_for(lambda:ws in host.workspaces.native_window_owners or proc.returncode is not None)
                        assert proc.returncode is None
                        actual=host.workspaces.native_window_owners[ws]
                        await wait_for(lambda:actual.sequence>=2)
                        assert not host.workspaces.sessions
                        return actual
                    proc=await launch()
                    connection=None
                    try:
                        actual=await presented(proc)
                        connection=display.Display()
                        root=connection.screen().root
                        window=next(w for w in root.query_tree().children if "TALYX" in (w.get_wm_name() or ""))
                        # Click the actual rendered TALYX logo (Home navigation), not a synthetic
                        # app callback or fake Host registration. Xvfb has no window manager.
                        window.set_input_focus(X.RevertToParent,X.CurrentTime)
                        point=root.translate_coords(window,20,20)
                        # translate_coords translates from destination window argument to self.
                        xtest.fake_input(connection,X.MotionNotify,x=point.x,y=point.y)
                        xtest.fake_input(connection,X.ButtonPress,1);connection.sync()
                        await asyncio.sleep(.1)
                        xtest.fake_input(connection,X.ButtonRelease,1);connection.sync()
                        await wait_for(lambda:not host.workspaces.native_window_owners)
                        assert proc.returncode is None
                        # Standard window-manager close message, not process kill.
                        event=protocol.event.ClientMessage(window=window,
                            client_type=connection.intern_atom("WM_PROTOCOLS"),
                            data=(32,[connection.intern_atom("WM_DELETE_WINDOW"),X.CurrentTime,0,0,0]))
                        window.send_event(event,propagate=False)
                        connection.flush()
                        assert await asyncio.wait_for(proc.wait(),10)==0
                        proc=await launch()
                        replacement=await presented(proc)
                        assert replacement.generation!=actual.generation
                        proc.kill();await proc.wait()
                        await wait_for(lambda:not host.workspaces.native_window_owners)
                        print("Verified actual native eframe window frames, real Home click release, WM close, new process generation and SIGKILL release.")
                    finally:
                        if connection: connection.close()
                        if proc.returncode is None: proc.kill();await proc.wait()
                b1,s1=await bridge();b2,s2=await bridge()
                try:await websockets.connect(base+"/ws/native-window-owner",additional_headers={"x-talyx-session":"bad"})
                except InvalidStatus as exc:assert exc.response.status_code==403
                else:raise AssertionError("Owner without bridge was admitted")
                assert await owner(s1,bootId="wrong") is None
                assert await owner(s1,pid=1) is None
                assert await owner(s1,revision="0"*64) is None
                races=await asyncio.gather(owner(s1),owner(s2))
                assert sum(pair is not None for pair in races)==1
                winner=0 if races[0] is not None else 1
                pair=races[winner]
                stamp=(s1,s2)[winner]
                rival=(s2,s1)[winner]
                await check(pair,1);await check(pair,2)
                assert not host.workspaces.sessions and host.workspaces.window_of(ws) is None
                # A native owner is not a Chart panel. Existing navigation must not
                # target it or register it as Electron's shown window.
                try: await p.call("chart.navigate_chart",{"chartId":cid,"op":"reset_view"},workspace=ws)
                except ContractError as exc: assert exc.code=="ui_required",exc
                else: raise AssertionError("Native window falsely owned Chart panel routing")
                candidate=await websockets.connect(base+"/ws/native-writer-reservation",additional_headers={"x-talyx-session":rival["session"]})
                sockets.append(candidate)
                await candidate.send(json.dumps(body(rival)))
                await closed(candidate)
                await reject_operation(pair,op="check",generation=pair[1],sequence=2)
                old_generation=pair[1]
                pair=await owner(stamp)
                assert pair and pair[1]!=old_generation
                await reject_operation(pair,op="check",generation=old_generation,sequence=1)
                pair=await owner(stamp)
                await reject_operation(pair,op="save",generation=pair[1],sequence=1)
                pair=await owner(stamp)
                await reject_operation(pair,op="check",generation=pair[1],sequence=3)
                pair=await owner(stamp)
                # Timeout releases a suspended native owner even if TCP is still connected.
                await closed(pair[0])
                await wait_for(lambda:not host.workspaces.native_window_owners)
                # The earlier candidate is still independent; native owner cannot
                # displace a candidate that already holds both Host and worker.
                candidate=await websockets.connect(base+"/ws/native-writer-reservation",additional_headers={"x-talyx-session":rival["session"]})
                sockets.append(candidate)
                await candidate.send(json.dumps(body(rival)))
                assert json.loads(await candidate.recv())=={"reserved":True,"writeAuthorized":False}
                assert await owner(stamp) is None
                await candidate.close()
                await wait_for(lambda:not host.workspaces.native_writer_reservations)
                pair=await owner(stamp);await check(pair,1)
                await (b1,b2)[winner].close()
                await closed(pair[0])
                await wait_for(lambda:not host.workspaces.native_window_owners)
                b3,s3=await bridge()
                pair=await owner(s3);await check(pair,1)
                # Actual ordinary Chart WebSocket pre-shown wins immediately.
                normal_url=base+f"/m/chart/streams/chart/{cid}?"+urlencode({"talyx-session":rival["session"],"talyx-workspace":ws})
                async with websockets.connect(normal_url) as normal:
                    await normal.recv()
                    await closed(pair[0])
                    assert await owner(s3) is None
                    nav=asyncio.create_task(p.call("chart.navigate_chart",{"chartId":cid,"op":"reset_view"},workspace=ws))
                    async with asyncio.timeout(10):
                        while True:
                            item=json.loads(await normal.recv())
                            if item.get("type")=="navigate":
                                await route(p,"chart","POST","/panel/ack",ws,{"requestId":item["requestId"],"ok":True,"result":{"autoScale":True}})
                                break
                    assert (await nav)["chartId"]==cid
                await wait_for(lambda:not host.workspaces.chart_window_streams and not host.workspaces.native_window_owners)
                pair=await owner(s3);await check(pair,1)
                # Genuine Electron fixture registration (never from native Rust).
                rival_bridge=(b2,b1)[winner]
                env={"t":"call","id":"shown","cap":"platform.workspace.shown","ws":ws}
                payload={"workspaceId":ws,"moduleInstances":{"chart":1},"unsaved":True}
                await rival_bridge.send((json.dumps(env)+"\n"+json.dumps(payload)).encode())
                assert json.loads((await rival_bridge.recv()).split(b"\n")[0])["t"]=="result"
                await closed(pair[0])
                assert await owner(s3) is None
                await rival_bridge.close()
                await wait_for(lambda:host.workspaces.window_of(ws) is None and not host.workspaces.native_window_owners)
                pair=await owner(s3);await check(pair,1)
                old_pid=body(s3)["pid"]
                p.process("chart").job.terminate()
                await closed(pair[0])
                await wait_for(lambda:p.process("chart").state=="ready" and p.process("chart").endpoint.pid!=old_pid)
                assert await owner(s3,pid=old_pid) is None
                pair=await owner(s3);await check(pair,1)
                renamed=await host.workspaces.rename_saved(saved["snapshotId"],"Owner rename fixture",saved["revision"])
                await closed(pair[0]);await wait_for(lambda:not host.workspaces.native_window_owners)
                assert await owner(s3) is None
                pair=await owner(s3,renamed);await check(pair,1)
                await pair[0].close();await wait_for(lambda:not host.workspaces.native_window_owners)
                assert (await host.workspaces.load(saved["snapshotId"]))["workspace"]==original["workspace"]
                assert not host.workspaces.sessions
                print("Verified independent native presentation race, per-operation epoch/sequence fence, bridge death/reconnect, ordinary navigation/registration priority, real worker restart, rename/opaque state, no writer authorization.")
            finally:
                await asyncio.gather(*(sock.close() for sock in sockets),return_exceptions=True)

if __name__=="__main__":asyncio.run(main())
