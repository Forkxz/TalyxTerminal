"""Real selected Host routing, original endpoints/callers, differential legacy oracle."""
from __future__ import annotations

import asyncio
from collections import Counter
from contextlib import contextmanager
import copy
import json
from pathlib import Path
import tempfile
import time
from unittest.mock import patch

import websockets
from websockets.exceptions import InvalidStatus

from live_host_catalog import setup, actual_host
from live_host_dependencies import fixture_module
from host import app as host_app
from host.native_catalog import NativeCatalogUnavailable
from talyx_sdk import i18n
from talyx_sdk.errors import ContractError
from tests.platform.harness import write_contract
from tests.platform.test_window import Window

ECHO_EXTRAS = """

@module.action(effects=["read"], callers=["module"])
async def route_restricted(input: Empty, call: Call) -> dict[str, Any]:
    "Fixture module-only route."
    return {"origin": call.caller.origin, "module": call.caller.module}

@module.action(effects=["read"])
async def route_publish(input: Empty, call: Call) -> Empty:
    "Fixture event publication."
    await CTX.publish("pinged", {"fixture": "exact"})
    return {}

@module.action(effects=["read"])
async def route_cross_module(input: Empty, call: Call) -> dict[str, Any]:
    "Fixture real worker dependency denial and original trigger exception."
    from talyx_sdk.errors import ContractError
    result = {}
    try:
        await CTX.call("consumer.state", {})
    except ContractError as exc:
        result["call"] = exc.code
    try:
        await CTX.subscribe("consumer.route_normal", {})
    except ContractError as exc:
        result["stream"] = exc.code
    subscription = await CTX.subscribe("consumer.route_trigger", {}, cursor=7)
    try:
        result["trigger"] = await anext(aiter(subscription))
    finally:
        await subscription.close()
    return result
"""
CONSUMER_EXTRAS = """

@module.action(effects=["read"])
async def route_probe(input: Empty, call: Call) -> dict[str, Any]:
    "Fixture actual worker calls a permitted module-only route."
    return await CTX.call("echo.route_restricted", {})

from collections.abc import AsyncIterator

@module.stream()
async def route_normal(params: Empty, call: Call) -> AsyncIterator[dict[str, Any]]:
    "Fixture ordinary subscription."
    yield {"ordinary":True}

@module.stream(cursor=True, trigger=True)
async def route_trigger(params: Empty, call: Call, cursor=None) -> AsyncIterator[dict[str, Any]]:
    "Fixture original trigger subscription with cursor."
    yield {"cursor":cursor, "module":call.caller.module}, 8
"""
def extend(path, text):
    path.write_text(path.read_text()+text,encoding="utf-8")

def outcome(h,cap,caller,kind,selected,authorize=True):
    previous=h.native_catalog
    try:
        if not selected:h.native_catalog=None
        if authorize:h.authorize(caller,cap,kind)
        route=h.resolve(cap,caller,kind)
        return ("route",route.module,id(route.endpoint) if route.endpoint is not None else None,route.effects,route.event)
    except ContractError as exc:return ("error",exc.to_dict())
    finally:h.native_catalog=previous

