"""Real Host + official Chart backend + independent fixture Market/Echo processes.

Runs only in a disposable temp profile. Uses deterministic synthetic Market, no broker
or network data, never the user's Host. Seeds one local Chart document and opaque
panel state, then verifies native inspection, scope, restart, and concurrent window.
"""
import asyncio
import os
from pathlib import Path
import sys
import tempfile
import websockets
import json

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT/"tests/platform"))
from harness import prepare, running, route, window_state

async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-native-module-") as directory:
        d=Path(directory)
        official=prepare(d/"modules",("market","echo"))
        (official/"chart").symlink_to(ROOT/"modules/chart", target_is_directory=True)
        async with running(d, official_root=official,wait=("market","echo","chart")) as p:
            workspace=await p.workspace("Native module fixture")
            chart=await route(p,"chart","POST","/charts/create",workspace,{"timeframe":"1h"})
            await route(p,"chart","POST","/charts/save",workspace,{"charts":[{"chartId":chart["chartId"],"revision":chart["revision"]}]})
            opaque={"panelType":"chart.main","state":{"sentinel":"opaque-test-state","chartId":chart["chartId"],"nested":{"keep":[1,None,"unknown"]}}}
            state=window_state({"id":"panel-chart","kind":"module:chart","state":opaque})
            saved=await p.host.workspaces.save({"name":"Native module fixture","workspace":state},workspace)
            before=await p.host.workspaces.load(saved["snapshotId"])
            origin=f"http://127.0.0.1:{p.port}/"
            url=f"ws://127.0.0.1:{p.port}/ws/bridge"
            marker=d/"restart"
            # A genuine second WebSocket window marks this open workspace unsaved.
            async with websockets.connect(url,origin=origin.rstrip("/")) as other:
                assert json.loads((await other.recv()).split(b"\n")[0])["t"]=="welcome"
                env={"t":"call","id":"shown-test","cap":"platform.workspace.shown","ws":workspace}
                body={"workspaceId":workspace,"moduleInstances":{"chart":1},"unsaved":True}
                await other.send((json.dumps(env)+"\n"+json.dumps(body)).encode())
                answer=json.loads((await other.recv()).split(b"\n")[0])
                assert answer["t"]=="result",answer
                env=dict(os.environ,TALYX_NATIVE_DISPOSABLE_HOST="yes",TALYX_NATIVE_TEST_HOST=url,
                    TALYX_NATIVE_TEST_ORIGIN=origin,TALYX_NATIVE_TEST_RESTART_MARKER=str(marker))
                proc=await asyncio.create_subprocess_exec("cargo","test","--locked","--offline","--manifest-path",
                    str(ROOT/"crates/talyx_native_shell/Cargo.toml"),"--test","native_shell","actual_host_module_lifecycle","--","--ignored","--nocapture",env=env)
                try:
                    async with asyncio.timeout(120):
                        while not marker.exists() and proc.returncode is None: await asyncio.sleep(.05)
                        if marker.exists():
                            native_session=marker.read_text()
                            # Force a real transport interruption of only the native inspector socket.
                            await p.host.sessions[native_session].socket.close(code=1012)
                            process=p.process("echo")
                            old=process.process
                            process.job.terminate()
                            await old.wait()
                            while process.process is old or process.state!="ready":
                                await asyncio.sleep(.05)
                            marker.with_suffix(".done").write_text("restarted")
                        assert await proc.wait()==0
                finally:
                    if proc.returncode is None: proc.kill(); await proc.wait()
                if "--capture" in sys.argv:
                    output=sys.argv[sys.argv.index("--capture")+1]
                    exe=ROOT/"crates/talyx_native_shell/target/debug/examples/capture_shell"
                    cap=await asyncio.create_subprocess_exec(str(exe),output,url,origin,"--workspace","--inspect-chart",env=dict(os.environ,LIBGL_ALWAYS_SOFTWARE="1"))
                    assert await asyncio.wait_for(cap.wait(),30)==0
            after=await p.host.workspaces.load(saved["snapshotId"])
            assert before==after, "native adapter inspection changed saved opaque panel state"
            assert (await p.call("chart.read_chart",{"view":"list"},workspace=workspace))["charts"][0]["chartId"]==chart["chartId"]
            print("Verified real official Chart read, real caller-stamped module scope, other-window warning, WebSocket reconnect, fixture module process restart, write/stale-revision rejection, and unchanged opaque snapshot.")
if __name__=="__main__": asyncio.run(main())
