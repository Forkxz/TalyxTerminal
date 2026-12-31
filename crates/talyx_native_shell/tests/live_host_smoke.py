"""Optional test against the real TALYX Host, not a mock.
Run from the repository root with the project's Python dependencies and SDK on PYTHONPATH.
Creates its own temporary data root, no module processes and in-memory secrets.
"""
import asyncio
import os
from pathlib import Path
import socket
import tempfile
import sys

import uvicorn
from host.app import Host, HostConfig
from host.secrets import MemorySecrets
from host.server import create_app, server_options


async def main():
    root = Path(__file__).resolve().parents[3]
    exe = root / "crates/talyx_native_shell/target/debug/talyx-native-shell"
    if os.name == "nt":
        exe = exe.with_suffix(".exe")
    if not exe.is_file():
        raise RuntimeError("Build the native shell with cargo build first")
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    origin = f"http://127.0.0.1:{port}/"
    with tempfile.TemporaryDirectory(prefix="talyx-native-shell-test-") as data:
        directory = Path(data)
        host = Host(HostConfig(data_dir=directory / "data", user_dir=directory / "user",
                               port=port, ui_url=origin, official_root=root / "modules",
                               only=set(), signal_port=-1, secrets_store=MemorySecrets()))
        server = uvicorn.Server(uvicorn.Config(create_app(host), **server_options(port)))
        serving = asyncio.create_task(server.serve())
        try:
            async with asyncio.timeout(30):
                while not server.started:
                    if serving.done():
                        serving.result()
                    await asyncio.sleep(0.02)
            # Synthetic saved state created only in the disposable Host's data directory.
            await host.workspaces.save({
                "name": "Native shell smoke",
                "workspace": {"version": 6, "panels": [{"id": "chart1", "kind": "module:chart", "state": {}}],
                              "activePanelId": "chart1",
                              "layout": {"grid": {"root": {"type": "branch", "data": []},
                                                  "width": 1000, "height": 1000, "orientation": "HORIZONTAL"},
                                         "panels": {"chart1": {"id": "chart1", "contentComponent": "module"}}}},
                "summary": {"tiles": [{"module": "chart", "x": 0, "y": 0, "w": 1, "h": 1}]},
            }, "test-native-shell")
            process = await asyncio.create_subprocess_exec(str(exe), "--check-host", "--host",
                f"ws://127.0.0.1:{port}/ws/bridge", "--origin", origin,
                stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.PIPE)
            try:
                stdout, stderr = await asyncio.wait_for(process.communicate(), 30)
            finally:
                if process.returncode is None:
                    process.kill()
                    await process.wait()
            assert process.returncode == 0, stderr.decode()
            text = stdout.decode()
            assert "1 saved workspaces" in text, text
            assert "v6, 1 panels" in text, text
            print(text, end="")
            if "--mutations" in sys.argv:
                env = dict(os.environ, TALYX_NATIVE_DISPOSABLE_HOST="yes",
                           TALYX_NATIVE_TEST_HOST=f"ws://127.0.0.1:{port}/ws/bridge",
                           TALYX_NATIVE_TEST_ORIGIN=origin)
                process = await asyncio.create_subprocess_exec("cargo", "test", "--locked", "--manifest-path",
                    str(root / "crates/talyx_native_shell/Cargo.toml"), "--test", "native_shell",
                    "actual_host_workspace_mutations", "--", "--ignored", "--nocapture", env=env)
                try:
                    await asyncio.wait_for(process.wait(), 120)
                finally:
                    if process.returncode is None:
                        process.kill()
                        await process.wait()
                assert process.returncode == 0, "Disposable Host mutation test failed"
                rows = await host.workspaces.list_saved()
                assert len(rows["saved"]) == 3
                new = next(r for r in rows["saved"] if r["name"] == "Renamed native layout (test)")
                state = (await host.workspaces.load(new["snapshotId"]))["workspace"]["panels"]
                assert len(state) == 3 and all(p["state"]["state"] is None for p in state)
                print("Disposable Host verified nested split and empty new layouts, rename, stale revision and duplicate rejection, and original layout unchanged.")
        finally:
            server.should_exit = True
            await serving


if __name__ == "__main__":
    asyncio.run(main())
