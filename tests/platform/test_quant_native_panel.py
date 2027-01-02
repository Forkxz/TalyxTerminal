"""Real original Host + Quant subprocess, fixture Market, native controller/egui frames.

No synthetic result stubs: the harness is a local testing adapter for the
authorized original action/private-route entrypoints. It does not represent
the desktop authorization or Shell adapter. Data is created under tmp_path.
Set TALYX_QUANT_NATIVE_SESSION to the built Rust example.
"""
from __future__ import annotations

import asyncio
import json
import os
from pathlib import Path
import subprocess

import pytest

from talyx_sdk import ContractError
from tests.platform.harness import real_modules, route, run, window_state

SESSION = os.environ.get("TALYX_QUANT_NATIVE_SESSION")


class Native:
    def __init__(self, workspace: str, panel: str, generation=1):
        self.workspace = workspace
        self.scope = dict(workspaceId=workspace, panelId=panel, generation=generation)
        self.process = subprocess.Popen([SESSION], text=True, encoding="utf-8",
                                        stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.counts = {}
        self.frames = []
        self.task_refs = []

    def exchange(self, op, **body):
        assert self.process.stdin and self.process.stdout
        self.process.stdin.write(json.dumps(dict(op=op, **body)) + "\n")
        self.process.stdin.flush()
        line = self.process.stdout.readline()
        assert line, ("native session closed", self.process.poll())
        return json.loads(line)

    async def drain(self, platform, output):
        queue = list(output["requests"])
        while queue:
            item = queue.pop(0)
            req, wire = item["request"], item["wire"]
            assert req["scope"] == self.scope
            if wire["kind"] == "action":
                name = wire["name"]
                assert name.startswith("quant.") or (
                    name in ("platform.tasks.get", "platform.tasks.cancel")
                    and req["command"]["type"] in ("read_task", "cancel_task")
                    and wire["input"]["taskId"] in self.task_refs
                )
                self.counts[name] = self.counts.get(name, 0) + 1
                try:
                    value = await platform.call(name, wire["input"], workspace=self.workspace)
                    if name in ("quant.start_run","quant.run_cell","quant.publish_snapshot","quant.analyze_run","quant.preview_snapshot_import"):
                        assert isinstance(value.get("taskId"), str) and value["taskId"].startswith("t_")
                        self.task_refs.append(value["taskId"])
                    outcome = dict(status="ok", value=value)
                except ContractError as error:
                    detail = error.to_dict()
                    if detail.get("execution") == "unknown" or detail.get("effects") == "may_have_occurred":
                        outcome = dict(status="unknown", message=str(error))
                    else:
                        outcome = dict(status="rejected", code=error.code, message=error.message)
            else:
                assert wire["kind"] == "route"
                command = req["command"]
                is_report = command["type"] == "read_run" and command["part"] != "summary"
                if is_report:
                    from urllib.parse import quote
                    assert wire["method"] == "GET" and wire["path"].split("?")[0] == "/runs/" + quote(command["run_id"], safe="-_.~")
                else:
                    assert wire["path"].split("?")[0] in ("/home", "/workspace/adopt")
                path = wire["path"]
                self.counts[path.split("?")[0]] = self.counts.get(path.split("?")[0], 0) + 1
                value = await route(platform, "quant", wire["method"], path, self.workspace, wire["body"])
                outcome = dict(status="ok", value=value)
            output = self.exchange("reply", reply=dict(scope=req["scope"], id=req["id"], outcome=outcome))
            assert output["ok"], output
            queue.extend(output["requests"])
        assert not output["unknown"], output["unknown"]
        return output

    async def op(self, platform, op, **body):
        out = self.exchange(op, **body)
        assert out["ok"], out
        return await self.drain(platform, out)

    def frame(self):
        out = self.exchange("frame")
        assert out["ok"] and out["shapes"] > 15, out
        self.frames.append(out["shapes"])
        return out

    def close(self):
        self.process.stdin.close()
        assert self.process.wait(timeout=10) == 0


def revision(detail):
    return dict(expectedVersion=detail["version"], expectedProjectDigest=detail["projectDigest"])


@pytest.mark.skipif(not SESSION, reason="build native Quant session example first")
def test_quant_native_real_workspace_product_slice(tmp_path: Path):
    async def scenario():
        async with real_modules(tmp_path, "quant") as platform:
            ws = await platform.workspace("Native Quant disposable")
            native = Native(ws, "quant-native-panel")
            try:
                home = await native.op(platform, "mount", scope=native.scope, state={"sideSize": 220, "opaqueFuture": {"x": 1}})
                assert home["feed"]["home"]["workspaceId"] == ws
                assert any(p["id"] == "strategy_ma_cross" for p in home["feed"]["presets"])
                native.frame()

                created = {}
                for kind in ("signal", "allocation", "strategy", "notebook"):
                    outcome = await native.op(platform, "submit", command=dict(
                        type="create_object", kind=kind, name=f"Native {kind}", folder=None,
                        preset="strategy_ma_cross" if kind == "strategy" else None, copy_of=None))
                    assert not outcome["panelError"], (kind, outcome["panelError"])
                    detail = outcome["feed"]["detail"]
                    assert detail["kind"] == kind and detail["workspaceId"] == ws and detail["version"] == 1
                    assert outcome["state"]["objectId"] == detail["objectId"]
                    assert outcome["state"]["sideSize"] == 220
                    created[kind] = detail
                    native.frame()

                # Persisted cell CRUD through the original typed worker, not a shadow store.
                notebook = created["notebook"]
                view = await native.op(platform, "read_part", part="notebook")
                assert view["feed"]["object_part"]["objectId"] == notebook["objectId"]
                native.frame()
                added = await native.op(platform, "submit", command=dict(
                    type="add_cell", object_id=notebook["objectId"], revision=revision(notebook),
                    cell_type="markdown", source="Native test note"))
                assert not added["panelError"], added["panelError"]
                detail = added["feed"]["detail"]
                assert detail["version"] > notebook["version"]
                cells = await native.op(platform, "read_part", part="notebook")
                cell = next(c for c in cells["feed"]["object_part"]["cells"] if c.get("source") == "Native test note")
                assert cell["cellType"] == "markdown"
                replaced = await native.op(platform, "submit", command=dict(
                    type="replace_cell", object_id=notebook["objectId"], revision=revision(detail),
                    cell_id=cell["cellId"], source="Edited by native controller"))
                assert not replaced["panelError"], replaced["panelError"]
                checked = await platform.call("quant.read_object", {"objectId": notebook["objectId"], "part":"notebook"}, workspace=ws)
                assert any(c.get("source") == "Edited by native controller" for c in checked["cells"])
                native.frame()

                # Authoritative object directory / version guarded editable research.
                directory = await native.op(platform, "navigate", target="objects")
                assert {r["kind"] for r in directory["feed"]["objects"]} == set(created)
                native.frame()
                signal_id = created["signal"]["objectId"]
                opened = await native.op(platform, "navigate", target="object:" + signal_id)
                detail = opened["feed"]["detail"]
                assert detail["objectId"] == signal_id
                changed = await native.op(platform, "submit", command=dict(
                    type="update_object", object_id=signal_id, revision=revision(detail),
                    patch=dict(name="Native formula revision")))
                assert not changed["panelError"], changed["panelError"]
                detail = changed["feed"]["detail"]
                assert detail["name"] == "Native formula revision" and detail["version"] > 1
                moved = await native.op(platform, "submit", command=dict(
                    type="move_object", object_id=signal_id, revision=revision(detail), folder="Native research"))
                assert not moved["panelError"], moved["panelError"]
                detail = moved["feed"]["detail"]
                assert detail["folder"] == "Native research"
                validation = await native.op(platform, "submit", command=dict(
                    type="validate_object", object_id=signal_id, mode="formula", text="CSRank($close / Ref($close, 20) - 1)"))
                assert validation["feed"]["validation"]["valid"] is True
                formula = "CSRank($close / Ref($close, 20) - 1)"
                updated = await native.op(platform, "submit", command=dict(
                    type="update_object", object_id=signal_id, revision=revision(detail), patch=dict(formula=formula)))
                assert not updated["panelError"], updated["panelError"]
                detail = updated["feed"]["detail"]
                assert detail["settings"]["formula"] == formula
                source = await native.op(platform, "read_part", part="options")
                assert source["feed"]["object_part"]["objectId"] == signal_id
                native.frame()

                # A real stale version race is rejected by the original worker.
                old = detail
                other = await platform.call("quant.update_object", {"objectId": signal_id, "name": "Original edit",
                            "expectedVersion": old["version"], "expectedProjectDigest": old["projectDigest"]}, workspace=ws)
                failed = await native.op(platform, "submit", command=dict(type="update_object",
                    object_id=signal_id, revision=revision(old), patch=dict(name="Must not overwrite")))
                assert "conflict" in failed["panelError"].lower(), failed
                actual = await platform.call("quant.read_object", {"objectId": signal_id}, workspace=ws)
                assert actual["name"] == "Original edit" and actual["version"] == other["version"]
                refreshed = await native.op(platform, "refresh")
                assert refreshed["feed"]["detail"]["name"] == "Original edit"

                copied = await native.op(platform, "submit", command=dict(type="create_object", kind="signal",
                          name="Disposable duplicate", folder=None, preset=None, copy_of=signal_id))
                dup = copied["feed"]["detail"]["objectId"]
                assert dup != signal_id
                deleted = await native.op(platform, "submit", command=dict(type="delete_object", object_id=dup))
                assert not deleted["panelError"] and all(x["objectId"] != dup for x in deleted["feed"]["objects"])
                native.frame()

                lib = await native.op(platform, "navigate", target="library")
                assert lib["feed"]["library"] is not None
                native.frame()
                packages = await native.op(platform, "navigate", target="packages")
                assert packages["feed"]["packages"] is not None
                native.frame()

                # Real v6 workspace save/copy, original /workspace/adopt, no duplicated persistence logic.
                strategy_id = created["strategy"]["objectId"]
                view = await native.op(platform, "navigate", target="object:" + strategy_id)
                saved_state = view["state"]
                assert saved_state["opaqueFuture"] == {"x":1}
                await platform.call("platform.workspace.save", {
                    "name": "Native Quant disposable",
                    "workspace": window_state({"id":"q1", "kind":"module:quant", "state": saved_state})}, workspace=ws)
                copied_ws = await platform.call("platform.workspace.copy", {"workspaceId": ws})
                await platform.call("platform.workspace.open", {"snapshotId": copied_ws["snapshotId"]})
                copy_native = Native(copied_ws["workspaceId"], "quant-copy", 2)
                try:
                    restored = await copy_native.op(platform, "mount", scope=copy_native.scope, state=saved_state)
                    adopted_id = restored["state"]["objectId"]
                    assert adopted_id != strategy_id
                    assert restored["feed"]["detail"]["workspaceId"] == copy_native.workspace
                    assert restored["state"]["opaqueFuture"] == {"x":1}
                    copy_native.frame()
                    original = await platform.call("quant.read_object", {"objectId": strategy_id}, workspace=ws)
                    assert original["workspaceId"] == ws
                finally:
                    copy_native.close()
                assert len(native.frames) >= 9 and all(n > 15 for n in native.frames)
                print("QUANT_REAL_WORKFLOW", json.dumps(dict(actions=native.counts, frames=native.frames), sort_keys=True))
            finally:
                native.close()

    run(scenario())


@pytest.mark.skipif(not SESSION, reason="build native Quant session example first")
def test_quant_native_original_task_ref_and_terminal_failure(tmp_path: Path):
    """Original task action, not a mock final run or an invented completion.
    This fixture does not offer Quant's full research data requirements.
    A cache-only missing-input outcome must be reported, not as a successful run.
    """
    async def scenario():
        async with real_modules(tmp_path, "quant") as platform:
            ws = await platform.workspace("Native run task fixture")
            native = Native(ws, "native-task-panel")
            try:
                await native.op(platform, "mount", scope=native.scope, state={})
                started = await native.op(platform, "submit", command=dict(
                    type="create_object", kind="strategy", name="Native cached task",
                    folder=None, preset="strategy_ma_cross", copy_of=None))
                obj = started["feed"]["detail"]
                # Actual supported validation against original Python strategy.
                axes = [{"name":"fast", "values":[5,10]}]
                validated = await native.op(platform, "submit", command=dict(
                    type="validate_sweep", object_id=obj["objectId"], axes=axes))
                assert validated["feed"]["validation"]["valid"] is True, validated["panelError"]

                # The repository fixture Market intentionally lacks usable strategy
                # research inputs. No real provider fills, credits or package
                # installs are authorized by this test.
                out = await native.op(platform, "submit", command=dict(
                    type="start_run", object_id=obj["objectId"], cache_only=True))
                assert len(native.task_refs)==1
                task_id=native.task_refs[0]
                for _ in range(80):
                    if out["activeTask"] is None:
                        break
                    await asyncio.sleep(0.05)
                    out = await native.op(platform, "poll_task")
                assert out["activeTask"] is None, out
                actual = await platform.call("platform.tasks.get", {"taskId":task_id}, workspace=ws)
                assert actual["taskId"]==task_id and actual["module"]=="quant" and actual["action"]=="quant.start_run"
                assert actual["state"] in ("failed","cancelled"), actual
                assert out["feed"]["last_task"]["taskId"]==task_id
                assert out["feed"]["last_task"]["state"]==actual["state"]
                assert out["target"]["type"]=="object"  # failed task is not a run receipt
                native.frame()
                print("QUANT_REAL_TASK", json.dumps(dict(actualState=actual["state"],
                    error=actual.get("error",{}).get("code"), taskCalls=native.counts), sort_keys=True))
            finally:
                native.close()
    run(scenario())


def synthetic_market_root(tmp_path: Path, *, point_in_time=False):
    """Real original Market on deterministic local histories, no provider egress."""
    from tests.platform.test_quant_market import modules_root
    root = modules_root(tmp_path)
    # Extend a disposable copy of the original replay Market fixture with six
    # synthetic instruments. No original module/fixture file is changed.
    replay = root / "localmarket" / "backend" / "entry.py"
    source = replay.read_text()
    marker = '        async def history(source_id, target, kind, timeframe, price_basis, start, end, archive=None):'
    assert source.count(marker) == 1
    source = source.replace(marker, """
        for i in range(6):
            symbol = "FQNT" + chr(65+i)
            self.identity.upsert_listings("US", [{"code":symbol,"assetClass":"equity",
                "securityType":"common_stock","mic":"XNYS","currency":"USD"}], source="nasdaqtrader")
            day = np.arange(len(spy_open), dtype=float)
            p = 100. + day * (0.04 + i*.009) + (1+i*.17) * np.sin(day/(5.+i) + i)
            histories[symbol] = ({"time":spy_open,"close_time":spy_close,
                "open":p*.999,"high":p*1.003,"low":p*.997,"close":p,
                "volume":10000.+day*(i+1)}, [])
""" + marker)
    if point_in_time:
        # Explicit historical listing start for point-in-time CSV resolution.
        source=source.replace('"securityType":"common_stock","mic":"XNYS","currency":"USD"}], source="nasdaqtrader")',
            '"securityType":"common_stock","mic":"XNYS","currency":"USD","codeFrom":int(spy_open[0])}], source="nasdaqtrader")')
    replay.write_text(source)
    return root, ["US:FQNT" + chr(65+i) for i in range(6)]


@pytest.mark.skipif(not SESSION, reason="build native Quant session example first")
def test_quant_native_cached_signal_and_original_report(tmp_path: Path):
    root, symbols = synthetic_market_root(tmp_path)

    async def scenario():
        async with real_modules(tmp_path, "quant", root=root) as platform:
            ws = await platform.workspace("Native signal fixture")
            for symbol in symbols:
                cached = await platform.call("market.read_data", {
                    "symbols":[symbol], "timeframe":"1d", "start":"2025-01-01", "end":"2025-12-31",
                    "adjustment":"raw",
                }, workspace=ws)
                assert len(cached["rows"]) > 100  # public action has a bounded first page
            native = Native(ws, "native-signal-panel")
            try:
                await native.op(platform, "mount", scope=native.scope, state={})
                out = await native.op(platform, "submit", command=dict(type="create_object",
                    kind="signal", name="Synthetic cached momentum", folder=None,
                    preset="signal_momentum_20d", copy_of=None))
                obj = out["feed"]["detail"]
                out = await native.op(platform, "submit", command=dict(type="update_object",
                    object_id=obj["objectId"], revision=revision(obj),
                    patch={"data":{"symbols":symbols,"timeframe":"1d","start":"2025-01-01",
                        "end":"2025-12-31","adjustment":"raw"},
                        "run":{"filters":{"halted":False,"excludeSt":False,"newListingDays":0,
                            "illiquidPercentile":0.0},"includeFunding":False,"includeStampDuty":False,
                            "enforcePriceLimits":False,"groups":3}}))
                assert not out["panelError"], out["panelError"]
                out = await native.op(platform, "submit", command=dict(type="start_run",
                    object_id=obj["objectId"],cache_only=True))
                assert len(native.task_refs) == 1
                task_id = native.task_refs[0]
                for _ in range(300):
                    if out["activeTask"] is None:
                        break
                    await asyncio.sleep(0.1)
                    out = await native.op(platform, "poll_task")
                assert out["activeTask"] is None
                actual = await platform.call("platform.tasks.get", {"taskId":task_id}, workspace=ws)
                print("QUANT_CACHED_SIGNAL_TASK", json.dumps({k:actual.get(k) for k in ("taskId","state","error","progress")}, sort_keys=True))
                assert actual["state"] == "completed", actual
                assert out["target"]["type"] == "run"
                run_id = actual["result"]["runId"]
                assert out["feed"]["run"]["runId"] == run_id
                assert out["feed"]["run"]["state"] == "completed"
                assert out["feed"]["run_part"]["runId"] == run_id
                original = await route(platform, "quant", "GET", f"/runs/{run_id}?part=results", ws)
                assert out["feed"]["run_part"] == original
                numeric_projection={"metrics":original["data"]["metrics"],"sections":{}}
                for part in ("ic","returns","turnover"):
                    numeric_projection["sections"][part]=original["data"]["sections"][part]
                (tmp_path/"signal-numeric-projection.json").write_text(json.dumps(numeric_projection,sort_keys=True))
                native.frame()
                table = await native.op(platform, "run_table", table="daily")
                assert table["feed"]["run_table"]
                native.frame()
                print("QUANT_CACHED_SIGNAL_REPORT", json.dumps({
                    "run":run_id,"task":task_id,"calls":native.counts,
                    "sections":list(original["data"]["sections"]),
                    "frames":native.frames,
                    "metrics":original["data"]["metrics"]}, sort_keys=True))
                # Publish this exact completed synthetic run to the original
                # disposable library and inspect point-in-time values.
                published=await native.op(platform,"submit",command=dict(type="publish_run",
                    run_id=run_id,cell=None,name="Native synthetic immutable momentum",note="fixture only",
                    request_id="native-synthetic-publish"))
                assert len(native.task_refs)==2
                pub_task=native.task_refs[-1]
                for _ in range(200):
                    if published["activeTask"] is None: break
                    await asyncio.sleep(0.1);published=await native.op(platform,"poll_task")
                assert published["activeTask"] is None
                actual_pub=await platform.call("platform.tasks.get",{"taskId":pub_task},workspace=ws)
                assert actual_pub["action"]=="quant.publish_snapshot" and actual_pub["state"]=="completed",actual_pub
                receipt=actual_pub["result"]
                assert published["feed"]["last_publication"]==receipt
                assert receipt["runId"]==run_id and receipt["kind"]=="signal" and receipt["rowCount"]>0
                assert published["target"]["type"]=="library"
                assert published["feed"]["library"]["selectedVersion"]["versionId"]==receipt["versionId"]
                q={"start":"2025-03-01","end":"2025-03-31","as_of":"2025-03-31T23:59:59Z"}
                page=await native.op(platform,"library_values",**q)
                expected=await platform.call("quant.read_library_values",{"versionId":receipt["versionId"],
                    "start":q["start"],"end":q["end"],"asOf":q["as_of"],"format":"rows","limit":100},workspace=ws)
                actual_page=page["feed"]["library_values"]
                assert actual_page==expected and actual_page["total"]>0 and actual_page["rows"]
                assert isinstance(actual_page["rows"][0],list)
                frame=native.frame()
                cursor=actual_page["nextCursor"];assert isinstance(cursor,str)
                foreign=native.exchange("library_values",start=q["start"],end=q["end"],
                    as_of="2025-03-30T23:59:59Z",cursor=cursor)
                assert not foreign["ok"] and not foreign["requests"]
                nxt=await native.op(platform,"library_values",**q,cursor=cursor)
                expected2=await platform.call("quant.read_library_values",{"versionId":receipt["versionId"],
                    "start":q["start"],"end":q["end"],"asOf":q["as_of"],"format":"rows","limit":100,
                    "cursor":cursor},workspace=ws)
                assert nxt["feed"]["library_values"]==expected2 and expected2["nextCursor"] is None
                assert len(actual_page["rows"])+len(expected2["rows"])==actual_page["total"]
                page2_frame=native.frame()
                selected=nxt["feed"]["library"]["selectedVersion"]
                assert selected["canRerun"] is True
                wrong=native.exchange("submit",command=dict(type="rerun_snapshot",item_id=receipt["itemId"],base_version_id="foreign",note=None,request_id="invalid"))
                assert not wrong["ok"] and not wrong["requests"]
                rerun=await native.op(platform,"submit",command=dict(type="rerun_snapshot",item_id=receipt["itemId"],base_version_id=receipt["versionId"],note="fixture exact rerun",request_id="native-fixture-rerun"))
                for _ in range(300):
                    if rerun["activeTask"] is None: break
                    await asyncio.sleep(.1);rerun=await native.op(platform,"poll_task")
                assert rerun["activeTask"] is None
                rr=await platform.call("platform.tasks.get",{"taskId":native.task_refs[-1]},workspace=ws)
                assert rr["state"]=="completed",rr
                rr_receipt=rr["result"]
                assert rerun["feed"]["last_publication"]==rr_receipt
                assert rr_receipt["itemId"]==receipt["itemId"] and rr_receipt["baseVersionId"]==receipt["versionId"] and rr_receipt["version"]==2 and rr_receipt["runId"]!=run_id
                assert rr_receipt["rowCount"]==receipt["rowCount"]
                wrong_compare=native.exchange("submit",command=dict(type="read_library_detail",item_id=rr_receipt["itemId"],version_id=rr_receipt["versionId"],part="summary",compare_to="sv_foreign",cursor=None))
                assert not wrong_compare["ok"] and not wrong_compare["requests"]
                compare=await native.op(platform,"submit",command=dict(type="read_library_detail",item_id=rr_receipt["itemId"],version_id=rr_receipt["versionId"],part="summary",compare_to=receipt["versionId"],cursor=None))
                original_compare=await platform.call("quant.read_library",{"itemId":rr_receipt["itemId"],"versionId":rr_receipt["versionId"],"part":"summary","compareTo":receipt["versionId"],"limit":100},workspace=ws)
                assert compare["feed"]["library_detail"]==original_compare
                assert original_compare["compare"]["rowCountDelta"]==0
                frozen=await native.op(platform,"submit",command=dict(type="read_library_detail",item_id=rr_receipt["itemId"],version_id=rr_receipt["versionId"],part="source",compare_to=None,cursor=None))
                source=await platform.call("quant.read_library",{"itemId":rr_receipt["itemId"],"versionId":rr_receipt["versionId"],"part":"source","limit":100},workspace=ws)
                assert frozen["feed"]["library_detail"]==source and isinstance(source["files"],list) and source["chars"]>=0
                frozen=await native.op(platform,"submit",command=dict(type="read_library_detail",item_id=rr_receipt["itemId"],version_id=rr_receipt["versionId"],part="report",compare_to=None,cursor=None))
                report=frozen["feed"]["library_detail"]
                assert report.get("file") or report.get("report")
                print("QUANT_NATIVE_LIBRARY_COMPARE",json.dumps(dict(compare=original_compare["compare"],sourceChars=source["chars"],reportMode="handoff" if report.get("file") else "inline",frame=native.frame()["shapes"]),sort_keys=True))
                print("QUANT_NATIVE_RERUN",json.dumps(rr_receipt,sort_keys=True))
                print("QUANT_NATIVE_PUBLICATION",json.dumps({"receipt":{k:receipt[k] for k in ("itemId","versionId","kind","rowCount","runId")},
                    "total":actual_page["total"],"pageSizes":[len(actual_page["rows"]),len(expected2["rows"])],
                    "firstRows":actual_page["rows"][:2],"frames":[frame["shapes"],page2_frame["shapes"]],"calls":native.counts},sort_keys=True))
            finally:
                native.close()
    run(scenario())



@pytest.mark.skipif(not SESSION, reason="build native Quant session example first")
def test_quant_native_workspace_import_original_snapshot(tmp_path: Path):
    root, symbols = synthetic_market_root(tmp_path, point_in_time=True)
    async def scenario():
        async with real_modules(tmp_path, "quant", root=root) as platform:
            ws = await platform.workspace("Native CSV import fixture")
            folder = await platform.call("platform.workspace.folder", {"workspaceId":ws},workspace=ws)
            workspace_path = Path(folder["path"])
            assert workspace_path.is_dir()
            (workspace_path/"fixture.csv").write_text("date,symbol,value\n2025-03-03,FQNTA,1.5\n2025-03-04,FQNTA,2.5\n2025-03-04,FQNTZ,3.5\n")
            native=Native(ws,"native-import-panel")
            async def finish(out):
                for _ in range(300):
                    if out["activeTask"] is None: break
                    await asyncio.sleep(.1);out=await native.op(platform,"poll_task")
                assert out["activeTask"] is None
                actual=await platform.call("platform.tasks.get",{"taskId":native.task_refs[-1]},workspace=ws)
                assert actual["state"]=="completed",actual
                return out,actual["result"]
            try:
                await native.op(platform,"mount",scope=native.scope,state={})
                await native.op(platform,"navigate",target="library")
                cfg=dict(kind="signal",filePath="fixture.csv",columns=dict(date="date",symbol="symbol",value="value"),marketHint="US",timingRule="closeAt",nonTradingDay="error")
                bad=native.exchange("submit",command=dict(type="preview_import",config=dict(cfg,filePath="../fixture.csv"),preview_id=None,cursor=None))
                assert not bad["ok"] and not bad["requests"]
                out=await native.op(platform,"submit",command=dict(type="preview_import",config=cfg,preview_id=None,cursor=None))
                out,preview=await finish(out)
                assert out["feed"]["import_preview"]==preview
                assert preview["counts"]["ambiguous"]==0 and preview["counts"]["unmatched"]==1
                assert preview["counts"]["matched"]==2
                key=preview["unmatched"][0]["rowKey"]
                assert preview["unmatched"][0]["input"]=="FQNTZ"
                unresolved=native.exchange("submit",command=dict(type="publish_import",preview_id=preview["previewId"],name="Native imported",note=None,resolutions={},request_id="unresolved"))
                assert not unresolved["ok"] and not unresolved["requests"]
                native.frame()
                wrong=native.exchange("submit",command=dict(type="publish_import",preview_id="imp_wrong",name="Native imported",note=None,resolutions={},request_id="bad"))
                assert not wrong["ok"] and not wrong["requests"]
                out=await native.op(platform,"submit",command=dict(type="publish_import",preview_id=preview["previewId"],name="Native imported",note="fixture only",resolutions={key:"skip"},request_id="native-fixture-import"))
                out,receipt=await finish(out)
                assert out["feed"]["last_publication"]==receipt and receipt["kind"]=="signal" and receipt["rowCount"]==2 and receipt["skippedRows"]==1
                selected=out["feed"]["library"]["selectedVersion"]
                assert selected["sourceKind"]=="import" and selected["canRerun"] is False
                native.frame()
                print("QUANT_NATIVE_CSV_IMPORT",json.dumps(dict(preview=preview["counts"],receipt=receipt,calls=native.counts,frames=native.frames),sort_keys=True))
                out=await native.op(platform,"submit",command=dict(type="create_object",kind="signal",name="Native upstream consumer",folder=None,preset="signal_momentum_20d",copy_of=None))
                consumer=out["feed"]["detail"]
                out=await native.op(platform,"submit",command=dict(type="update_object",object_id=consumer["objectId"],revision=revision(consumer),patch={"writeAsCode":True}))
                consumer=out["feed"]["detail"]
                def bind(vid,version=consumer):
                    return dict(type="update_object",object_id=version["objectId"],revision=revision(version),patch={"libraryInputs":{"upstream":vid}})
                unavailable=native.exchange("submit",command=bind(receipt["versionId"]))
                assert not unavailable["ok"] and not unavailable["requests"]
                out=await native.op(platform,"submit",command=dict(type="browse_binding_library",object_id=consumer["objectId"],query="Native imported",cursor=None,version_id=None))
                rows=out["feed"]["binding_library"]["items"]
                assert any(r["latestVersionId"]==receipt["versionId"] for r in rows)
                out=await native.op(platform,"submit",command=dict(type="browse_binding_library",object_id=consumer["objectId"],query="",cursor=None,version_id=receipt["versionId"]))
                assert out["feed"]["binding_library"]["selectedVersion"]["versionId"]==receipt["versionId"]
                wrong=native.exchange("submit",command=bind("sv_foreign"))
                assert not wrong["ok"] and not wrong["requests"]
                out=await native.op(platform,"submit",command=bind(receipt["versionId"]))
                bound=out["feed"]["detail"]
                assert bound["libraryInputs"]["upstream"]==receipt["versionId"]
                actual_bound=await platform.call("quant.read_object",{"objectId":bound["objectId"],"part":"summary"},workspace=ws)
                assert actual_bound["libraryInputs"]["upstream"]==receipt["versionId"]
                assert any(r.get("versionId")==receipt["versionId"] for r in actual_bound["refs"])
                native.frame()
                out=await native.op(platform,"submit",command=bind(None,bound))
                removed=out["feed"]["detail"]
                actual_unbound=await platform.call("quant.read_object",{"objectId":removed["objectId"],"part":"summary"},workspace=ws)
                assert not actual_unbound["libraryInputs"].get("upstream")
                assert not any(r.get("versionId")==receipt["versionId"] for r in actual_unbound["refs"])
                print("QUANT_NATIVE_UPSTREAM_BINDING",json.dumps(dict(version=receipt["versionId"],before=consumer["version"],bound=bound["version"],removed=removed["version"],refs=actual_bound["refs"],calls=native.counts),sort_keys=True))
                # Real original second static publication for exact factor replacement.
                (workspace_path/"fixture2.csv").write_text("date,symbol,value\n2025-03-03,FQNTA,2.5\n2025-03-04,FQNTA,3.5\n")
                await native.op(platform,"navigate",target="library")
                out=await native.op(platform,"submit",command=dict(type="preview_import",config=dict(cfg,filePath="fixture2.csv"),preview_id=None,cursor=None))
                out,preview2=await finish(out)
                out=await native.op(platform,"submit",command=dict(type="publish_import",preview_id=preview2["previewId"],name="Native imported second",note=None,resolutions={},request_id="native-fixture-import-two"))
                out,receipt2=await finish(out)
                v1,v2=receipt["versionId"],receipt2["versionId"]
                # Original Multi-factor settings + indexed refs, inspect and replace without changing unrelated settings.
                out=await native.op(platform,"submit",command=dict(type="create_object",kind="signal",name="Native multi-factor",folder=None,preset="signal_momentum_20d",copy_of=None))
                row=out["feed"]["detail"];oid=row["objectId"]
                out=await native.op(platform,"submit",command=dict(type="update_object",object_id=oid,revision=revision(row),patch={"mode":"multi_factor"}))
                row=out["feed"]["detail"]
                out=await native.op(platform,"submit",command=dict(type="update_object",object_id=oid,revision=revision(row),patch={"params":{"weighting":"rolling_icir","window":31,"minValidDays":15,"negativeIc":"clip_zero","minCoverage":0.65,"postScale":"rank"},"data":{"symbols":["US:FQNTA"],"timeframe":"1d","start":"2025-01-01","end":"2025-12-31","adjustment":"raw"}}))
                row=out["feed"]["detail"]; original_params=dict(row["settings"]["params"])
                def edit(row,old,new):
                    return dict(type="signal_factor_edit",object_id=oid,revision=revision(row),old_version_id=old,new_version_id=new,params=None)
                def inspect(version):
                    return dict(type="browse_binding_library",object_id=oid,kind="signal",query="",cursor=None,version_id=version)
                def check_preflight(row):
                    return dict(type="signal_input_preflight",object_id=oid,revision=revision(row))
                bad=native.exchange("submit",command=edit(row,None,v1))
                assert not bad["ok"] and not bad["requests"]
                out=await native.op(platform,"submit",command=check_preflight(row))
                direct=await platform.call("quant.validate_object",{"objectId":oid,"mode":"signal_inputs"},workspace=ws)
                assert out["feed"]["signal_preflight"]==direct and not direct["valid"]
                out=await native.op(platform,"submit",command=inspect(v1))
                out=await native.op(platform,"submit",command=edit(row,None,v1));row=out["feed"]["detail"]
                assert [r["versionId"] for r in row["settings"]["params"]["inputs"]]==[v1]
                assert any(r["bindingKind"]=="multi_factor:0" and r["versionId"]==v1 for r in row["refs"])
                bad=native.exchange("submit",command=edit(row,None,v1))
                assert not bad["ok"] and not bad["requests"]
                out=await native.op(platform,"submit",command=inspect(v2))
                out=await native.op(platform,"submit",command=edit(row,v1,v2));row=out["feed"]["detail"]
                assert [r["versionId"] for r in row["settings"]["params"]["inputs"]]==[v2]
                assert any(r["bindingKind"]=="multi_factor:0" and r["versionId"]==v2 for r in row["refs"])
                out=await native.op(platform,"submit",command=check_preflight(row))
                direct=await platform.call("quant.validate_object",{"objectId":oid,"mode":"signal_inputs"},workspace=ws)
                assert out["feed"]["signal_preflight"]==direct
                native.frame()
                out=await native.op(platform,"submit",command=edit(row,v2,None));row=out["feed"]["detail"]
                assert row["settings"]["params"]==original_params
                assert not any(r["bindingKind"].startswith("multi_factor:") for r in row["refs"])
                # Original Tabular ML named inputs, parameters and local preflight; no model training.
                out=await native.op(platform,"submit",command=dict(type="update_object",object_id=oid,revision=revision(row),patch={"mode":"tabular_ml"}))
                row=out["feed"]["detail"]
                out=await native.op(platform,"submit",command=dict(type="update_object",object_id=oid,revision=revision(row),patch={"params":{"algorithm":"ridge","featureSet":"library","seed":19,"trainBars":65,"valBars":10,"testBars":15,"stepBars":12,"expanding":True,"hyperparams":{"alpha":0.75}}}))
                row=out["feed"]["detail"]
                out=await native.op(platform,"submit",command=inspect(v2))
                out=await native.op(platform,"submit",command=dict(type="update_object",object_id=oid,revision=revision(row),patch={"libraryInputs":{"factor":v2}}))
                row=out["feed"]["detail"]
                assert row["libraryInputs"]["factor"]==v2 and any(r["bindingKind"]=="libraryInput:factor" and r["versionId"]==v2 for r in row["refs"])
                assert row["settings"]["params"]["algorithm"]=="ridge" and row["settings"]["params"]["stepBars"]==12
                out=await native.op(platform,"submit",command=check_preflight(row))
                direct=await platform.call("quant.validate_object",{"objectId":oid,"mode":"signal_inputs"},workspace=ws)
                assert out["feed"]["signal_preflight"]==direct
                assert direct["minRequiredBars"] > 65
                native.frame()
                out=await native.op(platform,"submit",command=dict(type="update_object",object_id=oid,revision=revision(row),patch={"libraryInputs":{"factor":None}}))
                row=out["feed"]["detail"]
                assert not row["libraryInputs"].get("factor") and not any(r["bindingKind"]=="libraryInput:factor" for r in row["refs"])
                actual=await platform.call("quant.read_object",{"objectId":oid,"part":"summary"},workspace=ws)
                assert actual["settings"]==row["settings"]
                print("QUANT_NATIVE_STRUCTURED_SIGNAL",json.dumps({"factorAddReplaceRemove":True,"mlNamedBindRemove":True,"originalPreflight":direct,"tasks":len(native.task_refs),"frames":native.frames},sort_keys=True))
            finally:
                native.close()
    run(scenario())


@pytest.mark.skipif(not SESSION, reason="build native Quant session example first")
def test_quant_native_cached_strategy_original_rust_engine(tmp_path: Path):
    """Actual original strategy adapter + built Rust/PyO3 core on synthetic bars."""
    from modules.quant.native.strategy_engine.native_bridge import load_rust_engine, compute_local_source_hash
    try:
        engine = load_rust_engine()
    except ModuleNotFoundError:
        pytest.skip("build original Quant engine extension first")
    assert engine.abi_version() == 2 and engine.source_hash() == compute_local_source_hash()
    root, symbols = synthetic_market_root(tmp_path)
    async def scenario():
        async with real_modules(tmp_path, "quant", root=root) as platform:
            ws = await platform.workspace("Native strategy fixture")
            symbol=symbols[0]
            cached = await platform.call("market.read_data", {
                "symbols":[symbol],"timeframe":"1d","start":"2025-01-01","end":"2025-12-31","adjustment":"raw"
            },workspace=ws)
            assert len(cached["rows"])>100
            native=Native(ws,"native-strategy-panel")
            try:
                await native.op(platform,"mount",scope=native.scope,state={})
                out=await native.op(platform,"submit",command=dict(type="create_object",kind="strategy",
                    name="Synthetic cached crossover",folder=None,preset="strategy_ma_cross",copy_of=None))
                obj=out["feed"]["detail"]
                out=await native.op(platform,"submit",command=dict(type="update_object",object_id=obj["objectId"],
                    revision=revision(obj),patch={"data":{"symbols":[symbol],"timeframe":"1d",
                        "start":"2025-01-01","end":"2025-12-31","adjustment":"raw"},
                        "params":{"fast":5,"slow":20},"run":{"benchmark":{"kind":"hold"},
                        "riskFree":{"basis":"zero"}}}))
                assert not out["panelError"],out["panelError"]
                out=await native.op(platform,"submit",command=dict(type="start_run",object_id=obj["objectId"],cache_only=True))
                assert len(native.task_refs)==1
                task_id=native.task_refs[0]
                for _ in range(400):
                    if out["activeTask"] is None: break
                    await asyncio.sleep(0.1)
                    out=await native.op(platform,"poll_task")
                assert out["activeTask"] is None
                actual=await platform.call("platform.tasks.get",{"taskId":task_id},workspace=ws)
                print("QUANT_CACHED_STRATEGY_TASK",json.dumps({k:actual.get(k) for k in ("taskId","state","error","progress")},sort_keys=True))
                assert actual["state"]=="completed",actual
                run_id=actual["result"]["runId"]
                assert out["target"]["type"]=="run" and out["feed"]["run"]["runId"]==run_id
                original=await route(platform,"quant","GET",f"/runs/{run_id}?part=results",ws)
                assert out["feed"]["run_part"]==original
                assert original["data"]
                native.frame()
                for table in ("orders","trades"):
                    out=await native.op(platform,"run_table",table=table)
                    assert out["feed"]["run_table"]
                    native.frame()
                print("QUANT_CACHED_STRATEGY_REPORT",json.dumps({"run":run_id,"task":task_id,
                    "engineBuildId":engine.engine_build_id(),"sourceHash":engine.source_hash(),
                    "calls":native.counts,"metrics":actual["result"]["metrics"],
                    "frames":native.frames},sort_keys=True))
                # Actual original strategy parameter grid and lazy cell expansion.
                out=await native.op(platform,"navigate",target="object:"+obj["objectId"])
                axes=[{"name":"fast","values":[5,10]}]
                checked=await native.op(platform,"submit",command=dict(type="validate_sweep",object_id=obj["objectId"],axes=axes))
                assert checked["feed"]["validation"]["valid"] is True
                out=await native.op(platform,"submit",command=dict(type="start_sweep",object_id=obj["objectId"],
                    axes=axes,metric="sharpe",cache_only=True))
                assert len(native.task_refs)==2
                sweep_task=native.task_refs[-1]
                for _ in range(500):
                    if out["activeTask"] is None: break
                    await asyncio.sleep(0.1);out=await native.op(platform,"poll_task")
                assert out["activeTask"] is None
                actual_sweep=await platform.call("platform.tasks.get",{"taskId":sweep_task},workspace=ws)
                print("QUANT_SWEEP_TASK",json.dumps({k:actual_sweep.get(k) for k in ("taskId","state","error","progress")},sort_keys=True))
                assert actual_sweep["state"]=="completed",actual_sweep
                sweep_id=actual_sweep["result"]["runId"]
                sweep_grid=await route(platform,"quant","GET",f"/runs/{sweep_id}?part=sweep",ws)
                assert out["feed"]["run_part"]==sweep_grid
                cells=sweep_grid["data"]["cells"]
                assert len(cells)==2 and all(c["state"]=="completed" for c in cells)
                invalid=native.exchange("select_sweep_cell",cell=1000)
                assert not invalid["ok"] and not invalid["requests"]
                native.frame()
                chosen=cells[0]["index"]
                out=await native.op(platform,"select_sweep_cell",cell=chosen)
                assert out["target"]["cell"]==chosen
                assert out["feed"]["run"]["reportBuilt"] is False
                out=await native.op(platform,"submit",command=dict(type="expand_cell",run_id=sweep_id,cell=chosen))
                assert len(native.task_refs)==3
                expand_task=native.task_refs[-1]
                for _ in range(500):
                    if out["activeTask"] is None: break
                    await asyncio.sleep(0.1);out=await native.op(platform,"poll_task")
                assert out["activeTask"] is None
                actual_expand=await platform.call("platform.tasks.get",{"taskId":expand_task},workspace=ws)
                print("QUANT_SWEEP_EXPAND_TASK",json.dumps({k:actual_expand.get(k) for k in ("taskId","state","error","progress")},sort_keys=True))
                assert actual_expand["action"]=="quant.analyze_run" and actual_expand["state"]=="completed",actual_expand
                assert actual_expand["result"]["runId"]==sweep_id and actual_expand["result"]["cell"]==chosen
                assert out["feed"]["run"]["reportBuilt"] is True
                original_cell=await route(platform,"quant","GET",f"/runs/{sweep_id}?part=results&cell={chosen}",ws)
                assert out["feed"]["run_part"]==original_cell
                native.frame()
                print("QUANT_SWEEP_WORKFLOW",json.dumps({"run":sweep_id,"cell":chosen,
                    "states":[c["state"] for c in cells],"metrics":[c["metrics"] for c in cells],
                    "frames":native.frames,"calls":native.counts},sort_keys=True))
                out=await native.op(platform,"navigate",target="object:"+obj["objectId"])
                window={"windowType":"rolling","unit":"month","trainLength":3,"testLength":2}
                valid=await native.op(platform,"submit",command=dict(type="validate_walk",object_id=obj["objectId"],axes=axes,window=window))
                assert valid["feed"]["validation"]["valid"] is True,valid["panelError"]
                out=await native.op(platform,"submit",command=dict(type="start_walk",object_id=obj["objectId"],
                    axes=axes,window=window,pick_by="sharpe",cache_only=True))
                wf_task=native.task_refs[-1]
                for _ in range(600):
                    if out["activeTask"] is None: break
                    await asyncio.sleep(0.1);out=await native.op(platform,"poll_task")
                assert out["activeTask"] is None
                actual_wf=await platform.call("platform.tasks.get",{"taskId":wf_task},workspace=ws)
                print("QUANT_WALK_TASK",json.dumps({k:actual_wf.get(k) for k in ("taskId","state","error","progress")},sort_keys=True))
                assert actual_wf["state"]=="completed",actual_wf
                wf_id=actual_wf["result"]["runId"]
                wf=await route(platform,"quant","GET",f"/runs/{wf_id}?part=walk_forward",ws)
                assert out["feed"]["run_part"]==wf and len(wf["data"]["windows"])>=2 and len(wf["data"]["stitched"])>0
                native.frame()
                print("QUANT_WALK_WORKFLOW",json.dumps({"run":wf_id,"windows":len(wf["data"]["windows"]),
                    "stitchedPoints":len(wf["data"]["stitched"]),"frame":native.frames[-1]},sort_keys=True))
            finally:
                native.close()
    run(scenario())


@pytest.mark.skipif(not SESSION, reason="build native Quant session example first")
@pytest.mark.parametrize("alignment", ["daily","weekly"])
def test_quant_native_cached_allocation_original_optimizer(tmp_path: Path, alignment):
    """Original allocation solver and immutable report, on deterministic local data."""
    root, symbols=synthetic_market_root(tmp_path)
    async def scenario():
        async with real_modules(tmp_path,"quant",root=root) as platform:
            ws=await platform.workspace("Native allocation fixture")
            for symbol in symbols[:3]:
                cached=await platform.call("market.read_data",{"symbols":[symbol],"timeframe":"1d",
                    "start":"2025-01-01","end":"2025-12-31","adjustment":"raw"},workspace=ws)
                assert len(cached["rows"])>100
            native=Native(ws,"native-allocation-panel")
            try:
                await native.op(platform,"mount",scope=native.scope,state={})
                out=await native.op(platform,"submit",command=dict(type="create_object",kind="allocation",
                    name="Synthetic cached allocation",folder=None,preset="allocation_hrp",copy_of=None))
                obj=out["feed"]["detail"]
                out=await native.op(platform,"submit",command=dict(type="update_object",object_id=obj["objectId"],
                    revision=revision(obj),patch={"data":{"symbols":symbols[:3],"timeframe":"1d",
                        "start":"2025-01-01","end":"2025-12-31"},
                        "params":{"lookback":40,"frequency":"monthly","risk_free":"zero","benchmark":"","align":alignment if alignment=="weekly" else "auto"}}))
                assert not out["panelError"],out["panelError"]
                out=await native.op(platform,"submit",command=dict(type="start_run",object_id=obj["objectId"],cache_only=True))
                assert len(native.task_refs)==1
                task_id=native.task_refs[0]
                for _ in range(400):
                    if out["activeTask"] is None: break
                    await asyncio.sleep(0.1)
                    out=await native.op(platform,"poll_task")
                assert out["activeTask"] is None
                actual=await platform.call("platform.tasks.get",{"taskId":task_id},workspace=ws)
                print("QUANT_CACHED_ALLOCATION_TASK",json.dumps({k:actual.get(k) for k in ("taskId","state","error","progress")},sort_keys=True))
                assert actual["state"]=="completed",actual
                run_id=actual["result"]["runId"]
                assert out["target"]["type"]=="run" and out["feed"]["run"]["runId"]==run_id
                original=await route(platform,"quant","GET",f"/runs/{run_id}?part=results",ws)
                assert out["feed"]["run_part"]==original
                assert original["data"]["sections"]["summary"]["covarianceFrequency"]==alignment
                native.frame()
                table=await native.op(platform,"run_table",table="periods")
                assert table["feed"]["run_table"]
                native.frame()
                (tmp_path/"allocation-numeric-projection.json").write_text(json.dumps({"metrics":actual["result"]["metrics"],"sections":original["data"].get("sections",{}),"periods":table["feed"]["run_table"]},sort_keys=True))
                print("QUANT_CACHED_ALLOCATION_REPORT",json.dumps({"run":run_id,"task":task_id,
                    "calls":native.counts,"metrics":actual["result"]["metrics"],"frames":native.frames},sort_keys=True))
            finally:
                native.close()
    run(scenario())


@pytest.mark.skipif(not SESSION, reason="build native Quant session example first")
def test_quant_native_saved_notebook_original_kernel(tmp_path: Path):
    """Two persisted harmless cells, exact real Jupyter task receipts, retained variables, stop."""
    async def scenario():
        async with real_modules(tmp_path,"quant") as platform:
            ws=await platform.workspace("Native notebook fixture")
            native=Native(ws,"native-notebook-panel")
            try:
                await native.op(platform,"mount",scope=native.scope,state={})
                out=await native.op(platform,"submit",command=dict(type="create_object",kind="notebook",
                    name="Native kernel arithmetic",folder=None,preset=None,copy_of=None))
                obj=out["feed"]["detail"]; oid=obj["objectId"]
                assert out["feed"]["kernel"]["state"]=="stopped"
                native.frame()
                outputs=[]
                prior_session=None
                for number,source,expected in (
                    (1,'native_value = 7 * 6\nprint("native_notebook", native_value)',"native_notebook 42"),
                    (2,'print("retained", native_value + 1)',"retained 43"),
                ):
                    out=await native.op(platform,"submit",command=dict(type="add_cell",object_id=oid,
                        revision=revision(out["feed"]["detail"]),cell_type="code",source=source))
                    cell=next(c for c in out["feed"]["object_part"]["cells"] if c.get("source")==source)
                    cid=cell["cellId"]
                    out=await native.op(platform,"submit",command=dict(type="run_cell",object_id=oid,
                        cell_id=cid,timeout_seconds=30))
                    assert len(native.task_refs)==number
                    task_id=native.task_refs[-1]
                    for _ in range(400):
                        if out["activeTask"] is None: break
                        await asyncio.sleep(0.1)
                        out=await native.op(platform,"poll_task")
                    assert out["activeTask"] is None,out
                    actual=await platform.call("platform.tasks.get",{"taskId":task_id},workspace=ws)
                    print("QUANT_NOTEBOOK_TASK",json.dumps({k:actual.get(k) for k in ("taskId","state","error","progress","result")},sort_keys=True))
                    assert actual["action"]=="quant.run_cell",actual
                    # Preserve the original isolation boundary. In restricted Linux
                    # environments ZeroMQ cannot discover network interfaces, so the
                    # genuine original Jupyter startup may be refused before any code.
                    # No replacement runtime or policy bypass is used.
                    error=actual.get("error") or {}
                    stderr=(error.get("details") or {}).get("stderr","")
                    if (number==1 and actual["state"]=="failed" and error.get("code")=="unavailable"
                            and error.get("execution")=="not_started" and error.get("effects")=="none"
                            and "Operation not permitted" in stderr and "ip_resolver.cpp" in stderr):
                        assert out["feed"]["last_task"]["taskId"]==task_id
                        assert out["feed"]["last_task"]["state"]=="failed"
                        assert out["feed"]["last_cell_result"] is None
                        assert out["target"]["type"]=="object"
                        persisted=await platform.call("quant.read_object",{"objectId":oid,"part":"notebook"},workspace=ws)
                        saved=next(c for c in persisted["cells"] if c["cellId"]==cid)
                        assert expected not in json.dumps(saved.get("outputs"))
                        native.frame()
                        print("QUANT_NOTEBOOK_ENV_BLOCK",json.dumps({"state":actual["state"],"execution":error["execution"],
                            "effects":error["effects"],"calls":native.counts,"frames":native.frames},sort_keys=True))
                        pytest.skip("Original Jupyter kernel transport refused by restricted Linux process environment; verified no execution or fabricated outputs")
                    assert actual["state"]=="completed",actual
                    result=actual["result"]
                    assert result["status"]=="ok" and result["saved"] is True
                    assert out["feed"]["last_cell_result"]==result
                    assert out["target"]["type"]=="object"
                    assert expected in json.dumps(result["outputs"])
                    persisted=await platform.call("quant.read_object",{"objectId":oid,"part":"notebook"},workspace=ws)
                    saved=next(c for c in persisted["cells"] if c["cellId"]==cid)
                    assert expected in json.dumps(saved["outputs"])
                    assert out["feed"]["kernel"]["state"]=="idle"
                    assert result["sessionId"]==out["feed"]["kernel"]["sessionId"]
                    if prior_session is not None: assert result["sessionId"]==prior_session
                    prior_session=result["sessionId"];outputs.append(expected)
                    native.frame()
                actual_kernel=await platform.call("quant.read_object",{"objectId":oid,"part":"kernel"},workspace=ws)
                assert any(v["name"]=="native_value" for v in actual_kernel["variables"])
                wrong=native.exchange("submit",command=dict(type="control_kernel",object_id=oid,
                    session_id="foreign",execution_id=None,op="stop"))
                assert not wrong["ok"] and not wrong["requests"]
                out=await native.op(platform,"submit",command=dict(type="control_kernel",object_id=oid,
                    session_id=prior_session,execution_id=None,op="stop"))
                assert out["feed"]["kernel"]["state"]=="stopped"
                assert not out["feed"]["kernel"]["variables"]
                native.frame()
                print("QUANT_NOTEBOOK_WORKFLOW",json.dumps({"calls":native.counts,
                    "frames":native.frames,"outputs":outputs,"sessionRetained":True,"stopped":True},sort_keys=True))
            finally:
                native.close()
    run(scenario())


@pytest.mark.skipif(not SESSION, reason="build native Quant session example first")
def test_quant_native_rank_backend_in_actual_signal_worker(tmp_path: Path):
    """Actual original code-Signal child asserts its backend ABI/source before ranking."""
    from modules.quant.native import metrics as metrics
    if metrics.rank_backend()!="rust":
        pytest.skip("build native Quant rank extension first")
    expected=metrics._rank_core.source_hash()
    abi=metrics._rank_core.abi_version()
    from modules.quant.native.rank_core import provenance
    expected_provenance=provenance()
    root,symbols=synthetic_market_root(tmp_path)
    async def scenario():
        async with real_modules(tmp_path,"quant",root=root) as platform:
            ws=await platform.workspace("Native rank provenance fixture")
            worker_pid=platform.process("quant").process.pid
            assert worker_pid>0
            for symbol in symbols:
                cached=await platform.call("market.read_data",{"symbols":[symbol],"timeframe":"1d",
                    "start":"2025-01-01","end":"2025-12-31","adjustment":"raw"},workspace=ws)
                assert len(cached["rows"])>100
            # Test-only harmless research code. Original worker must import the
            # same native module as its built-in formula/rank paths. No service,
            # network, file writes, or altered execution isolation.
            code=f"""import pandas as pd
import numpy as np
from quant.native import metrics as rank_metrics
from quant.native.rank_core import provenance
from quant.native.signal_engine import generators as generators

def compute(data):
    assert rank_metrics.rank_backend() == "rust"
    assert provenance() == {expected_provenance!r}
    assert generators._combiner_core is rank_metrics._rank_core
    # Prove this actual isolated child takes the ordinary native combiner,
    # not only the parent extension import or original NumPy fallback.
    f = np.arange(2*5*3,dtype=float).reshape(2,5,3)
    ic = np.full((5,2), 0.25)
    eligible = np.ones((5,3), dtype=bool)
    close = np.arange(5, dtype=np.int64)
    def deny_fallback(*args, **kwargs):
        raise AssertionError("unexpected original combiner fallback")
    previous = generators._python_combine_factor_domain
    generators._python_combine_factor_domain = deny_fallback
    try:
        weights, values = generators._combine_factor_domain(f,ic,eligible,close,None,
            lag=1,win=2,min_days=1,weighting="rolling_ic",negative_ic="allow_flip",cov_thresh=0.3)
        np.testing.assert_array_equal(weights[1:],np.full((4,2),0.5))
        np.testing.assert_array_equal(values[1:],(f[0,1:]+f[1,1:])/2)
    finally:
        generators._python_combine_factor_domain = previous
    assert rank_metrics._rank_core.abi_version() == {abi!r}
    assert rank_metrics._rank_core.source_hash() == {expected!r}
    original = data.close.to_numpy(dtype=float)
    ones = np.ones_like(original)
    transformed = rank_metrics._rank_core.economic_prices(original, original, ones, ones, ones)[0]
    np.testing.assert_array_equal(original, transformed)
    frame = data.close.pct_change(5)
    ranked = rank_metrics.rank_rows(frame.to_numpy())
    return pd.DataFrame(ranked, index=frame.index, columns=frame.columns)
"""
            obj=await platform.call("quant.create_object",{"kind":"signal","mode":"code",
                "name":"Native rank child provenance", "code":code,
                "data":{"symbols":symbols,"timeframe":"1d","start":"2025-01-01","end":"2025-12-31","adjustment":"raw"},
                "run":{"filters":{"halted":False,"excludeSt":False,"newListingDays":0,"illiquidPercentile":0.0},
                    "includeFunding":False,"includeStampDuty":False,"enforcePriceLimits":False,"groups":3}},workspace=ws)
            native=Native(ws,"native-rank-provenance")
            try:
                await native.op(platform,"mount",scope=native.scope,state={})
                out=await native.op(platform,"navigate",target="object:"+obj["objectId"])
                out=await native.op(platform,"submit",command=dict(type="start_run",object_id=obj["objectId"],cache_only=True))
                task_id=native.task_refs[-1]
                for _ in range(300):
                    if out["activeTask"] is None: break
                    await asyncio.sleep(0.1);out=await native.op(platform,"poll_task")
                assert out["activeTask"] is None
                task=await platform.call("platform.tasks.get",{"taskId":task_id},workspace=ws)
                print("QUANT_RANK_WORKER_TASK",json.dumps({k:task.get(k) for k in ("taskId","state","error","progress")},sort_keys=True))
                assert task["state"]=="completed",task
                assert task["result"]["objectId"]==obj["objectId"]
                run_id=task["result"]["runId"]
                assert out["feed"]["run_part"]==await route(platform,"quant","GET",f"/runs/{run_id}?part=results",ws)
                native.frame()
                print("QUANT_RANK_WORKER_PROOF",json.dumps({"abi":abi,"sourceHash":expected,
                    "actualRunId":run_id,"workerPid":worker_pid,"frame":native.frames[-1],"provenance":expected_provenance,"metrics":task["result"]["metrics"]},sort_keys=True))
            finally:
                native.close()
    run(scenario())

@pytest.mark.skipif(not SESSION, reason="build native Quant session example first")
def test_quant_native_holdings_backend_in_actual_allocation_worker(tmp_path: Path):
    """The real isolated code-allocation child executes native holding, group attribution and weekly temporal preparation."""
    from modules.quant.native import allocation_holdings as H
    if H._hold_rows_core is None:
        pytest.skip("build native Quant rank extension first")
    expected=H._hold_rows_core.source_hash()
    abi=H._hold_rows_core.abi_version()
    root,symbols=synthetic_market_root(tmp_path)
    async def scenario():
        async with real_modules(tmp_path,"quant",root=root) as platform:
            ws=await platform.workspace("Native holding provenance fixture")
            for symbol in symbols[:3]:
                cached=await platform.call("market.read_data",{"symbols":[symbol],"timeframe":"1d",
                    "start":"2025-01-01","end":"2025-12-31","adjustment":"raw"},workspace=ws)
                assert len(cached["rows"])>100
            # Harmless synthetic code fixture inside the original code worker.
            # Reject Python fallback in every normal book update after loading
            # the original module. No file/network effects or isolation changes.
            code=f"""import pandas as pd
import numpy as np
from quant.native import allocation_holdings as holding
from quant.native import allocation_results as attribution
from quant.native import allocation_prices as temporal
assert holding._hold_rows_core.abi_version() == {abi!r}
assert holding._hold_rows_core.source_hash() == {expected!r}
assert attribution._attribution_core.abi_version() == {abi!r}
assert attribution._attribution_core.source_hash() == {expected!r}
assert temporal._temporal_core.abi_version() == {abi!r}
assert temporal._temporal_core.source_hash() == {expected!r}
def fail_fallback(*args, **kwargs):
    raise AssertionError("Unexpected Python fallback for ordinary synthetic holdings")
holding._python_hold_rows = fail_fallback
attribution._python_link_attribution = fail_fallback
attribution._python_group_attribution_inputs = fail_fallback
temporal._python_period_returns = fail_fallback

def weights(returns_window, prev_weights, ctx=None):
    result = holding.hold_period([1.2,-0.3], [[0.01,0.02]], borrow_pct=10.0,
        margin_interest_pct=20.0, year_frac=.01, return_borrow=True, return_margin=True)
    np.testing.assert_allclose(result[1], [0.0053], atol=1e-14)
    np.testing.assert_allclose(result[3], [0.0003], atol=1e-14)
    np.testing.assert_allclose(result[4], [0.0004], atol=1e-14)
    raw = np.arange(len(returns_window.columns), 0, -1, dtype=float)
    return pd.Series(raw/raw.sum(), index=returns_window.columns)
"""
            obj=await platform.call("quant.create_object",{"kind":"allocation","mode":"code",
                "name":"Native holdings child provenance","code":code,
                "data":{"symbols":symbols[:3],"timeframe":"1d","start":"2025-01-01","end":"2025-12-31"},
                "params":{"lookback":40,"frequency":"monthly","risk_free":"zero","benchmark":"","align":"weekly"}},workspace=ws)
            native=Native(ws,"native-holdings-provenance")
            try:
                await native.op(platform,"mount",scope=native.scope,state={})
                await native.op(platform,"navigate",target="object:"+obj["objectId"])
                out=await native.op(platform,"submit",command=dict(type="start_run",object_id=obj["objectId"],cache_only=True))
                for _ in range(400):
                    if out["activeTask"] is None: break
                    await asyncio.sleep(.1);out=await native.op(platform,"poll_task")
                assert out["activeTask"] is None
                task=await platform.call("platform.tasks.get",{"taskId":native.task_refs[-1]},workspace=ws)
                assert task["state"]=="completed",task
                assert task["result"]["metrics"]
                assert out["feed"]["run_part"]["data"]["sections"]["summary"]["covarianceFrequency"]=="weekly"
                report=out["feed"]["run_part"]["data"]["sections"]["brinson"]
                assert report["outOfPool"] is False and report["rows"] and report["total"]["closureError"]<1e-12
                native.frame()
                print("QUANT_NATIVE_HOLDINGS_CHILD",json.dumps(dict(abi=abi,source=expected,run=task["result"]["runId"],metrics=task["result"]["metrics"],attributionClosure=report["total"]["closureError"],frame=native.frames[-1]),sort_keys=True))
            finally:
                native.close()
    run(scenario())

@pytest.mark.skipif(not SESSION, reason="build native Quant session example first")
def test_quant_native_original_code_mode_and_revision_editor(tmp_path: Path):
    """Original saved formula -> generated code -> exact source edits/cursors/CAS -> mode restore."""
    async def scenario():
        async with real_modules(tmp_path,"quant") as platform:
            ws=await platform.workspace("Native entry source editor fixture")
            native=Native(ws,"native-source-editor")
            try:
                await native.op(platform,"mount",scope=native.scope,state={})
                out=await native.op(platform,"submit",command=dict(type="create_object",kind="signal",
                    name="Native editor fixture",folder=None,preset="signal_momentum_20d",copy_of=None))
                before=out["feed"]["detail"]
                assert before["mode"]=="formula"
                invalid=native.exchange("submit",command=dict(type="update_object",object_id=before["objectId"],revision=revision(before),patch={"mode":"standard"}))
                assert not invalid["ok"] and not invalid["requests"]
                out=await native.op(platform,"submit",command=dict(type="update_object",object_id=before["objectId"],revision=revision(before),patch={"writeAsCode":True}))
                code=out["feed"]["detail"]
                assert code["mode"]=="code" and code["version"]>before["version"] and code["entry"].endswith(".py")
                unread=native.exchange("submit",command=dict(type="update_object",object_id=code["objectId"],revision=revision(code),patch={"code":"# unsourced"}))
                assert not unread["ok"] and not unread["requests"]
                out=await native.op(platform,"read_part",part="code")
                while out["feed"]["object_part_cursor"] is not None:
                    out=await native.op(platform,"more_object_part")
                src=out["feed"]["source_read"]
                assert src["complete"] and src["entry"]==code["entry"] and src["entry_text"]
                native.frame()
                # Unicode codepoints, multiple original 12k-char pages. Harmless
                # comments preserve the converted original function.
                updated=src["entry_text"]+"\n# "+("量化·研究 " * 2500)+"\n"
                out=await native.op(platform,"submit",command=dict(type="validate_object",object_id=code["objectId"],mode="code",text=updated))
                assert out["feed"]["validation"]["valid"] is True
                out=await native.op(platform,"submit",command=dict(type="update_object",object_id=code["objectId"],revision=revision(code),patch={"code":updated}))
                edited=out["feed"]["detail"]
                assert edited["version"]>code["version"] and edited["projectDigest"]!=code["projectDigest"]
                assert out["feed"]["source_read"] is None
                stale=native.exchange("submit",command=dict(type="update_object",object_id=code["objectId"],revision=revision(code),patch={"code":updated}))
                assert not stale["ok"] and not stale["requests"]
                out=await native.op(platform,"read_part",part="code")
                assert out["feed"]["object_part_cursor"] is not None
                partial=native.exchange("submit",command=dict(type="update_object",object_id=edited["objectId"],revision=revision(edited),patch={"code":updated}))
                assert not partial["ok"] and not partial["requests"]
                pages=1
                while out["feed"]["object_part_cursor"] is not None:
                    out=await native.op(platform,"more_object_part"); pages+=1
                src=out["feed"]["source_read"]
                assert src["complete"] and src["entry_text"]==updated and pages>=2
                native.frame()
                out=await native.op(platform,"submit",command=dict(type="update_object",object_id=edited["objectId"],revision=revision(edited),patch={"mode":"formula"}))
                restored=out["feed"]["detail"]
                assert restored["mode"]=="formula" and restored["settings"]["formula"]==before["settings"]["formula"]
                assert restored["settings"]["params"]==before["settings"]["params"]
                assert restored["version"]>edited["version"]
                print("QUANT_NATIVE_SOURCE_EDITOR",json.dumps(dict(pages=pages,characters=len(updated),versions=[before["version"],code["version"],edited["version"],restored["version"]],frames=native.frames,calls=native.counts),sort_keys=True))
            finally:
                native.close()
    run(scenario())

@pytest.mark.skipif(not SESSION, reason="build native Quant session example first")
def test_quant_native_allocation_snapshot_pool_and_library_details(tmp_path: Path):
    """Actual original strategy-return import, Allocation immutable pool and reference lifecycle."""
    root,_=synthetic_market_root(tmp_path,point_in_time=True)
    async def scenario():
        async with real_modules(tmp_path,"quant",root=root) as platform:
            ws=await platform.workspace("Native Allocation snapshot pool fixture")
            folder=await platform.call("platform.workspace.folder",{"workspaceId":ws},workspace=ws)
            (Path(folder["path"])/"strategy.csv").write_text("date,value\n2025-03-03,0.01\n2025-03-04,-0.005\n")
            native=Native(ws,"native-allocation-snapshot-pool")
            async def finish(out):
                for _ in range(300):
                    if out["activeTask"] is None: break
                    await asyncio.sleep(.1);out=await native.op(platform,"poll_task")
                assert out["activeTask"] is None
                actual=await platform.call("platform.tasks.get",{"taskId":native.task_refs[-1]},workspace=ws)
                assert actual["state"]=="completed",actual
                return out,actual["result"]
            try:
                await native.op(platform,"mount",scope=native.scope,state={})
                await native.op(platform,"navigate",target="library")
                cfg=dict(kind="strategy_returns",filePath="strategy.csv",columns=dict(date="date",value="value"),
                    timingRule="closeAt",nonTradingDay="error",currency="USD",calendarId="XNYS",netOfCost=True)
                out=await native.op(platform,"submit",command=dict(type="preview_import",config=cfg,preview_id=None,cursor=None))
                out,preview=await finish(out)
                out=await native.op(platform,"submit",command=dict(type="publish_import",preview_id=preview["previewId"],name="Native strategy returns",note="fixture",resolutions={},request_id="fixture-strategy-returns"))
                out,receipt=await finish(out)
                assert receipt["kind"]=="strategy_returns" and receipt["rowCount"]==2
                item,version=receipt["itemId"],receipt["versionId"]
                out=await native.op(platform,"submit",command=dict(type="create_object",kind="allocation",name="Native pool consumer",folder=None,preset="allocation_hrp",copy_of=None))
                alloc=out["feed"]["detail"]
                out=await native.op(platform,"submit",command=dict(type="update_object",object_id=alloc["objectId"],revision=revision(alloc),patch={"params":{"pool":[{"ticker":"US:FQNTA","name":"FQNTA","group":"Stocks","currency":"USD","from":""}]}}))
                alloc=out["feed"]["detail"]
                before=alloc["settings"]["params"]["pool"]
                def edit(row,remove=False,vid=version):
                    return dict(type="allocation_pool_edit",object_id=row["objectId"],revision=revision(row),version_id=vid,remove=remove,params=None)
                bad=native.exchange("submit",command=edit(alloc))
                assert not bad["ok"] and not bad["requests"]
                out=await native.op(platform,"submit",command=dict(type="browse_binding_library",object_id=alloc["objectId"],kind="strategy_returns",query="Native strategy returns",cursor=None,version_id=None))
                assert any(r["latestVersionId"]==version for r in out["feed"]["binding_library"]["items"])
                out=await native.op(platform,"submit",command=dict(type="browse_binding_library",object_id=alloc["objectId"],kind="strategy_returns",query="",cursor=None,version_id=version))
                assert out["feed"]["binding_library"]["selectedVersion"]["versionId"]==version
                foreign=native.exchange("submit",command=edit(alloc,vid="sv_foreign"))
                assert not foreign["ok"] and not foreign["requests"]
                out=await native.op(platform,"submit",command=edit(alloc))
                bound=out["feed"]["detail"]
                actual=await platform.call("quant.read_object",{"objectId":bound["objectId"],"part":"summary"},workspace=ws)
                assert actual["settings"]["params"]["pool"][:-1]==before
                snap=actual["settings"]["params"]["pool"][-1]
                assert snap["versionId"]==version and snap["currency"]=="USD" and snap["netOfCost"] is True and snap["calendarId"]=="XNYS"
                assert any(r["versionId"]==version and r["bindingKind"].startswith("pool:") for r in actual["refs"])
                assert any(c["group"]=="Strategies" and c["bps"]==0 for c in actual["settings"]["params"]["costs"])
                dup=native.exchange("submit",command=edit(bound))
                assert not dup["ok"] and not dup["requests"]
                native.frame()
                await native.op(platform,"navigate",target=f"library:{item}:{version}")
                for part in ("refs","source","report","table"):
                    detail=await native.op(platform,"submit",command=dict(type="read_library_detail",item_id=item,version_id=version,part=part,compare_to=None,cursor=None))
                    direct={"itemId":item,"versionId":version,"part":part,"limit":100}
                    if part=="table":direct.update(format="rows",table="values")
                    actual_detail=await platform.call("quant.read_library",direct,workspace=ws)
                    assert detail["feed"]["library_detail"]==actual_detail
                    if part=="refs":assert any(r["ownerId"]==bound["objectId"] and r["versionId"]==version for r in actual_detail["items"])
                    if part=="table":assert actual_detail["total"]==2
                native.frame()
                out=await native.op(platform,"navigate",target="object:"+bound["objectId"])
                out=await native.op(platform,"submit",command=edit(out["feed"]["detail"],True))
                removed=out["feed"]["detail"]
                assert removed["settings"]["params"]["pool"]==before
                actual_removed=await platform.call("quant.read_object",{"objectId":bound["objectId"],"part":"summary"},workspace=ws)
                assert not any(r["versionId"]==version for r in actual_removed["refs"])
                print("QUANT_NATIVE_ALLOCATION_POOL",json.dumps(dict(version=version,poolBefore=len(before),poolBound=len(actual["settings"]["params"]["pool"]),
                    poolRemoved=len(removed["settings"]["params"]["pool"]),metadata=snap,refs=actual["refs"],frames=native.frames,calls=native.counts),sort_keys=True))
            finally:
                native.close()
    run(scenario())


@pytest.mark.skipif(not SESSION, reason="build native Quant session example first")
def test_quant_native_saved_notebook_extract_three_research_kinds(tmp_path: Path):
    """Original worker static source extraction, not kernel execution."""
    async def scenario():
        async with real_modules(tmp_path, "quant") as platform:
            ws = await platform.workspace("Native notebook extraction fixture")
            native = Native(ws, "native-notebook-extract")
            try:
                await native.op(platform, "mount", scope=native.scope, state={})
                out = await native.op(platform, "submit", command=dict(type="create_object", kind="notebook",
                    name="Saved extraction", folder=None, preset=None, copy_of=None))
                oid = out["feed"]["detail"]["objectId"]
                sources = [
                    "WINDOW = 20\n",
                    "import talyx_quant as q\ndata = q.data(['US:AAPL','US:MSFT'], '1d', '2023-01-01', '2024-06-14')\n",
                    "def compute(data):\n    return data.close.pct_change(WINDOW)",
                    "def weights(returns, prev): return prev * WINDOW",
                    "class Strategy:\n    def on_bar(self, ctx, bar): print(WINDOW)",
                ]
                ids = []
                for source in sources:
                    out = await native.op(platform, "submit", command=dict(type="add_cell", object_id=oid,
                        revision=revision(out["feed"]["detail"]), cell_type="code", source=source))
                    ids.append(next(c["cellId"] for c in out["feed"]["object_part"]["cells"] if c.get("source")==source))
                baseline = revision(out["feed"]["detail"])
                original = await platform.call("quant.read_object",{"objectId":oid,"part":"notebook"},workspace=ws)
                # Actual original invalid preview: omitted WINDOW dependency.
                bad = await native.op(platform,"submit",command=dict(type="validate_notebook_extract",object_id=oid,
                    revision=baseline,target_kind="signal",cells=[ids[1],ids[2]]))
                p = bad["feed"]["notebook_extract"]["result"]
                assert p["valid"] is False and any("WINDOW" in x for x in p["notTaken"]), p
                denied = native.exchange("submit",command=dict(type="create_notebook_extract",object_id=oid,revision=baseline,
                    target_kind="signal",cells=[ids[1],ids[2]],preview_digest=p["previewDigest"],name="invalid"))
                assert not denied["ok"] and not denied["requests"]
                created = []
                for kind, entry in zip(("signal","allocation","strategy"),ids[2:]):
                    cells = [ids[0],ids[1],entry]
                    out = await native.op(platform,"submit",command=dict(type="validate_notebook_extract",object_id=oid,
                        revision=baseline,target_kind=kind,cells=cells))
                    p = out["feed"]["notebook_extract"]["result"]
                    assert p["valid"], p
                    native.frame()
                    cmd = dict(type="create_notebook_extract",object_id=oid,revision=baseline,
                        target_kind=kind,cells=cells,preview_digest=p["previewDigest"],name=f"Extracted {kind}")
                    bad_digest = native.exchange("submit",command={**cmd,"preview_digest":"0"*64})
                    assert not bad_digest["ok"] and not bad_digest["requests"]
                    bad_selection = native.exchange("submit",command={**cmd,"cells":cells[::-1]})
                    assert not bad_selection["ok"] and not bad_selection["requests"]
                    out = await native.op(platform,"submit",command=cmd)
                    obj = out["feed"]["detail"]
                    assert obj["kind"] == kind and obj["objectId"] != oid, obj
                    assert obj["settings"]["data"]["symbols"] == ["US:AAPL","US:MSFT"]
                    assert out["feed"]["notebook_extract_created"]["notTaken"] == p["notTaken"]
                    code = await platform.call("quant.read_object",{"objectId":obj["objectId"],"part":"code"},workspace=ws)
                    assert "WINDOW = 20" in str(code["files"]) and "q.data(" not in str(code["files"])
                    created.append(obj["objectId"])
                    out = await native.op(platform,"navigate",target="object:"+oid)
                    assert revision(out["feed"]["detail"]) == baseline
                    assert out["feed"]["notebook_extract"] is None
                assert len(set(created))==3
                assert not native.task_refs
                after = await platform.call("quant.read_object",{"objectId":oid,"part":"notebook"},workspace=ws)
                assert original == after
                print("QUANT_NOTEBOOK_EXTRACT",json.dumps({"kinds":3,"sourceUnchanged":True,"calls":native.counts,"frameShapes":native.frames,"taskCount":len(native.task_refs)},sort_keys=True))
            finally:
                native.close()
    run(scenario())


@pytest.mark.skipif(not SESSION, reason="build native Quant session example first")
def test_quant_native_multifactor_original_combiner_reports(tmp_path: Path):
    """Actual original Worker synthetic immutable factors, all three weighting modes."""
    import math
    root, symbols = synthetic_market_root(tmp_path, point_in_time=True)
    async def scenario():
        async with real_modules(tmp_path,"quant",root=root) as platform:
            ws=await platform.workspace("Native combiner fixture")
            folder=await platform.call("platform.workspace.folder",{"workspaceId":ws},workspace=ws)
            series=[]
            for n,symbol in enumerate(symbols):
                page=await platform.call("market.read_data",{"symbols":[symbol],"timeframe":"1d","start":"2025-01-01",
                    "end":"2025-12-31","adjustment":"raw","limit":500},workspace=ws)
                assert len(page["rows"]) > 100
                series.append((symbol.split(":")[1],page["rows"]))
            native=Native(ws,"native-combiner")
            async def finish(out):
                for _ in range(400):
                    if out["activeTask"] is None: break
                    await asyncio.sleep(.1);out=await native.op(platform,"poll_task")
                assert out["activeTask"] is None
                task=await platform.call("platform.tasks.get",{"taskId":native.task_refs[-1]},workspace=ws)
                assert task["state"]=="completed",task
                return out,task["result"]
            try:
                await native.op(platform,"mount",scope=native.scope,state={})
                versions=[]
                for k in range(2):
                    await native.op(platform,"navigate",target="library")
                    name=f"Fixture factor {k+1}"
                    file=f"factor{k}.csv"
                    lines=["date,symbol,value"]
                    for n,(sym,rows) in enumerate(series):
                        for i,row in enumerate(rows):
                            day=row[1]
                            assert len(day)==10 and day[4]=="-",row
                            if k==1 and (i+n)%19==0: continue
                            value= math.sin(i/(5.+k*3)+n*.7) + math.cos(n*(.2+k)+i*.012) + (n-2.5)*(.09 if k==0 else -.07)
                            lines.append(f"{day},{sym},{value:.12f}")
                    (Path(folder["path"])/file).write_text("\n".join(lines)+"\n")
                    cfg=dict(kind="signal",filePath=file,columns=dict(date="date",symbol="symbol",value="value"),
                        marketHint="US",timingRule="closeAt",nonTradingDay="error")
                    out=await native.op(platform,"submit",command=dict(type="preview_import",config=cfg,preview_id=None,cursor=None))
                    out,preview=await finish(out)
                    assert preview["counts"]["unmatched"]==0 and preview["counts"]["ambiguous"]==0,preview["counts"]
                    out=await native.op(platform,"submit",command=dict(type="publish_import",preview_id=preview["previewId"],name=name,
                        note=None,resolutions={},request_id=f"combiner-fixture-{k}"))
                    out,published=await finish(out)
                    versions.append({"versionId":published["versionId"],"name":name,"itemId":published["itemId"],"version":published["version"]})
                obj=await platform.call("quant.create_object",{"kind":"signal","mode":"multi_factor","name":"Native multi-factor fixture",
                    "params":{"inputs":versions,"weighting":"equal","window":30,"minValidDays":12,"negativeIc":"allow_flip","minCoverage":0.35,"postScale":"none"},
                    "data":{"symbols":symbols,"timeframe":"1d","start":"2025-01-01","end":"2025-12-31","adjustment":"raw"},
                    "run":{"filters":{"halted":False,"excludeSt":False,"newListingDays":0,"illiquidPercentile":0.0},
                           "groups":3,"includeFunding":False,"includeStampDuty":False,"enforcePriceLimits":False}},workspace=ws)
                oid=obj["objectId"]
                reports={}
                for weighting in ("equal","rolling_ic","rolling_icir"):
                    out=await native.op(platform,"navigate",target="object:"+oid)
                    if weighting!="equal":
                        out=await native.op(platform,"submit",command=dict(type="update_object",object_id=oid,
                            revision=revision(out["feed"]["detail"]),patch={"params":{"weighting":weighting}}))
                    out=await native.op(platform,"submit",command=dict(type="start_run",object_id=oid,cache_only=True))
                    out,receipt=await finish(out)
                    rid=receipt["runId"]
                    report=await route(platform,"quant","GET",f"/runs/{rid}?part=results",ws)
                    assert out["feed"]["run_part"]==report
                    data=report["data"]
                    reports[weighting]={"metrics":data["metrics"],"sections":{k:data["sections"][k] for k in ("ic","returns","turnover","windows")}}
                    native.frame()
                result=tmp_path/"combiner-numeric-projection.json"
                result.write_text(json.dumps(reports,sort_keys=True))
                import hashlib
                print("QUANT_COMBINER_REPORTS",json.dumps({"bytes":result.stat().st_size,"sha256":hashlib.sha256(result.read_bytes()).hexdigest(),
                    "weightings":list(reports),"frames":native.frames,"calls":native.counts},sort_keys=True))
            finally:
                native.close()
    run(scenario())


def test_quant_native_tabular_ml_rolling_original_report(tmp_path: Path):
    """Real original Ridge model on disposable cached data; overlap and custom labels."""
    root,symbols=synthetic_market_root(tmp_path)
    async def scenario():
        async with real_modules(tmp_path,"quant",root=root) as platform:
            ws=await platform.workspace("Native rolling tabular ML fixture")
            for symbol in symbols:
                page=await platform.call("market.read_data",{"symbols":[symbol],"timeframe":"1d","start":"2025-01-01","end":"2025-12-31","adjustment":"raw"},workspace=ws)
                assert len(page["rows"])>100
            obj=await platform.call("quant.create_object",{"kind":"signal","mode":"tabular_ml","name":"Rolling ML fixture",
                "params":{"algorithm":"ridge","featureSet":"alpha158","onlyColumns":["KMID","KLEN","ROC5","MA5","STD5","RANK5"],
                    "trainBars":45,"valBars":8,"testBars":19,"stepBars":11,"expanding":False,
                    "seed":19,"hyperparams":{"alpha":0.75}},
                "data":{"symbols":symbols,"timeframe":"1d","start":"2025-01-01","end":"2025-12-31","adjustment":"raw"},
                "run":{"filters":{"halted":False,"excludeSt":False,"newListingDays":0,"illiquidPercentile":0.0},"groups":3,
                    "includeFunding":False,"includeStampDuty":False,"enforcePriceLimits":False}},workspace=ws)
            oid=obj["objectId"]; reports={}
            worker_pid=platform.process("quant").process.pid
            for mode in ("fixed","expanding_custom_label"):
                row=await platform.call("quant.read_object",{"objectId":oid,"part":"summary"},workspace=ws)
                if mode!="fixed":
                    row=await platform.call("quant.update_object",{"objectId":oid,**revision(row),
                        "params":{"expanding":True,"labelFormula":"Ref($close,-4)/$close-1"}},workspace=ws)
                preflight=await platform.call("quant.validate_object",{"objectId":oid,"mode":"signal_inputs"},workspace=ws)
                req=await platform.call("quant.start_run",{"objectId":oid,"mode":"single","cacheOnly":True,
                    "autoFillTicks":False,"autoFillFinancials":False},workspace=ws)
                assert req["taskId"].startswith("t_")
                for _ in range(500):
                    task=await platform.call("platform.tasks.get",{"taskId":req["taskId"]},workspace=ws)
                    if task["state"] in ("completed","failed","cancelled"):break
                    await asyncio.sleep(.1)
                assert task["state"]=="completed",task
                rid=task["result"]["runId"]
                report=await route(platform,"quant","GET",f"/runs/{rid}?part=results",ws)
                data=report["data"]
                windows=data["sections"]["windows"]
                assert len(windows["windows"])>=4 and any(w.get("effectiveEnd") for w in windows["windows"])
                reports[mode]={"metrics":data["metrics"],"sections":{k:data["sections"][k] for k in ("ic","returns","turnover","windows")},
                    "preflight":{k:preflight[k] for k in ("purgeGapBars","minRequiredBars","rollingSplitCount","frozen","valid","windows")}}
            result=tmp_path/"tabular-ml-numeric-projection.json"
            result.write_text(json.dumps(reports,sort_keys=True));import hashlib
            print("QUANT_ROLLING_ML_REPORTS",json.dumps({"bytes":result.stat().st_size,"sha256":hashlib.sha256(result.read_bytes()).hexdigest(),
                "modes":list(reports),"workerPid":worker_pid},sort_keys=True))
    run(scenario())


def test_quant_native_rolling_ml_actual_worker_provenance(tmp_path: Path):
    """Original isolated code Worker proves ABI7 bundle and ordinary ML preparation."""
    from modules.quant.native.rank_core import provenance
    expected=provenance()
    if expected.get("mode")!="bundle" or expected.get("abi",0)<7:
        pytest.skip("build and select current native rolling ML bundle")
    root,symbols=synthetic_market_root(tmp_path)
    code=f"""import numpy as np
import pandas as pd
from quant.native.rank_core import provenance
from quant.native.signal_engine import generators as gen
from quant.native import metrics

def compute(data):
    assert provenance() == {expected!r}
    assert gen._ml_core is metrics._rank_core
    def deny(*args, **kwargs):
        raise AssertionError('ordinary native ML preparation fell back')
    old=(gen._python_rolling_splits,gen._python_fold_rows,gen.WindowPreprocessor._fit_python,gen.WindowPreprocessor._transform_python)
    gen._python_rolling_splits=gen._python_fold_rows=gen.WindowPreprocessor._fit_python=gen.WindowPreprocessor._transform_python=deny
    try:
        dec=np.arange(20,dtype=np.int64)
        split=gen.build_rolling_splits(dec,dec+2,train_bars=5,val_bars=2,test_bars=4,step_bars=3)[0]
        np.testing.assert_array_equal(split.train_bars,np.arange(5))
        np.testing.assert_array_equal(split.val_bars,[6,7])
        np.testing.assert_array_equal(split.test_bars,[9,10,11,12])
        tensor=np.arange(20*3*2,dtype=float).reshape(20,3,2)
        targets=np.arange(60,dtype=float).reshape(20,3)
        mask=np.ones((20,3),dtype=bool);mask[1,1]=False
        x,y=gen._fold_rows(tensor,targets,mask,split.train_bars)
        assert x.shape==(14,2) and y.shape==(14,)
        prep=gen.WindowPreprocessor().fit(x)
        later=prep.transform(np.array([[np.nan,1e8]]))
        assert prep.fitted_samples_==14 and later[0,0]==0. and later[0,1]==10.
    finally:
        gen._python_rolling_splits,gen._python_fold_rows,gen.WindowPreprocessor._fit_python,gen.WindowPreprocessor._transform_python=old
    return data.close.pct_change(5)
"""
    async def scenario():
        async with real_modules(tmp_path,"quant",root=root) as platform:
            ws=await platform.workspace("Native rolling ML provenance fixture")
            worker_pid=platform.process("quant").process.pid
            for symbol in symbols:
                page=await platform.call("market.read_data",{"symbols":[symbol],"timeframe":"1d","start":"2025-01-01","end":"2025-12-31","adjustment":"raw"},workspace=ws)
                assert len(page["rows"])>100
            obj=await platform.call("quant.create_object",{"kind":"signal","mode":"code","name":"Actual rolling ML ABI provenance","code":code,
                "data":{"symbols":symbols,"timeframe":"1d","start":"2025-01-01","end":"2025-12-31","adjustment":"raw"},
                "run":{"filters":{"halted":False,"excludeSt":False,"newListingDays":0,"illiquidPercentile":0.0},"groups":3,
                    "includeFunding":False,"includeStampDuty":False,"enforcePriceLimits":False}},workspace=ws)
            req=await platform.call("quant.start_run",{"objectId":obj["objectId"],"mode":"single","cacheOnly":True,
                "autoFillTicks":False,"autoFillFinancials":False},workspace=ws)
            for _ in range(400):
                task=await platform.call("platform.tasks.get",{"taskId":req["taskId"]},workspace=ws)
                if task["state"] in ("completed","failed","cancelled"):break
                await asyncio.sleep(.1)
            assert task["state"]=="completed",task
            print("QUANT_ROLLING_ML_WORKER_PROVENANCE",json.dumps({"workerPid":worker_pid,"task":req["taskId"],
                "run":task["result"]["runId"],"provenance":expected},sort_keys=True))
    run(scenario())


def test_quant_native_allocation_decisions_original_report(tmp_path: Path):
    """Original cached allocation: single/full halt, stale asset and delayed immutable strategy returns."""
    import math
    from datetime import date, timedelta, datetime, time, timezone
    from zoneinfo import ZoneInfo
    root,symbols=synthetic_market_root(tmp_path,point_in_time=True)
    replay=root/"localmarket"/"backend"/"entry.py"
    source=replay.read_text()
    marker='        async def history(source_id, target, kind, timeframe, price_basis, start, end, archive=None):'
    assert source.count(marker)==1
    # This alters only the disposable local source fixture, never Market.
    source=source.replace(marker, """
        month = spy_open.astype("datetime64[ns]").astype("datetime64[M]").astype(int) % 12 + 1
        april = int(np.flatnonzero(month == 4)[0])
        may = int(np.flatnonzero(month == 5)[0])
        june = int(np.flatnonzero(month == 6)[0])
        for i in range(3):
            name = "FQNT" + chr(65+i)
            hist, events = histories[name]
            keep = np.ones(len(spy_open), dtype=bool)
            if i == 0:
                keep[april] = False
            if i == 2:
                keep[june:june+22] = False
            keep[may] = False
            histories[name] = ({key: arr[keep] for key, arr in hist.items()}, events)
""" + marker)
    replay.write_text(source)
    async def scenario():
        async with real_modules(tmp_path,"quant",root=root) as platform:
            ws=await platform.workspace("Native allocation decisions fixture")
            worker_pid=platform.process("quant").process.pid
            cache={}
            for symbol in symbols[:4]:
                cache[symbol]=await platform.call("market.read_data",{"symbols":[symbol],"timeframe":"1d","start":"2025-01-01",
                    "end":"2025-12-31","adjustment":"raw","limit":500},workspace=ws)
                assert len(cache[symbol]["rows"])>100
            async def finish(req):
                assert req["taskId"].startswith("t_")
                for _ in range(500):
                    task=await platform.call("platform.tasks.get",{"taskId":req["taskId"]},workspace=ws)
                    if task["state"] in ("completed","failed","cancelled"):break
                    await asyncio.sleep(.1)
                assert task["state"]=="completed",task
                return task["result"]
            # Immutable return series with explicit publication timestamps later
            # than the primary market close on selected days.
            folder=await platform.call("platform.workspace.folder",{"workspaceId":ws},workspace=ws)
            lines=["date,value,available"]
            for i,row in enumerate(cache[symbols[3]]["rows"]):
                day=date.fromisoformat(row[1]); delay=3 if i%9==0 else (1 if i%5==0 else 0)
                available=(day+timedelta(days=delay)).isoformat()+"T23:00:00Z" if delay else datetime.combine(day,time(16),tzinfo=ZoneInfo("America/New_York")).astimezone(timezone.utc).isoformat()
                value=.0015*math.sin(i/7)+.002*math.cos(i/11)+.0001
                lines.append(f"{day},{value:.12f},{available}")
            (Path(folder["path"])/"late_returns.csv").write_text("\n".join(lines)+"\n")
            cfg={"filePath":"late_returns.csv","kind":"strategy_returns","columns":{"date":"date","value":"value","availableAt":"available"},
                "currency":"USD","calendarId":"XNYS","netOfCost":True,"nonTradingDay":"error"}
            preview=await finish(await platform.call("quant.preview_snapshot_import",cfg,workspace=ws))
            assert preview["counts"]["ambiguous"]==0 and preview["counts"]["unmatched"]==0
            published=await finish(await platform.call("quant.publish_snapshot",{"source":"from_import","previewId":preview["previewId"],
                "name":"Fixture delayed strategy","requestId":"allocation-delay-fixture","resolutions":{}},workspace=ws))
            assert published["kind"]=="strategy_returns" and published["rowCount"]>100
            reports={}
            for mode in ("market_halts","mixed_late_returns"):
                pool=[{"ticker":symbol,"group":"Stocks","currency":"USD","from":""} for symbol in symbols[:3]]
                if mode=="mixed_late_returns":pool.append({"ticker":published["name"],"name":published["name"],"group":"Strategies","kind":"strategy_returns","versionId":published["versionId"],"currency":"USD","from":""})
                obj=await platform.call("quant.create_object",{"kind":"allocation","preset":"allocation_hrp","name":mode,
                    "data":{"symbols":symbols[:3],"timeframe":"1d","start":"2025-01-01","end":"2025-12-31"},
                    "params":{"pool":pool,"lookback":40,"frequency":"monthly","risk_free":"zero","benchmark":"","align":"auto"}},workspace=ws)
                receipt=await finish(await platform.call("quant.start_run",{"objectId":obj["objectId"],"mode":"single","cacheOnly":True,
                    "autoFillTicks":False,"autoFillFinancials":False},workspace=ws))
                rid=receipt["runId"]
                report=await route(platform,"quant","GET",f"/runs/{rid}?part=results",ws)
                periods=await platform.call("quant.read_run_table",{"runId":rid,"table":"periods","format":"rows","limit":100},workspace=ws)
                assert periods["rows"]
                section=report["data"]["sections"]
                assert section["summary"]["covarianceFrequency"]=="daily"
                warning_kinds={w["kind"] for w in section["summary"]["warnings"]}
                fields=[c["name"] for c in periods["columns"]]
                recs=[dict(zip(fields,row)) for row in periods["rows"]]
                if mode=="market_halts":
                    assert {"asset_halted_execution","holiday_deferral","asset_stale_exit"}<=warning_kinds
                    assert any(r["heldFrom"]=="2025-05-02" and r["decisionAt"].startswith("2025-04-30") for r in recs)
                    assert any("FQNTA" in r["locked"] for r in recs)
                else:
                    assert any(r["availableAt"][:10]>r["heldFrom"] for r in recs)
                    assert any(r["covSampleObs"]<40 for r in recs)
                encoded=json.dumps({"metrics":receipt["metrics"],"sections":section,"periods":periods},sort_keys=True)
                substitutions={rid:"FIXTURE_RUN",obj["objectId"]:"FIXTURE_OBJECT",published["versionId"]:"FIXTURE_VERSION",published["itemId"]:"FIXTURE_ITEM"}
                # Original local Market generates a new instrumentId in each
                # disposable database. Normalize only these fixture identities
                # by the unchanged ticker; numerical and schedule fields remain exact.
                for pool_row in section["settings"]["settings"]["pool"]:
                    if pool_row.get("instrumentId"):
                        substitutions[pool_row["instrumentId"]]="FIXTURE_INSTRUMENT_"+pool_row["ticker"]
                for old,new in substitutions.items():encoded=encoded.replace(old,new)
                reports[mode]=json.loads(encoded)
            result=tmp_path/"allocation-decisions-numeric-projection.json"
            result.write_text(json.dumps(reports,sort_keys=True));import hashlib
            print("QUANT_ALLOCATION_DECISIONS_REPORT",json.dumps({"bytes":result.stat().st_size,"sha256":hashlib.sha256(result.read_bytes()).hexdigest(),
                "modes":list(reports),"workerPid":worker_pid},sort_keys=True))
    run(scenario())


def test_quant_native_allocation_decision_worker_provenance(tmp_path: Path):
    """Original isolated code allocation Worker verifies ABI8 causal domain."""
    from modules.quant.native.rank_core import provenance
    expected=provenance()
    if expected.get("mode")!="bundle" or expected.get("abi",0)<8:
        pytest.skip("build current Allocation native program bundle")
    root,symbols=synthetic_market_root(tmp_path)
    code=f"""import numpy as np
import pandas as pd
from quant.native import allocation_calendar as cal
from quant.native import allocation_work as work
from quant.native.rank_core import provenance

def weights(returns_window, prev_weights, ctx=None):
    assert provenance() == {expected!r}
    assert cal._decision_core is work._decision_core
    old=(cal._python_schedule_positions,cal._python_stale_at,work._python_execution_availability,work._python_publication_pending)
    def deny(*args, **kwargs):
        raise AssertionError('ordinary native allocation decision fell back')
    cal._python_schedule_positions=cal._python_stale_at=work._python_execution_availability=work._python_publication_pending=deny
    try:
        idx=pd.bdate_range('2025-01-01',periods=25)
        traded=pd.DataFrame(True,index=idx,columns=['A','B'])
        traded.iloc[1,0]=False
        traded.iloc[2,:]=False
        traded.iloc[5:,0]=False
        sched=cal.select_rebalance_schedule(idx,traded,'daily',0)
        assert sched[0]['decisionPos']==0 and sched[0]['effectivePos']==1
        assert cal._detect_stale_at(traded,24)=={{'A'}}
        assert work._execution_availability(traded,1,3,['A','B'],['A','B'])==(1,{{'A'}})
        assert work._execution_availability(traded,2,3,['A','B'],['A','B'])==(3,set())
        r=pd.DataFrame({{'A':[.1,.2,-.1],'B':[.1,.1,.1]}})
        known=pd.DataFrame({{'A':[0.,5.,0.],'B':[0.,0.,0.]}})
        late,pending=work._publication_pending(r,known,2.)
        assert late.iloc[1,0] and not late.iloc[0,0]
        np.testing.assert_array_equal(pending['A'].to_numpy(),[1.,1.2,1.2])
        assert not late.iloc[2,0]
    finally:
        cal._python_schedule_positions,cal._python_stale_at,work._python_execution_availability,work._python_publication_pending=old
    return pd.Series(1./len(returns_window.columns),index=returns_window.columns)
"""
    async def scenario():
        async with real_modules(tmp_path,"quant",root=root) as platform:
            ws=await platform.workspace("Native allocation decision provenance fixture")
            worker_pid=platform.process("quant").process.pid
            for symbol in symbols[:3]:
                page=await platform.call("market.read_data",{"symbols":[symbol],"timeframe":"1d","start":"2025-01-01","end":"2025-12-31","adjustment":"raw"},workspace=ws)
                assert len(page["rows"])>100
            obj=await platform.call("quant.create_object",{"kind":"allocation","mode":"code","name":"Actual allocation decision provenance","code":code,
                "data":{"symbols":symbols[:3],"timeframe":"1d","start":"2025-01-01","end":"2025-12-31"},
                "params":{"lookback":40,"frequency":"monthly","risk_free":"zero","benchmark":"","align":"auto"}},workspace=ws)
            req=await platform.call("quant.start_run",{"objectId":obj["objectId"],"mode":"single","cacheOnly":True,
                "autoFillTicks":False,"autoFillFinancials":False},workspace=ws)
            for _ in range(400):
                task=await platform.call("platform.tasks.get",{"taskId":req["taskId"]},workspace=ws)
                if task["state"] in ("completed","failed","cancelled"):break
                await asyncio.sleep(.1)
            assert task["state"]=="completed",task
            print("QUANT_ALLOCATION_DECISION_WORKER_PROVENANCE",json.dumps({"workerPid":worker_pid,"task":req["taskId"],
                "run":task["result"]["runId"],"provenance":expected},sort_keys=True))
    run(scenario())


def test_quant_native_alpha158_full_worker_report(tmp_path: Path):
    """Actual original rolling Ridge uses all fixed 157 Alpha158 features on local cache."""
    root,symbols=synthetic_market_root(tmp_path)
    async def scenario():
        async with real_modules(tmp_path,"quant",root=root) as platform:
            ws=await platform.workspace("Native full Alpha158 fixture")
            worker_pid=platform.process("quant").process.pid
            for symbol in symbols:
                page=await platform.call("market.read_data",{"symbols":[symbol],"timeframe":"1d","start":"2025-01-01","end":"2025-12-31","adjustment":"raw"},workspace=ws)
                assert len(page["rows"])>100
            obj=await platform.call("quant.create_object",{"kind":"signal","mode":"tabular_ml","name":"Full Alpha158 Ridge fixture",
                "params":{"algorithm":"ridge","featureSet":"alpha158","trainBars":65,"valBars":10,"testBars":25,"stepBars":25,
                    "seed":21,"hyperparams":{"alpha":1.25}},
                "data":{"symbols":symbols,"timeframe":"1d","start":"2025-01-01","end":"2025-12-31","adjustment":"raw"},
                "run":{"filters":{"halted":False,"excludeSt":False,"newListingDays":0,"illiquidPercentile":0.0},"groups":3,
                    "includeFunding":False,"includeStampDuty":False,"enforcePriceLimits":False}},workspace=ws)
            req=await platform.call("quant.start_run",{"objectId":obj["objectId"],"mode":"single","cacheOnly":True,
                "autoFillTicks":False,"autoFillFinancials":False},workspace=ws)
            for _ in range(500):
                task=await platform.call("platform.tasks.get",{"taskId":req["taskId"]},workspace=ws)
                if task["state"] in ("completed","failed","cancelled"):break
                await asyncio.sleep(.1)
            assert task["state"]=="completed",task
            rid=task["result"]["runId"]; report=await route(platform,"quant","GET",f"/runs/{rid}?part=results",ws)
            data=report["data"]; windows=data["sections"]["windows"]
            assert len(windows["windows"])>=3 and any(w.get("effectiveEnd") for w in windows["windows"])
            feature_importance=data["sections"]["styles"]["featureImportance"]
            assert len(feature_importance)==157
            result=tmp_path/"alpha158-numeric-projection.json"
            result.write_text(json.dumps({"metrics":data["metrics"],"sections":{k:data["sections"][k] for k in ("ic","returns","turnover","windows","styles")}},sort_keys=True))
            import hashlib
            print("QUANT_ALPHA158_FULL_WORKER",json.dumps({"bytes":result.stat().st_size,"sha256":hashlib.sha256(result.read_bytes()).hexdigest(),
                "features":len(feature_importance),"workerPid":worker_pid,"task":req["taskId"],"run":rid},sort_keys=True))
    run(scenario())


def test_quant_native_alpha158_actual_worker_provenance(tmp_path: Path):
    """Original isolated code Worker verifies ABI9 native structural Alpha158."""
    from modules.quant.native.rank_core import provenance
    expected=provenance()
    if expected.get("mode")!="bundle" or expected.get("abi",0)<9:
        pytest.skip("build current structural Alpha158 native bundle")
    root,symbols=synthetic_market_root(tmp_path)
    code=f"""import numpy as np
from quant.native.rank_core import provenance
from quant.native.signal_engine import alpha158 as a158
from quant.native import metrics

def compute(data):
    assert provenance() == {expected!r}
    assert a158._alpha_core is metrics._rank_core
    assert len(a158._NATIVE_STRUCTURAL)==62
    c=np.array([[1.,2.],[2.,2.],[2.,3.],[np.nan,4.],[2.,5.],[3.,6.]])
    o=c-.25;h=c+.5;l=c-.5;v=np.ones_like(c)
    previous=a158._python_compute_slice
    def deny(*args,**kwargs):
        raise AssertionError("ordinary native structural Alpha158 fell back")
    a158._python_compute_slice=deny
    try:
        result=a158.compute_alpha158(o,h,l,c,v,only=a158._NATIVE_STRUCTURAL)
        assert len(result)==62 and result["ROC5"].shape==(6,2)
        np.testing.assert_array_equal(result["RANK5"][:3,0],[.5,1.,.75])
        assert np.isnan(result["RANK5"][3,0])
        assert result["IMAX5"][4,0]==0.
        assert result["ROC5"][5,0]==1./(3.+1e-12)
        assert result["KMID"][4,0]==.25/(1.75+1e-12)
    finally:
        a158._python_compute_slice=previous
    return data.close.pct_change(5)
"""
    async def scenario():
        async with real_modules(tmp_path,"quant",root=root) as platform:
            ws=await platform.workspace("Native full Alpha158 provenance fixture")
            worker_pid=platform.process("quant").process.pid
            for symbol in symbols:
                page=await platform.call("market.read_data",{"symbols":[symbol],"timeframe":"1d","start":"2025-01-01","end":"2025-12-31","adjustment":"raw"},workspace=ws)
                assert len(page["rows"])>100
            obj=await platform.call("quant.create_object",{"kind":"signal","mode":"code","name":"Actual Alpha158 ABI provenance","code":code,
                "data":{"symbols":symbols,"timeframe":"1d","start":"2025-01-01","end":"2025-12-31","adjustment":"raw"},
                "run":{"filters":{"halted":False,"excludeSt":False,"newListingDays":0,"illiquidPercentile":0.0},"groups":3,
                    "includeFunding":False,"includeStampDuty":False,"enforcePriceLimits":False}},workspace=ws)
            req=await platform.call("quant.start_run",{"objectId":obj["objectId"],"mode":"single","cacheOnly":True,
                "autoFillTicks":False,"autoFillFinancials":False},workspace=ws)
            for _ in range(400):
                task=await platform.call("platform.tasks.get",{"taskId":req["taskId"]},workspace=ws)
                if task["state"] in ("completed","failed","cancelled"):break
                await asyncio.sleep(.1)
            assert task["state"]=="completed",task
            print("QUANT_ALPHA158_WORKER_PROVENANCE",json.dumps({"workerPid":worker_pid,"task":req["taskId"],
                "run":task["result"]["runId"],"provenance":expected},sort_keys=True))
    run(scenario())


def test_quant_native_fundamentals_actual_worker_provenance(tmp_path: Path):
    """Original isolated code Worker exercises actual normalized ABI10 PIT compiler paths."""
    from modules.quant.native.rank_core import provenance
    expected=provenance()
    if expected.get("mode")!="bundle" or expected.get("abi",0)<10:
        pytest.skip("build current PIT fundamentals bundle")
    root,symbols=synthetic_market_root(tmp_path)
    code=f"""import numpy as np
from datetime import date
from quant.native.rank_core import provenance
from quant.native.fundamentals import math as m
from quant.native import metrics

def compute(data):
    assert provenance() == {expected!r}
    assert m._pit_core is metrics._rank_core
    core=m._pit_core
    class Tracking:
        def __init__(self): self.calls=[]
        def __getattr__(self,name):
            def invoke(*args):
                result=getattr(core,name)(*args)
                self.calls.append(name)
                return result
            return invoke
    tracker=Tracking()
    m._pit_core=tracker
    try:
        day=date(2024,3,31)
        p=m.day_start_ns(day,"America/New_York"); d=m.DAY_NS
        k=p+30*d
        facts=m.compile_pit_fact_schedule(((k,p,0,2.),(k,p,0,99.),(k+d,p,1,3.)))
        assert facts.starts_ns==(k,k+d) and facts.vals==(2.,3.)
        expiry=facts.stale_ns[-1]
        assert m.lookup_pit_fact(facts,expiry)==(3.,False)
        assert np.isnan(m.lookup_pit_fact(facts,expiry+1)[0])
        shares=m.compile_effective_shares_schedule(
            (m.ShareObservation(p,2.,"total",k),),
            (m.SplitEvent(p,10.,k),m.SplitEvent(p+45*d,3.,k)),
            tz_name="America/New_York",reporting_cadence=None)
        assert shares.eff_shares==(2.,6.)
        div=m.compile_trailing_div_schedule(
            (m.CashDividendEvent(p,8.,"USD",k),),
            (m.SplitEvent(p+45*d,2.,k),),trade_currency="USD",tz_name="America/New_York")
        assert div.div_sums==(8.,4.,0.)
        assert tracker.calls==["pit_fact_schedule","pit_effective_shares_schedule","pit_trailing_div_schedule"]
        assert m.compile_trailing_div_schedule((m.CashDividendEvent(p,8.,"HKD",k),),(),trade_currency="USD") is None
    finally:
        m._pit_core=core
    return data.close.pct_change(5)
"""
    async def scenario():
        async with real_modules(tmp_path,"quant",root=root) as platform:
            ws=await platform.workspace("Native PIT fundamentals provenance fixture")
            worker_pid=platform.process("quant").process.pid
            for symbol in symbols:
                page=await platform.call("market.read_data",{"symbols":[symbol],"timeframe":"1d","start":"2025-01-01","end":"2025-12-31","adjustment":"raw"},workspace=ws)
                assert len(page["rows"])>100
            obj=await platform.call("quant.create_object",{"kind":"signal","mode":"code","name":"Actual PIT ABI provenance","code":code,
                "data":{"symbols":symbols,"timeframe":"1d","start":"2025-01-01","end":"2025-12-31","adjustment":"raw"},
                "run":{"filters":{"halted":False,"excludeSt":False,"newListingDays":0,"illiquidPercentile":0.0},"groups":3,
                    "includeFunding":False,"includeStampDuty":False,"enforcePriceLimits":False}},workspace=ws)
            req=await platform.call("quant.start_run",{"objectId":obj["objectId"],"mode":"single","cacheOnly":True,
                "autoFillTicks":False,"autoFillFinancials":False},workspace=ws)
            for _ in range(400):
                task=await platform.call("platform.tasks.get",{"taskId":req["taskId"]},workspace=ws)
                if task["state"] in ("completed","failed","cancelled"):break
                await asyncio.sleep(.1)
            assert task["state"]=="completed",task
            print("QUANT_PIT_WORKER_PROVENANCE",json.dumps({"workerPid":worker_pid,"task":req["taskId"],
                "run":task["result"]["runId"],"provenance":expected},sort_keys=True))
    run(scenario())
