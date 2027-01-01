"""Actual isolated Host + official Chart worker + native Rust controls/stream.

Run from repository root with Host and the official pure Pine worker dependencies:
 PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_chart_native/tests/verify_live_alert_reconciliation.py

No user directory, real Market source, notifications, or production route changes.
The test wraps only the actual loopback Host's update response delivery. It never
intercepts the request's real commit, manipulates the worker store, or fabricates
a received record. Synthetic thresholds cannot fire on the fixture Market.
"""
import asyncio
from contextlib import closing
from pathlib import Path
import json
import os
import sqlite3
import tempfile

import httpx
import uvicorn
import websockets
from host.app import Host, HostConfig
from host.secrets import MemorySecrets
from host.server import create_app, server_options
from tests.platform.harness import Running, free_port, prepare
from tests.platform.test_window import Window

ROOT = Path(__file__).resolve().parents[3]
MODES = ("http_first", "stream_first", "ack_loss", "stream_loss", "both_loss")
FIELDS = ("target", "conditions", "frequency", "expiresAt", "message", "name", "channels")


class DeliveryFault:
    """Only response delivery is faulted, outside the unmodified real Host."""
    def __init__(self, original):
        self.original = original
        self.mode = ""
        self.gate = None
        self.receipts = []

    async def __call__(self, scope, receive, send):
        if (scope["type"], scope.get("method"), scope.get("path")) != ("http", "POST", "/m/chart/alerts/update"):
            return await self.original(scope, receive, send)
        mode = self.mode
        assert mode in MODES, "unexpected update action"
        request = bytearray()
        response = bytearray()
        start = None
        async def recording_receive():
            msg = await receive()
            if msg["type"] == "http.request":
                request.extend(msg.get("body", b""))
            return msg
        async def delivery(msg):
            nonlocal start
            if msg["type"] == "http.response.start":
                start = msg
                return
            if msg["type"] != "http.response.body":
                return await send(msg)
            response.extend(msg.get("body", b""))
            if msg.get("more_body", False):
                return
            # The original Host/module has already returned the committed record.
            assert start["status"] == 200, response
            payload = json.loads(request)
            record = json.loads(response)
            assert record["id"] == payload["alertId"]
            assert record["revision"] == payload["revision"] + 1
            assert {k: record[k] for k in FIELDS} == payload["spec"]
            self.receipts.append((mode, payload, record))
            if mode == "stream_first":
                async with asyncio.timeout(20):
                    while not self.gate.exists():
                        await asyncio.sleep(.01)
            await send(start)
            if mode in ("ack_loss", "both_loss"):
                # A genuine HTTP 200 header with deliberately truncated body.
                # Uvicorn aborts the connection; native must not retry or
                # treat the incomplete body as a successful acknowledgement.
                raise ConnectionAbortedError("fixture dropped committed HTTP response body")
            await send({"type": "http.response.body", "body": bytes(response)})
        return await self.original(scope, recording_receive, delivery)


def db_state(db_path):
    with closing(sqlite3.connect(db_path.as_uri() + "?mode=ro", uri=True)) as db:
        db.execute("PRAGMA query_only=ON")
        objects = {a: (w, raw) for a, w, raw in db.execute(
            "SELECT id,workspace,record FROM objects WHERE kind='alert'")}
        charts = db.execute("SELECT id,workspace,revision,document,saved_revision,saved_document FROM charts ORDER BY id").fetchall()
        fired = db.execute("SELECT COUNT(*) FROM fired").fetchone()[0]
    return objects, charts, fired


