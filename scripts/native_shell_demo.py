"""Source-only, disposable native preview seed recipes.

These exact modes select existing read-only native adapters. No native editor
fixture endpoint/ticket, generic worker action proxy, provider credentials or
existing user profile is accepted. Original writes below are only initial
synthetic setup in a new private profile, not preview write authority.
"""
from __future__ import annotations

import asyncio
import ipaddress
import json
import os
from pathlib import Path
import shutil
import sys
import time

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "crates/talyx_native_shell/tests"
MODES = {
    "native-plugins": (("market", "chart", "quant", "agent", "developer"), "fixture-native-plugins", "--disposable-native-plugins", "TALYX_NATIVE_DISPOSABLE_PLUGINS"),
    "workspace": (("market", "chart", "quant", "agent", "developer"), "fixture-workspace-preview", "--disposable-workspace-preview", "TALYX_NATIVE_DISPOSABLE_WORKSPACE"),
    "chart-market": (("market", "chart"), "fixture-native-editor", "--disposable-mixed-preview", "TALYX_NATIVE_DISPOSABLE_EDITOR"),
    "quant": (("market", "quant"), "fixture-quant-preview", "--disposable-quant-preview", "TALYX_NATIVE_DISPOSABLE_QUANT"),
    "agent": (("agent",), "fixture-agent-preview", "--disposable-agent-preview", "TALYX_NATIVE_DISPOSABLE_AGENT"),
    "developer": (("developer",), "fixture-developer-preview", "--disposable-developer-preview", "TALYX_NATIVE_DISPOSABLE_DEVELOPER"),
}


def install_audit():
    """Deny non-loopback Python socket connects/DNS in the lab only.

    A Python audit guard is not an OS-level containment claim. No worker
    intentionally invokes code, external providers or detached jobs.
    """
    audit_file = Path(os.environ["TALYX_NATIVE_DEMO_AUDIT"])
    project_root = os.environ.get("TALYX_NATIVE_DEMO_PROJECT")
    with audit_file.open("a") as stream:
        stream.write(f"ready {os.getpid()}\n")

    def local(host):
        if host in (None, "localhost", "127.0.0.1", "::1", b"localhost", b"127.0.0.1", b"::1"):
            return True
        try:
            return ipaddress.ip_address(host).is_loopback
        except (ValueError,TypeError):
            return False

    def audit(event, args):
        target = None
        if event in ("socket.connect","socket.bind","socket.sendto","socket.sendmsg") and len(args)>1 and isinstance(args[1],tuple):
            target=args[1][0]
        elif event in ("socket.getaddrinfo","socket.gethostbyname","socket.gethostbyname_ex","socket.gethostbyaddr"):
            target=args[0]
        elif event=="socket.getnameinfo" and isinstance(args[0],tuple):
            target=args[0][0]
        if target is not None and not local(target):
            with audit_file.open("a") as stream:
                stream.write(f"blocked network {os.getpid()}\n")
            raise PermissionError("Disposable preview forbids non-loopback network")
        if project_root and event == "open" and isinstance(args[0], (str, bytes)):
            path = os.fsdecode(args[0])
            if path == project_root or path.startswith(project_root + os.sep):
                with audit_file.open("a") as stream:
                    stream.write(f"blocked project-file-open {os.getpid()}\n")
                raise PermissionError("Developer reference preview may not open project files")

    sys.addaudithook(audit)


