"""Actual disposable Chart backend HTTP and WebSocket test, using FakeMarket only.

Run from the repository root with its Python dependencies installed:
    PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/verify_stored_chart_runtime.py
This exercises ChartApp, private routes, revision conflicts and actual stream
frames, not production Host authentication or a user's real workspace.
"""
import asyncio
import json
from pathlib import Path
from tempfile import TemporaryDirectory

from fastapi import FastAPI
from fastapi.testclient import TestClient
from talyx_sdk import wire

from modules.chart.backend.app import ChartApp
from modules.chart.backend.routes import router
from tests.unit.chart.fake_market import BTC, FakeMarket

record = json.loads((Path(__file__).parent / "fixtures/native_drawing.json").read_text())
record["name"] = "anchor contract"
other = {**record, "id": "independent", "name": "unchanged"}
points = [{"time": 60002, "price": 10.25}, {"time": 120030, "price": 13.0}]

with TemporaryDirectory(prefix="talyx-native-chart-") as temp:
    root = Path(temp)
    app = ChartApp(FakeMarket(), root / "data", root / "indicators")
    server = FastAPI()
    server.mount("/m/chart", router(app))
    headers = {"x-talyx-workspace": "native-test"}
    with TestClient(server) as client:
        def create():
            response = client.post("/m/chart/charts/create", headers=headers, json={
                "instrumentId": BTC["instrumentId"], "timeframe": "1m"
            })
            assert response.status_code == 200, response.text
            return response.json()["chartId"]

        chart = create()
        peer = create()

        def commit(revision, *commands, target=chart):
            return client.post("/m/chart/charts/commit", headers=headers, json={
                "chartId": target, "baseRevision": revision, "commands": commands, "syncChartIds": [],
            })

        added = commit(1, {"type": "drawing.add", "value": record},
                       {"type": "drawing.add", "value": other})
        assert added.status_code == 200, added.text
        initial = added.json()
        group = next(iter(initial["document"]["drawings"]))
        before, unchanged = initial["document"]["drawings"][group]
        assert initial["revision"] == 2
        peer_before = app.charts.entry("native-test", peer).document.model_dump(mode="json")
        with client.websocket_connect(f"/m/chart/streams/chart/{chart}", headers=headers) as socket:
            def document(revision):
                for _ in range(50):
                    frame = wire.decode(socket.receive_bytes())
                    if frame.get("type") == "document" and frame.get("revision") == revision:
                        return frame
                raise AssertionError(f"Missing stream document revision {revision}")

            first = document(2)
            assert first["document"]["drawings"][group] == [before, unchanged]
            edited = commit(2, {"type": "drawing.update", "id": record["id"], "patch": {"points": points}})
            assert edited.status_code == 200, edited.text
            expected = {**before, "points": points}
            assert edited.json()["document"]["drawings"][group] == [expected, unchanged]
            assert document(3)["document"]["drawings"][group] == [expected, unchanged]

            stale = commit(2, {"type": "drawing.delete", "id": record["id"]})
            assert stale.status_code == 409, stale.text
            assert app.charts.entry("native-test", chart).revision == 3

            deleted = commit(3, {"type": "drawing.delete", "id": record["id"]})
            assert deleted.status_code == 200, deleted.text
            assert deleted.json()["revision"] == 4
            assert document(4)["document"]["drawings"][group] == [unchanged]
            assert app.charts.entry("native-test", peer).document.model_dump(mode="json") == peer_before
            assert app.charts.entry("native-test", peer).revision == 1
        client.portal.call(app.close)
    print("Actual ChartApp HTTP and WS: add → exact anchor patch → stale 409 → single removal; unchanged peer and record verified.")
