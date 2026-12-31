"""Real original Host + official Chart backend, deterministic Market fixture.
Tests atomic observer admission/revocation and normal Electron flow precedence
using the actual authenticated WebSocket and public/private module routes.
All chart documents, processes and workspaces belong to a disposable temp profile.
"""
import asyncio
import json
from pathlib import Path
import sys
import tempfile
from urllib.parse import urlencode
import websockets
from websockets.exceptions import ConnectionClosed, InvalidStatus

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tests/platform"))
from harness import prepare, running, route, window_state
from talyx_sdk.errors import ContractError


async def wait_for(predicate, seconds=15):
    async with asyncio.timeout(seconds):
        while not predicate():
            await asyncio.sleep(.02)


async def welcome(socket):
    frame = await socket.recv()
    return json.loads(frame.split(b"\n")[0])


async def read_item(socket, kind):
    async with asyncio.timeout(15):
        while True:
            frame = await socket.recv()
            if isinstance(frame, str):
                frame = frame.encode()
            obj = json.loads(frame)
            if obj.get("type") == kind:
                return obj
            if set(obj) == {"end"}:
                raise AssertionError(obj)


async def revoked(socket):
    async with asyncio.timeout(10):
        while True:
            try:
                await socket.recv()
            except ConnectionClosed as exc:
                assert exc.rcvd is not None and exc.rcvd.code == 1012, exc
                return


async def denied(url):
    try:
        conn = await websockets.connect(url)
    except InvalidStatus as exc:
        assert exc.response.status_code == 403, exc
    else:
        await conn.close()
        raise AssertionError("Native observer admission unexpectedly succeeded")