def prepare(profile: Path, data: Path, mode: str, composed=False) -> Path:
    modules, _, _, opt_in = MODES[mode]
    official = profile / "official"
    official.mkdir(mode=0o700)
    for module in modules:
        if composed and module in {"agent","developer","quant"}:
            from scripts.native_product_composition import stage
            stage(ROOT,profile,module,official/module)
        else:
            shutil.copytree(ROOT / "modules" / module, official / module, ignore=shutil.ignore_patterns("__pycache__"))
    if composed:
        from scripts.native_product_composition import apply_environment,stage_sdk_references
        stage_sdk_references(ROOT,profile)
        apply_environment(official)
    if "market" in modules:
        # Original official Market declarations, app/storage and handlers,
        # with the existing deterministic local-only MockBook fixture.
        shutil.copyfile(FIXTURES / "native_market_fixture_worker.py", official / "market/backend/entry.py")
        os.environ["TALYX_RECORDED_DOM_FIXTURE"] = "yes"
    if "agent" in modules:
        cache = data / "modules/agent/exchange_rates.json"
        cache.parent.mkdir(parents=True)
        cache.write_text(json.dumps({"date":"synthetic-offline","fetchedAt":time.time(),"perEuro":{"EUR":"1"}}))
    if "developer" in modules:
        project = profile / "fixture-project"
        project.mkdir(mode=0o700)
        (project / "first.txt").touch()
        (project / "second.txt").touch()
        if mode!="native-plugins":
            os.environ["TALYX_NATIVE_DEMO_PROJECT"] = str(project)
        else:
            (project/"first.txt").write_text("synthetic native Developer document\n",encoding="utf-8")
            (project/"second.txt").write_text("second synthetic document\n",encoding="utf-8")
            if composed:
                # Real original module metadata for the explicit read-only log viewer.
                # This is a synthetic project reference, never installed or executed.
                shutil.copyfile(official/"developer/talyx.module.json",project/"talyx.module.json")
    os.environ[opt_in] = "yes"
    os.environ["TALYX_NATIVE_DEMO_AUDIT"] = str(profile / "worker-audit.log")
    (official / "sitecustomize.py").write_text("from scripts.native_shell_demo import install_audit\ninstall_audit()\n")
    # Same guard covers the original Host child itself. Business-worker
    # imports load it through the original supervisor's module import root.
    install_audit()
    return official


def panel(id_, module, panel_type, state, title):
    return {"id":id_, "kind":"module:"+module, "state":{"panelType":panel_type,"state":state}, "title":title}


def saved_layout(*panels):
    leaves = [{"type":"leaf","data":{"id":f"group-{i}","views":[p["id"]],"activeView":p["id"]}}
              for i,p in enumerate(panels)]
    if len(leaves)==2:
        leaves[0]["size"]=780;leaves[1]["size"]=220
    return {"version":6,"activePanelId":panels[0]["id"],"panels":list(panels),
            "layout":{"grid":{"root":{"type":"branch","data":leaves},"width":1000,"height":1000,"orientation":"HORIZONTAL"},
                      "panels":{p["id"]:{"id":p["id"],"contentComponent":"module","title":p["title"]} for p in panels}}}