async def differential(h):
    assert h.native_catalog is not None
    callers=[{"origin":origin,"module":mid,"workspaceId":"fixture-scope"} for origin,mid in
        [("user",None),("ai",None),("code","echo"),("module","echo"),("module","consumer"),("module","late"),("module","missing")]]
    caps=["platform","platform.unknown", "platform.a:b:c","ghost", "ghost.action", "echo.", "echo.absent",
          "echo.greeter:consumer:polite.greet", "echo.greeter:consumer:rude.greet",
          "echo.greeter:missing:abc:rest","ghost.point:consumer:item","consumer.point:echo:t",
          "echo.greeter::rest","echo.greeter:consumer:","disabled_fixture.state","late.ping",
          "echo.route_restricted", "echo.route_publish"]
    # All actual platform declarations and every fixture declaration.
    plat=host_app.platform.module
    caps += ["platform."+n for d in (plat.actions,plat.events,plat.streams) for n in d]
    for mid in ("echo","consumer","late","disabled_fixture"):
        contract=h.catalog.modules[mid].contract
        caps += [mid+"."+n for k in ("actions","events","streams") for n in contract[k]]
    caps=list(dict.fromkeys(caps))
    results=Counter();times=[]
    for lang in ("en","zh-CN"):
        i18n.set_language(lang)
        try:
            for cap in caps:
                await asyncio.sleep(0)
                for caller in callers:
                    for kind in ("call","sub"):
                        old=outcome(h,cap,caller,kind,False)
                        start=time.perf_counter()
                        new=outcome(h,cap,caller,kind,True)
                        times.append((time.perf_counter()-start)*1000)
                        assert new==old,(cap,caller,kind,lang,old,new)
                        results[new[0]]+=1
        finally:i18n.set_language(h.language())
    # A collision in a disposable in-memory declaration proves event-before-
    # stream, call-before-event and extension-before-ordinary. No dispatch.
    contract=h.catalog.modules["echo"].contract
    action=copy.deepcopy(contract["actions"]["echo"])
    event=copy.deepcopy(contract["events"]["pinged"])
    stream=copy.deepcopy(contract["streams"]["ticks"])
    with patch.dict(contract["actions"],{"collision":action,"greeter:consumer:rest":action}),patch.dict(
        contract["events"],{"collision":event}),patch.dict(contract["streams"],{"collision":stream}):
        for cap in ("echo.collision","echo.greeter:consumer:rest"):
            for kind in ("call","sub"):
                for caller in callers:
                    a=outcome(h,cap,caller,kind,False);b=outcome(h,cap,caller,kind,True)
                    assert a==b,(cap,kind,a,b)
                    results[b[0]]+=1
    # Selected malformed one-colon extension, stale/mismatched exact
    # declaration owner and duplicate inventory fail closed.
    for cap in ("echo.point:consumer",):
        try:h.resolve(cap,callers[3],"call")
        except NativeCatalogUnavailable:pass
        else:raise AssertionError("Malformed extension accepted")
    native=h.native_catalog
    for facts in ({"owner":"other","actions":[],"streams":[],"events":[]},
                  {"owner":"echo","actions":["a","a"],"streams":[],"events":[]}):
        try:native.route_selection("echo.a","call",facts)
        except NativeCatalogUnavailable:pass
        else:raise AssertionError("Invalid declaration inventory accepted")
    times.sort()
    print("PASS original actual Host route+authorize differential",json.dumps(results,sort_keys=True),
          "capabilities",len(caps),"languages=2; collisions exact; selected overall p50/p99 ms",
          round(times[len(times)//2],3),round(times[int(.99*len(times))],3),flush=True)

async def rejected(window,cap,value,code,**kwargs):
    try:await window.call(cap,value,**kwargs)
    except RuntimeError as e:assert str(e)==code,(cap,str(e),code)
    else:raise AssertionError("Unexpected successful route: "+cap)
    return (cap,code)

def frame(head,value=None):
    return json.dumps(head).encode()+b"\n"+(json.dumps(value).encode() if value is not None else b"")

async def next_frame(ws):
    raw=await asyncio.wait_for(ws.recv(),5)
    head,_,body=raw.partition(b"\n")
    return json.loads(head),json.loads(body) if body else None

async def actual_subscriptions(p,window,uri,origin):
    # Real original worker stream and event delivery through genuine window
    # bridge. Use one raw socket for these subscriptions and the normal
    # Window wrapper for the triggering worker call.
    async with websockets.connect(uri,origin=origin,proxy=None,max_size=None) as ws:
        welcome,_=await next_frame(ws);assert welcome["t"]=="welcome"
        await ws.send(frame({"t":"sub","id":"event","sub":"event","cap":"echo.pinged"},{}))
        ack,_=await next_frame(ws);assert ack["t"]=="result" and ack["id"]=="event"
        await window.call("echo.route_publish",{})
        item,body=await next_frame(ws);assert item["t"]=="item" and item["sub"]=="event" and body=={"fixture":"exact"}
        await ws.send(frame({"t":"unsub","sub":"event"}))
        await ws.send(frame({"t":"sub","id":"stream","sub":"stream","cap":"echo.ticks"},{"every":.05}))
        ack,_=await next_frame(ws);assert ack["t"]=="result" and ack["id"]=="stream"
        item,body=await next_frame(ws);assert item["t"]=="item" and item["sub"]=="stream" and body["n"]>=1
        await ws.send(frame({"t":"unsub","sub":"stream"}))

async def exercise(base,selected):
    official,user=setup(base)
    fixture_module(user/"installed-modules","route_leaf",{})
    for mode in ("python","rust"):
        marker=base/mode/"platform/modules.json"
        current=json.loads(marker.read_text());current["disabled"].append("route_leaf")
        marker.write_text(json.dumps(current))
    extend(official/"echo/backend/entry.py",ECHO_EXTRAS);write_contract(official/"echo")
    extend(official/"consumer/backend/entry.py",CONSUMER_EXTRAS);write_contract(official/"consumer")
    async with actual_host(base,official,user,selected) as (p,ops):
        h=p.host;origin=h.config.ui_url.rstrip("/");uri=f"ws://127.0.0.1:{p.port}/ws/bridge"
        if selected:await differential(h)
        for denied_origin in (None,"null","http://127.0.0.1:1"):
            try:
                async with websockets.connect(uri,origin=denied_origin,proxy=None):pass
            except InvalidStatus:pass
            else:raise AssertionError("Foreign origin registered")
        results=[]
        async with websockets.connect(uri,origin=origin,proxy=None,max_size=None) as ws:
            window=Window(ws);welcome=await window.start();assert welcome["session"]
            workspace=await p.workspace("route fixture")
            identity=await window.call("echo.whoami",{},ws=workspace,module="consumer")
            assert identity["origin"]=="user" and identity["module"] is None and identity["workspaceId"]==workspace
            results.append(await rejected(window,"echo.whoami",{},"permission_denied",**{"from":{"origin":"ai","module":"echo"}}))
            results.append(await rejected(window,"echo.whoami",{},"target_gone",ws="not-open"))
            results.append(await rejected(window,"platform.secrets.set",{"key":"fixture","value":"not-a-secret"},"permission_denied"))
            results.append(await rejected(window,"echo.route_restricted",{},"permission_denied"))
            assert await window.call("consumer.route_probe",{})=={"origin":"module","module":"consumer"}
            assert await window.call("echo.route_cross_module",{})=={
                "call":"permission_denied","stream":"permission_denied","trigger":{"cursor":7,"module":"echo"}}
            results.append(await rejected(window,"echo.greeter:consumer:polite.greet",{"name":"Ann"},"permission_denied"))
            expected={"echo:own":{"text":"Hi Ann"},"consumer:polite":{"text":"Hello Ann"},"consumer:rude":{"error":"invalid_output"},"not text":{"error":"invalid_output"}}
            # The helper setup includes other_fixture, disabled_fixture
            # implementations. Existing actual owner extension validation
            # must still return the original three fixture results.
            greetings=await window.call("echo.greet_all",{})
            assert all(greetings.get(k)==v for k,v in expected.items()),greetings
            impersonation=await window.call("echo.impersonate",{"text":workspace})
            assert impersonation["as_user"]=={"error":"permission_denied"} and impersonation["as_ai"]=={"error":"permission_denied"}
            assert impersonation["unknown_workspace"]=={"error":"permission_denied"}
            assert impersonation["own_workspace"]["module"]=="echo" and impersonation["own_workspace"]["origin"]=="module"
            for cap,code in [("ghost.action","unknown_capability"),("platform.absent","unknown_capability"),
                             ("echo.absent","unknown_capability"),("echo.ticks","unknown_capability"),
                             ("disabled_fixture.state","unavailable"),("late.ping","unavailable")]:
                results.append(await rejected(window,cap,{},code))
            await actual_subscriptions(p,window,uri,origin)
            # Real disabled -> enabled -> disabled and endpoint replacement.
            results.append(await rejected(window,"route_leaf.ping",{},"unavailable"))
            await window.call("platform.modules.enable",{"id":"route_leaf"});await p.ready("route_leaf")
            first_leaf=p.process("route_leaf").endpoint
            assert (await window.call("route_leaf.ping",{}))["readyAt"]
            await window.call("platform.modules.disable",{"id":"route_leaf"})
            results.append(await rejected(window,"route_leaf.ping",{},"unavailable"))
            await window.call("platform.modules.enable",{"id":"route_leaf"});await p.ready("route_leaf")
            assert p.process("route_leaf").endpoint is not first_leaf and (await window.call("route_leaf.ping",{}))["readyAt"]
            before=await window.call("echo.whoami",{})
            old_endpoint=p.process("echo").endpoint
            results.append(await rejected(window,"echo.route_added",{},"unknown_capability"))
            extend(official/"echo/backend/entry.py",'''
@module.action(effects=["read"])
async def route_added(input: Empty, call: Call) -> dict[str, Any]:
    "New fixture route after actual reload."
    return {"new":True}
''')
            # Without regenerating its actual contract, the genuine worker
            # fails activation. A stale ready endpoint must not be reused.
            await window.call("platform.modules.reload",{"id":"echo"})
            deadline=time.monotonic()+15
            # Original _ready marks failure before its asynchronous stop
            # retires the endpoint. Wait for both observations, never admit
            # a failed-but-still-connected worker as a completed stop.
            while (p.process("echo").state!="failed" or p.process("echo").endpoint is not None) and time.monotonic()<deadline:
                await asyncio.sleep(.05)
            assert p.process("echo").state=="failed" and p.process("echo").endpoint is None
            results.append(await rejected(window,"echo.whoami",{},"unavailable"))
            results.append(await rejected(window,"echo.route_added",{},"unknown_capability"))
            # The original contract generator, followed by original reload,
            # loads the new declaration. Merely changing a file is not enough.
            write_contract(official/"echo")
            results.append(await rejected(window,"echo.route_added",{},"unknown_capability"))
            await window.call("platform.modules.reload",{"id":"echo"})
            await p.ready("echo")
            after=await window.call("echo.whoami",{})
            assert after["pid"]!=before["pid"] and p.process("echo").endpoint is not old_endpoint
            assert await window.call("echo.route_added",{})=={"new":True}
            caller={"origin":"user","module":None,"workspaceId":None}
            assert h.resolve("echo.route_added",caller,"call").endpoint is p.process("echo").endpoint
            # Actual worker crash with in-flight call: original Router must
            # return provider_restarted, route next call to new endpoint.
            pending=asyncio.create_task(window.call("echo.slow",{"seconds":30}))
            await asyncio.sleep(.3);p.process("echo").job.terminate()
            try:await asyncio.wait_for(pending,10)
            except RuntimeError as e:assert str(e)=="provider_restarted",str(e)
            else:raise AssertionError("Lost reply accepted")
            await p.ready("echo",seconds=15)
            final=await window.call("echo.whoami",{})
            assert final["pid"]!=after["pid"] and h.resolve("echo.route_added",caller,"call").endpoint is p.process("echo").endpoint
            assert await window.call("echo.route_added",{})=={"new":True}
            # Selected backend failure must not invoke original legacy
            # route resolution or forward a real worker action.
            if selected:
                with patch.object(h.native_catalog,"route_selection",side_effect=NativeCatalogUnavailable()):
                    assert await rejected(window,"echo.whoami",{},"unavailable")==("echo.whoami","unavailable")
                assert (await window.call("echo.whoami",{}))["pid"]==final["pid"]
                assert ops["route-selection"]>25
                print("PASS actual selected Rust route operations",json.dumps(ops,sort_keys=True),flush=True)
            else:
                assert not ops
            print("PASS actual authenticated WS/worker: identities, caller restrictions, extensions, real event+stream, unknown/disabled/unstarted, actual disabled/re-enabled/new endpoint, genuine failed activation, reload new route and PID, module dependency denial and trigger cursor, actual worker kill and new endpoint", "rust" if selected else "python",flush=True)
            return results

async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-host-route-live-") as path:
        root=Path(path)
        a=await exercise(root/"default",False)
        b=await exercise(root/"selected",True)
        assert a==b,(a,b)
        print("PASS original default and selected Rust actual route/caller outcomes; no fallback on selected failure",flush=True)

if __name__=="__main__":asyncio.run(main())