async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-native-lease-") as directory:
        d = Path(directory)
        official = prepare(d / "modules", ("market",))
        (official / "chart").symlink_to(ROOT / "modules/chart", target_is_directory=True)
        async with running(d, official_root=official, wait=("market", "chart")) as p:
            host = p.host
            ws = await p.workspace("Native lease test")
            chart = await p.call("chart.write_chart", {"operation": {"op": "create", "symbol": "okx:BTC/USDT",
                                 "timeframe": "1m", "indicators": [{"name": "sma", "params": {"period": 20}}]}}, workspace=ws)
            cid = chart["chartId"]
            await route(p, "chart", "POST", "/charts/save", ws, {"charts": [{"chartId": cid, "revision": chart["revision"]}]})
            opaque = {"panelType": "chart.main", "state": {"opaque": [None, {"chartId": cid, "keep": "unchanged"}]}}
            before = await host.workspaces.save({"name": "Native lease test",
                      "workspace": window_state({"id": "chart-panel", "kind": "module:chart", "state": opaque})}, ws)
            old = await host.workspaces.load(before["snapshotId"])
            origin = f"http://127.0.0.1:{p.port}"
            base = f"ws://127.0.0.1:{p.port}"
            sockets = []

            async def bridge():
                sock = await websockets.connect(base + "/ws/bridge", origin=origin)
                sockets.append(sock)
                return sock, await welcome(sock)

            def preview(stamp, record=before, *, chart_id=cid, **override):
                module = next(m for m in host.definitions() if m["id"] == "chart")
                query = {"talyx-session": stamp["session"], "talyx-workspace": ws,
                         "talyx-preview-snapshot": record["snapshotId"], "talyx-preview-revision": record["revision"],
                         "talyx-preview-boot": stamp["bootId"], "talyx-preview-pid": module["pid"],
                         "talyx-preview-digest": module["digest"], **override}
                return base + f"/m/chart/streams/native-preview/{chart_id}?" + urlencode(query)

            async def admitted(url):
                sock = await websockets.connect(url)
                sockets.append(sock)
                return sock

            try:
                b1, s1 = await bridge()
                b2, s2 = await bridge()
                for field, value in (("talyx-preview-revision", "stale"), ("talyx-preview-boot", "bad-boot"),
                                     ("talyx-preview-pid", "0"), ("talyx-preview-digest", "bad-digest"),
                                     ("talyx-session", "s_invalid")):
                    await denied(preview(s1, **{field: value}))
                await denied(preview(s1) + "&talyx-preview-revision=duplicate")
                other_ws = await p.workspace("Another disposable workspace")
                await denied(preview(s1, **{"talyx-workspace":other_ws}))
                # A real unsaved chart is not eligible for the preview path, even
                # with otherwise valid snapshot and bridge lease. Backend refuses
                # rather than adopting it or dispatching to an ordinary panel.
                draft=await p.call("chart.write_chart", {"operation":{"op":"create","symbol":"okx:BTC/USDT","timeframe":"1m"}},workspace=ws)
                unsaved_socket=await admitted(preview(s1,chart_id=draft["chartId"]))
                error_frame=json.loads(await unsaved_socket.recv())
                assert error_frame["end"]["code"]=="conflict",error_frame
                await revoked(unsaved_socket)
                await wait_for(lambda:ws not in host.workspaces.native_chart_previews)
                # Concurrent bridge owners race for the same snapshot. Exactly one
                # gets admitted; no await separates final checks from reservation.
                races = await asyncio.gather(admitted(preview(s1)), admitted(preview(s2)), return_exceptions=True)
                wins = [(i, sock) for i, sock in enumerate(races) if not isinstance(sock, BaseException)]
                assert len(wins) == 1 and isinstance(races[1-wins[0][0]], InvalidStatus), races
                i, reader = wins[0]
                winner, loser = ((b1,s1),(b2,s2)) if i == 0 else ((b2,s2),(b1,s1))
                lease = host.workspaces.native_chart_previews[ws]
                assert lease.session == winner[1]["session"] and not lease.revoked.is_set()
                assert not host.workspaces.sessions
                assert (await read_item(reader,"document"))["document"]["id"] == cid
                # There is a real observer flow, but it is NOT a live Chart panel.
                try:
                    await p.call("chart.navigate_chart", {"chartId":cid,"op":"reset_view"}, workspace=ws)
                except ContractError as exc:
                    assert exc.code == "ui_required", exc
                else:
                    raise AssertionError("Preview hijacked latest-panel navigation routing")
                # Ordinary Electron stream wins BEFORE workspace.shown; it is never
                # blocked by the preview lease. Its genuine navigate/ack works.
                normal_url = base + f"/m/chart/streams/chart/{cid}?" + urlencode(
                    {"talyx-session":loser[1]["session"],"talyx-workspace":ws})
                normal = await admitted(normal_url)
                assert lease.revoked.is_set()
                await revoked(reader)
                assert (await read_item(normal,"document"))["document"]["id"] == cid
                await denied(preview(winner[1]))
                nav = asyncio.create_task(p.call("chart.navigate_chart", {"chartId":cid,"op":"reset_view"}, workspace=ws))
                try:
                    item = await read_item(normal, "navigate")
                    assert item["op"] == "reset_view"
                    await route(p,"chart","POST","/panel/ack",ws,{"requestId":item["requestId"],"ok":True,"result":{"autoScale":True}})
                    assert (await nav)["chartId"] == cid
                finally:
                    if not nav.done():nav.cancel();await asyncio.gather(nav,return_exceptions=True)
                await normal.close()
                await wait_for(lambda:not host.workspaces.chart_window_streams and not host.workspaces.native_chart_previews)
                # Client application data cannot reach even the preview backend.
                reader=await admitted(preview(winner[1]))
                await read_item(reader,"document")
                await reader.send(b'{"op":"write-chart"}')
                await revoked(reader)
                await wait_for(lambda:ws not in host.workspaces.native_chart_previews)
                # Ordinary window registration also has priority without a stream.
                reader=await admitted(preview(winner[1]))
                await read_item(reader,"document")
                env={"t":"call","id":"shown-fixture","cap":"platform.workspace.shown","ws":ws}
                payload={"workspaceId":ws,"moduleInstances":{"chart":1},"unsaved":True}
                await loser[0].send((json.dumps(env)+"\n"+json.dumps(payload)).encode())
                assert (await welcome(loser[0]))["t"]=="result"
                await revoked(reader)
                assert host.workspaces.window_of(ws)==loser[1]["session"]
                await denied(preview(winner[1]))
                await loser[0].close()
                await wait_for(lambda:host.workspaces.window_of(ws) is None and ws not in host.workspaces.native_chart_previews)
                # Snapshot revision mutations revoke while preserving opaque state.
                reader=await admitted(preview(winner[1]))
                await read_item(reader,"document")
                renamed=await host.workspaces.rename_saved(before["snapshotId"],"Native lease renamed",before["revision"])
                await revoked(reader)
                await wait_for(lambda:ws not in host.workspaces.native_chart_previews)
                await denied(preview(winner[1]))
                after=await host.workspaces.load(renamed["snapshotId"])
                assert after["workspace"]==old["workspace"]
                assert renamed["revision"]!=before["revision"]
                # An existing Electron snapshot save/rollback is never blocked by
                # an observer. Both CAS operations revoke it; restore exact prior
                # opaque state without pretending the native editor has a flush.
                reader=await admitted(preview(winner[1],renamed))
                await read_item(reader,"document")
                replacement=await p.call("platform.workspace.save", {
                    "name":"Native lease temp save", "workspace":old["workspace"],
                    "summary":old["summary"], "snapshotId":renamed["snapshotId"],
                    "expectedRevision":renamed["revision"]}, workspace=ws)
                await revoked(reader)
                await wait_for(lambda:ws not in host.workspaces.native_chart_previews)
                await denied(preview(winner[1],renamed))
                reader=await admitted(preview(winner[1],replacement))
                await read_item(reader,"document")
                try:
                    await p.call("platform.workspace.rollback_save", {"snapshotId":replacement["snapshotId"],"revision":"stale"})
                except ContractError as exc:
                    assert exc.code=="conflict",exc
                else:
                    raise AssertionError("Stale rollback was accepted")
                assert not host.workspaces.native_chart_previews[ws].revoked.is_set()
                rolled=await p.call("platform.workspace.rollback_save", {"snapshotId":replacement["snapshotId"],"revision":replacement["revision"]})
                await revoked(reader)
                assert rolled["revision"]==renamed["revision"]
                await wait_for(lambda:ws not in host.workspaces.native_chart_previews)
                assert await host.workspaces.load(renamed["snapshotId"])==after
                reader=await admitted(preview(winner[1],renamed))
                await read_item(reader,"document")
                # Real authenticated bridge loss revokes immediately, independently of Rust polling.
                await winner[0].close()
                await revoked(reader)
                await wait_for(lambda:ws not in host.workspaces.native_chart_previews)
                b3,s3=await bridge()
                reader=await admitted(preview(s3,renamed))
                await read_item(reader,"document")
                # Actual Chart process restart revokes; the old PID cannot re-admit.
                old_pid=next(m for m in host.definitions() if m["id"]=="chart")["pid"]
                process=p.process("chart"); old_process=process.process
                process.job.terminate()
                await old_process.wait()
                await revoked(reader)
                await wait_for(lambda:process.process is not old_process and process.state=="ready",30)
                await denied(preview(s3,renamed,**{"talyx-preview-pid":old_pid}))
                reader=await admitted(preview(s3,renamed))
                await read_item(reader,"document")
                # Closing an open saved workspace stops the observer; saved panel
                # state remains unchanged and ordinary contracts continue working.
                await p.call("platform.workspace.close",{"workspaceId":ws})
                await revoked(reader)
                await wait_for(lambda:ws not in host.workspaces.native_chart_previews)
                assert not host.workspaces.is_open(ws)
                assert (await host.workspaces.load(renamed["snapshotId"]))["workspace"]==old["workspace"]
                print("Verified atomic preview race (1 winner), exact session/snapshot/boot/PID/digest admission, original Electron stream and navigate/ack routing before shown, no native window registration, application-message refusal, window/rename/save/CAS-rollback/bridge/module/workspace-close revocation, and preserved opaque state.")
            finally:
                await asyncio.gather(*(sock.close() for sock in sockets),return_exceptions=True)

if __name__ == "__main__":
    asyncio.run(main())