async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-chart-alert-reconcile-") as directory:
        root = Path(directory)
        official = prepare(root / "modules", ("market",))
        (official / "chart").symlink_to(ROOT / "modules/chart", target_is_directory=True)
        port = free_port()
        origin = f"http://127.0.0.1:{port}/"
        host = Host(HostConfig(data_dir=root/"data", user_dir=root/"user", port=port,
                               ui_url=origin, official_root=official, only={"market", "chart"},
                               signal_port=0, secrets_store=MemorySecrets()))
        fault = DeliveryFault(create_app(host))
        server = uvicorn.Server(uvicorn.Config(fault, **server_options(port), access_log=False))
        serving = asyncio.create_task(server.serve())
        try:
            async with asyncio.timeout(30):
                while not server.started:
                    if serving.done():
                        serving.result()
                    await asyncio.sleep(.02)
            platform = Running(host, port)
            await platform.ready("market", "chart")
            workspace = await platform.workspace("native alert fixture")
            foreign = await platform.workspace("foreign native alert fixture")
            async with websockets.connect(f"ws://127.0.0.1:{port}/ws/bridge",
                                          origin=origin.rstrip("/"), proxy=None, max_size=None) as bridge:
                session = (await Window(bridge).start())["session"]
                async with httpx.AsyncClient(timeout=60, trust_env=False) as client:
                    async def post(ws, path, body):
                        result = await client.post(origin+"m/chart/"+path, json=body, headers={
                            "x-talyx-workspace": ws, "x-talyx-session": session})
                        assert result.status_code == 200, result.text
                        return result.json()
                    chart = await post(workspace, "charts/create", {"timeframe": "1m"})
                    doc = chart["document"]
                    assert doc["series"]["timeframe"] == "1m"
                    def spec(name):
                        return {"target": {"kind":"series", "instrument":doc["instrument"], "series":doc["series"]},
                                "conditions":[{"left":{"kind":"price","field":"close"}, "op":"greater",
                                               "right":{"kind":"value","value":987654.0}}],
                                "name":name,"message":"Synthetic isolated test",
                                "frequency":"once_per_bar","channels":{"toast":False,"sound":False,"mobile":False}}
                    other = await post(foreign, "alerts/create", {"spec":spec("foreign untouched")})
                    db_path = root/"data/modules/chart/chart.db"
                    for mode in MODES:
                        created = await post(workspace, "alerts/create", {"spec":spec(mode)})
                        assert created["revision"] == 1
                        before, charts_before, fires = db_state(db_path)
                        assert fires == 0
                        fault.mode = mode
                        fault.gate = root / ("gate-" + mode)
                        count = len(fault.receipts)
                        env = dict(os.environ, TALYX_NATIVE_DISPOSABLE_HOST="yes",
                                   TALYX_NATIVE_TEST_ORIGIN=origin, TALYX_NATIVE_TEST_WORKSPACE=workspace,
                                   TALYX_NATIVE_TEST_CHART=chart["chartId"], TALYX_WINDOW_SESSION=session,
                                   TALYX_NATIVE_TEST_ALERT=created["id"], TALYX_NATIVE_TEST_FOREIGN_ALERT=other["id"],
                                   TALYX_NATIVE_TEST_FAULT=mode, TALYX_NATIVE_TEST_GATE=str(fault.gate))
                        process = await asyncio.create_subprocess_exec(
                            "cargo", "test", "--release", "--locked", "--test", "live_alert_reconciliation",
                            "--", "--ignored", "--nocapture",
                            cwd=ROOT/"crates/talyx_chart_native", env=env)
                        try:
                            assert await asyncio.wait_for(process.wait(), 600) == 0
                        finally:
                            if process.returncode is None:
                                process.kill()
                                await process.wait()
                        assert len(fault.receipts) == count + 1, "native sent more than once"
                        got_mode, request, receipt = fault.receipts[-1]
                        assert got_mode == mode and request["revision"] == 1
                        assert request["spec"]["conditions"][0]["right"]["value"] == 987654.25
                        before_spec = {k:json.loads(before[created["id"]][1])["value"][k] for k in FIELDS}
                        before_spec["conditions"][0]["right"]["value"] = 987654.25
                        assert request["spec"] == before_spec
                        after, charts_after, fires = db_state(db_path)
                        assert after.keys() == before.keys()
                        assert all(after[k] == v for k,v in before.items() if k != created["id"])
                        changed = json.loads(after[created["id"]][1])["value"]
                        assert after[created["id"]][0] == workspace and changed["revision"] == 2
                        assert {k:changed[k] for k in FIELDS} == request["spec"]
                        assert changed["fireCount"] == 0 and fires == 0
                        assert charts_after == charts_before and after[other["id"]] == before[other["id"]]
                        print(f"verified actual worker durable revision +1 ({mode}); one request, unchanged peer/chart, zero firings", flush=True)
                    assert len(fault.receipts) == len(MODES)
            print("PASS: all five actual Host/native delivery order and failure cases.", flush=True)
        finally:
            server.should_exit = True
            await serving


if __name__ == "__main__":
    asyncio.run(main())
