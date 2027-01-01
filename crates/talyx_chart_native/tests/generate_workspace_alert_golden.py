"""Actual ChartApp private workspace route in disposable profiles; no live market,
notifications or user workspace.  The test client simulates Host's authenticated
workspace header; the native Host route is independently exercised in Rust.
"""
import json
from copy import deepcopy
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch
from uuid import UUID

from fastapi import FastAPI
from fastapi.testclient import TestClient
from talyx_sdk import wire
from modules.chart.backend.app import ChartApp
from modules.chart.backend.routes import router
from tests.unit.chart.fake_market import BTC, ETH, FakeMarket, series_of

DEST = Path(__file__).parent / "fixtures"
now = 1700000000000
counter = 0

def deterministic_id():
    global counter
    counter += 1
    return UUID(hex=f"{counter:012x}"+"0"*20)

def spec(name, price, *, instrument=BTC, field="close", second=None, volume=None):
    conditions = [{"left":{"kind":"price","field":field},
                   "op":"inside_channel" if second is not None else "greater",
                   "right":{"kind":"value","value":price}}]
    if second is not None:
        conditions[0]["right2"] = {"kind":"value","value":second}
    if volume is not None:
        conditions.append({"left":{"kind":"price","field":"volume"},"op":"greater",
                           "right":{"kind":"value","value":volume}})
    return {"target":{"kind":"series","instrument":instrument,"series":series_of(instrument)},
            "conditions":conditions,"name":name,"message":"Synthetic verification only",
            "frequency":"once_per_bar","channels":{"toast":False,"sound":False,"mobile":False}}

with TemporaryDirectory(prefix="talyx-workspace-alert-golden-") as temp:
    root=Path(temp)
    app=ChartApp(FakeMarket(),root/"data",root/"indicators")
    server=FastAPI()
    server.mount("/m/chart",router(app))
    headers={"x-talyx-workspace":"alerts-test"}
    foreign={"x-talyx-workspace":"other-test"}
    with TestClient(server) as client:
        def post(path,body,h=headers):
            r=client.post("/m/chart/"+path,headers=h,json=body)
            assert r.status_code==200,(r.status_code,r.text)
            return r.json()
        def create(s,h=headers):
            with patch("modules.chart.backend.alerting.uuid.uuid4",side_effect=deterministic_id),patch("modules.chart.backend.alerting.now_ms",return_value=now):
                return post("alerts/create",{"spec":s},h)
        channel=create(spec("Channel",115.,second=121.))
        mixed=create(spec("Mixed condition",118.,volume=100000.))
        single=create(spec("Single threshold",118.))
        quiet=create(spec("Paused",119.))
        quiet=post("alerts/state",{"alertId":quiet["id"],"revision":quiet["revision"],"state":"paused"})
        other_symbol=create(spec("Other instrument",120.,instrument=ETH))
        vol=create(spec("Volume only",100000.,field="volume"))
        removed=create(spec("Will remove",120.))
        other=create(spec("FOREIGN workspace",999.),foreign)
        frames=[]
        with client.websocket_connect("/m/chart/streams/workspace",headers=headers) as socket:
            first=wire.decode(socket.receive_bytes())
            assert first["type"]=="snapshot" and len(first["alerts"])==7
            assert other["id"] not in {a["id"] for a in first["alerts"]}
            frames.append(first)
            def receive(kind,id):
                for _ in range(30):
                    f=wire.decode(socket.receive_bytes())
                    if f["type"]==kind and (f.get("id") or f.get("value",{}).get("id"))==id:
                        return f
                raise AssertionError(f"Missing real workspace {kind} {id}")
            # Exact native threshold-update contract: send the full existing
            # specification, with only one price replaced. No channels enabled.
            fields=("target","conditions","frequency","expiresAt","message","name","channels")
            next_spec={k:deepcopy(single[k]) for k in fields}
            next_spec["conditions"][0]["right"]["value"]=117.5
            update={"alertId":single["id"],"revision":single["revision"],"spec":next_spec}
            r=client.post("/m/chart/alerts/update",headers=foreign,json=update)
            assert r.status_code==404
            with patch("modules.chart.backend.alerting.now_ms",return_value=now+60_000):
                changed=post("alerts/update",update)
            assert changed["revision"]==2
            assert {k:changed[k] for k in fields}==next_spec
            frames.append(receive("alert",single["id"]))
            assert {k:frames[-1]["value"][k] for k in fields}==next_spec
            # A stale full spec must not overwrite an ordinary winner.
            stale=deepcopy(update)
            stale["spec"]["conditions"][0]["right"]["value"]=122.0
            stale["spec"]["channels"]["soundVolume"]=50  # rejected before any mutation
            r=client.post("/m/chart/alerts/update",headers=headers,json=stale)
            assert r.status_code==409,(r.status_code,r.text)

            post("alerts/delete",{"alertId":removed["id"]})
            frames.append(receive("alert_removed",removed["id"]))
            new=create(spec("New threshold",120.5))
            frames.append(receive("alert",new["id"]))
            paused=post("alerts/state",{"alertId":mixed["id"],"revision":mixed["revision"],"state":"paused"})
            frames.append(receive("alert",mixed["id"]))
            # No client message, rule evaluation, or notification is sent by this
            # adapter: only explicitly test-owned REST mutations create deltas.
            r=client.post("/m/chart/alerts/state",headers=foreign,json={"alertId":channel["id"],"revision":1,"state":"paused"})
            assert r.status_code==404
        with client.websocket_connect("/m/chart/streams/workspace",headers=foreign) as socket:
            f=wire.decode(socket.receive_bytes())
            assert [a["id"] for a in f["alerts"]]==[other["id"]]
        with client.websocket_connect("/m/chart/streams/workspace",headers=headers) as socket:
            reconnect=wire.decode(socket.receive_bytes())
            assert reconnect["type"]=="snapshot" and len(reconnect["alerts"])==7
            assert removed["id"] not in {a["id"] for a in reconnect["alerts"]}
            current=[a for a in reconnect["alerts"] if a["id"]==single["id"]][0]
            assert current["revision"]==2
            assert {k:current[k] for k in fields}==next_spec
            assert other["id"] not in {a["id"] for a in reconnect["alerts"]}
        client.portal.call(app.close)
    encode=lambda x:json.dumps(x,allow_nan=False,separators=(",",":"))+"\n"
    (DEST/"workspace_alerts_golden.ndjson").write_text("".join(encode(x) for x in frames))
    (DEST/"workspace_alerts_reconnect.ndjson").write_text(encode(reconnect))
    # Chart price rows are the already checked actual patched-worker synthetic
    # candle fixture, without its indicator frames, so alert-only paint is clear.
    original=[json.loads(line) for line in (DEST/"pine_text_golden.ndjson").read_text().splitlines()]
    doc=original[0]
    doc["document"]["indicators"]=[]
    doc["document"]["panes"]=[{"id":"price","height":1.0}]
    doc["document"]["display"]["alertLine"]={"color":"#FFA726","width":2,"style":"dotted"}
    (DEST/"alert_chart_fixture.ndjson").write_text("".join(encode(x) for x in [doc,original[1],original[3]]))
    print("Actual ChartApp workspace snapshots/deltas: scoped seven records, exact full-spec edit rev2, stale 409 and cross-workspace 404, delete, create, pause; fresh reconnect and other workspace verified.")