async def seed(host, profile: Path, data: Path, mode: str):
    modules, _, _, _ = MODES[mode]
    async with asyncio.timeout(45):
        while any(host.supervisor.processes.get(m) is None or host.supervisor.processes[m].state!="ready" for m in modules):
            if any(host.supervisor.processes.get(m) is not None and host.supervisor.processes[m].state=="failed" for m in modules):
                raise RuntimeError("A required disposable demo worker failed startup")
            await asyncio.sleep(.05)

    def caller(workspace):
        return {"origin":"user","module":None,"workspaceId":workspace,"session":None}
    opened=await host.internal.call(caller(None),"platform.workspace.open",{"name":"Synthetic "+mode+" preview","show":False})
    ws=opened["workspaceId"]

    async def call(cap,body):
        return await host.internal.call(caller(ws),cap,body)

    all_panels=[]
    if mode in ("quant","workspace","native-plugins"):
        first=await call("quant.create_object",{"kind":"signal","name":"Demo Momentum"})
        first=await call("quant.update_object",{"objectId":first["objectId"],"expectedVersion":first["version"],"name":"Demo Momentum v2"})
        await call("quant.create_object",{"kind":"strategy","preset":"strategy_ma_cross","name":"Demo Crossover"})
        all_panels.append(panel("quant-panel","quant","quant.workspace",
            {"objectId":first["objectId"],"view":"work","side":"none"},"Quant"))
    if mode in ("agent","workspace","native-plugins"):
        first=(await call("agent.chat",{"operation":{"op":"create","title":"Demo Research"}}))["result"]
        await call("agent.chat",{"operation":{"op":"update","conversationId":first["id"],"changes":{"pinned":True}}})
        other=(await call("agent.chat",{"operation":{"op":"create","title":"Demo Review"}}))["result"]
        await call("agent.chat",{"operation":{"op":"update","conversationId":other["id"],"changes":{"archived":True}}})
        all_panels.append(panel("agent-panel","agent","agent.chat",{"mode":"chats","conversationId":first["id"]},"Agent"))
    if mode in ("developer","workspace","native-plugins"):
        project=profile/"fixture-project"
        ref=await call("developer.projects.open",{"directory":str(project),"name":"Synthetic project"})
        pid=ref["projectId"]
        sources=[{"kind":"file","uri":p.as_uri(),"projectId":pid} for p in (project/"first.txt",project/"second.txt")]
        all_panels.append(panel("developer-panel","developer","developer.main",
            {"view":"editor","activeProjectId":pid,"sources":sources,"activeSource":sources[1],"treeWidth":240},"Developer"))
    if mode in ("chart-market","workspace","native-plugins"):
        symbol=json.loads((data/"modules/market/native-market-fixture-scope.json").read_text())["instrumentId"]
        await call("market.write_watchlist",{"operation":{"op":"create","name":"Demo BTC",
            "sections":[{"name":"Local","symbols":[symbol]}]}})
        chart=await call("chart.write_chart",{"operation":{"op":"create","symbol":symbol,"timeframe":"1m"}})
        cid,rev=chart["chartId"],chart["revision"]
        # Initial setup only, using the exact original Chart worker's own
        # private onSaved route inside the owned Host, never exposing the
        # route secret or a native editor ticket to the preview client.
        import httpx
        routes=host.supervisor.processes["chart"].ready_info["routes"]
        if not isinstance(routes["port"],int) or not 1<=routes["port"]<=65535:
            raise RuntimeError("Original Chart private route unavailable")
        async with httpx.AsyncClient(trust_env=False,timeout=15,follow_redirects=False) as client:
            if mode=="native-plugins":
                response=await client.post(f"http://127.0.0.1:{routes['port']}/charts/commit",
                    json={"chartId":cid,"baseRevision":rev,"commands":[{"type":"drawing.add","value":{"id":"native-product-anchor","tool":"hline","points":[{"time":1700000000000,"price":105}]}}],"syncChartIds":[]},
                    headers={"x-talyx-route-secret":routes["secret"],"x-talyx-workspace":ws})
                response.raise_for_status()
                rev=response.json()["revision"]
            response=await client.post(f"http://127.0.0.1:{routes['port']}/charts/save",
                json={"charts":[{"chartId":cid,"revision":rev}]},
                headers={"x-talyx-route-secret":routes["secret"],"x-talyx-workspace":ws})
            if response.status_code!=200:
                raise RuntimeError("Original Chart synthetic initial save failed")
        all_panels[0:0]=[panel("chart-panel","chart","chart.main",
            {"version":1,"layout":{"charts":[cid],"active":cid},"revisions":{cid:rev}},"Chart"),
            panel("market-panel","market","market.main",{"area":"watchlists","market":"a-shares","page":"overview",
                "list":"mine","mode":"conditions","data":"sources","getTab":"history"},"Market")]
    layout=saved_layout(*all_panels)
    if mode in ("workspace","native-plugins"):
        # Real Dockview v6 nested grid: left 55% Chart, right 45% Market/
        # Quant and Agent/Developer stacked. Every group has its own actual
        # visible module; Developer's persisted active scope exact.
        chart_leaf,market_leaf,quant_leaf,agent_leaf,developer_leaf=layout["layout"]["grid"]["root"]["data"]
        chart_leaf["size"]=550
        for leaf in (market_leaf,quant_leaf,agent_leaf,developer_leaf):leaf["size"]=500
        layout["layout"]["grid"]["root"]["data"]=[chart_leaf,{
            "type":"branch","size":450,"data":[
                {"type":"branch","size":500,"data":[market_leaf,quant_leaf]},
                {"type":"branch","size":500,"data":[agent_leaf,developer_leaf]}]}]
        layout["activePanelId"]="developer-panel"
    saved=await host.workspaces.save({"name":"Synthetic "+mode+" preview","workspace":layout},ws)
    loaded=await host.workspaces.load(saved["snapshotId"])
    if loaded["workspaceId"]!=ws or loaded["revision"]!=saved["revision"] or loaded["workspace"]!=layout:
        raise RuntimeError("Synthetic saved snapshot did not round-trip")
    workers={m:host.supervisor.processes[m].endpoint.pid for m in modules}
    audit=(profile/"worker-audit.log").read_text().splitlines()
    if any(f"ready {pid}" not in audit for pid in workers.values()) or any(line.startswith("blocked ") for line in audit):
        raise RuntimeError("Disposable worker audit admission failed")
    return {"snapshot":saved["snapshotId"],"revision":saved["revision"],"workers":workers}
