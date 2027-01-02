"""Real private product admission; no fake workspace shown or module mount."""
from __future__ import annotations
import json, os, socket, subprocess, sys, tempfile, time
from pathlib import Path
import httpx
from websockets.sync.client import connect
from websockets.exceptions import InvalidStatus
from live_native_integrated_workspace import wire
import native_shell_preview as launch

def main():
    mode="native-plugins"
    with tempfile.TemporaryDirectory(prefix="talyx-native-market-preview-") as folder, socket.socket() as reserved:
        profile=Path(folder)
        reserved.bind(("127.0.0.1",0))
        port=reserved.getsockname()[1]
        fd,writer=os.pipe()
        env=launch.child_environment(profile);env[launch.MODES[mode][3]]="yes"
        composed=os.environ.get("TALYX_PRODUCT_COMPOSED_NATIVE_MODULES")
        artifacts=None
        if composed:
            from scripts.native_product_runtime import freeze
            from scripts.native_product_composition import freeze as freeze_modules
            artifacts=freeze(launch.ROOT,profile)
            freeze_modules(launch.ROOT,profile,Path(composed).resolve())
        native_transport=os.environ.get("TALYX_PRODUCT_NATIVE_HOST_TRANSPORT")
        if native_transport:
            assert composed
            from scripts.native_host_transport import freeze as freeze_transport
            freeze_transport(profile,Path(native_transport).resolve())
        report=Path(sys.argv[1])
        with (profile/"host.log").open("wb") as log:
            host=subprocess.Popen([sys.executable,str(launch.SCRIPT),"--internal-demo-native-host" if native_transport else "--internal-demo-composed" if composed else "--internal-demo",mode,str(profile),str(reserved.fileno()),str(writer)],cwd=launch.ROOT,env=env,
                pass_fds=(reserved.fileno(),writer),stdin=subprocess.PIPE,stdout=log,stderr=subprocess.STDOUT,start_new_session=True)
            workers=launch.OwnedWorkers(host)
            os.close(writer);reserved.close()
            try:
                identity=launch.read_identity(fd,host,time.monotonic()+100,mode)
                ticket=identity.pop("layoutTicket")
                assert workers.verified(identity["workers"].values())
                health=launch.await_health(identity,host,time.monotonic()+10,mode)
                base=f"http://127.0.0.1:{port}"
                # The original ASGI guard must see actual request headers,
                # and the original bridge still owns Origin and session auth.
                with httpx.Client(trust_env=False,timeout=5) as check:
                    for headers_ in ({"Host":"nonlocal.invalid"},{"Forwarded":"for=127.0.0.1"}):
                        assert check.get(base+"/api/platform/health",headers=headers_).status_code==403
                for origin_,extra in ((None,None),("http://127.0.0.1:9",None),(base,[("Origin",base)])):
                    try:
                        with connect(f"ws://127.0.0.1:{port}/ws/bridge",origin=origin_,additional_headers=extra,proxy=None):
                            raise AssertionError("Original unauthorized Origin was accepted")
                    except InvalidStatus as error:
                        assert error.response.status_code==(400 if extra and not native_transport else 403)
                with connect(f"ws://127.0.0.1:{port}/ws/bridge",origin=base,proxy=None) as ws, httpx.Client(trust_env=False,timeout=5) as client:
                    welcome=json.loads(ws.recv(timeout=3).split(b"\n",1)[0])
                    saved=wire(ws,"platform.workspace.load",{"snapshotId":identity["snapshot"]})
                    scope={"snapshot":identity["snapshot"],"revision":identity["revision"]}
                    headers={"x-talyx-session":welcome["session"]}
                    url=base+"/_disposable/native-product-claim"
                    wrong=client.post(url,headers=headers,json={"ticket":"0"*64,**scope})
                    assert wrong.status_code==403,(wrong.status_code,wrong.text)
                    assert client.post(url,headers={"x-talyx-session":"foreign"},json={"ticket":ticket,**scope}).status_code==403
                    assert client.post(url,headers=headers,json={"ticket":ticket,**scope,"revision":"0"*64}).status_code==403
                    receipt=client.post(url,headers=headers,json={"ticket":ticket,**scope})
                    assert receipt.status_code==200,receipt.text
                    data=receipt.json()
                    assert data["workspaceId"]==saved["workspaceId"] and data["bootId"]==welcome["bootId"]
                    assert {m:v["pid"] for m,v in data["modules"].items()}==identity["workers"]
                    assert client.post(url,headers=headers,json={"ticket":ticket,**scope}).status_code==403
                    # Before a genuine UI mount, even authorized selected bridge
                    # cannot perform a plugin private read. No fake shown frame.
                    denied=client.post(base+"/m/agent/conversation",headers={**headers,"x-talyx-workspace":saved["workspaceId"]},json={"operation":"list","value":{}})
                    assert denied.status_code==403,denied.text
                    # Existing synthetic Chart record, genuine identity and
                    # original private route: before the actual workspace
                    # shows, even the selected session may not edit it.
                    from host.native_dirty_save import read_rows
                    rows=read_rows(profile/"host-data",saved["workspaceId"])
                    cid,_,rev,*_=rows[0]
                    payload={"chartId":cid,"baseRevision":rev,"commands":[{"type":"drawing.update","id":"native-product-anchor","patch":{"points":[{"time":1700000000000,"price":106}]}}],"syncChartIds":[]}
                    denied=client.post(base+"/m/chart/charts/commit",headers={**headers,"x-talyx-workspace":saved["workspaceId"]},json=payload)
                    assert denied.status_code==403 and read_rows(profile/"host-data",saved["workspaceId"])==rows
                    foreign_save=client.post(base+"/_disposable/native-product-save",headers={"x-talyx-session":"foreign"},json={})
                    premature_save=client.post(base+"/_disposable/native-product-save",headers=headers,json={})
                    assert foreign_save.status_code==409 and premature_save.status_code==409
                    assert foreign_save.json()["error"]["execution"]=="not_started" and premature_save.json()["error"]["execution"]=="not_started"

                    report.write_text(json.dumps({"originalWorkerCount":len(data["modules"]),"exactBoot":True,"wrongTicket":403,"foreignSession":403,"wrongRevision":403,"replay":403,"premount":403,"premountChartEdit":403,"foreignSave":409,"premountSave":409},indent=2))
                # Consumed claim cannot be reused from a fresh original
                # authenticated window even after the first socket closed.
                time.sleep(.25)
                with connect(f"ws://127.0.0.1:{port}/ws/bridge",origin=base,proxy=None) as fresh, httpx.Client(trust_env=False,timeout=5) as client:
                    new=json.loads(fresh.recv(timeout=3).split(b"\n",1)[0])["session"]
                    assert new!=welcome["session"]
                    for stale in ("",ticket):
                        assert client.post(url,headers={"x-talyx-session":new},json={"ticket":stale,**scope}).status_code==403
                value=json.loads(report.read_text());value["freshWindowConsumedOrEmptyTicket"]=403;report.write_text(json.dumps(value,indent=2))
                print("PASS real original Host/5 worker private claim, foreign/replay, unmounted action and empty/consumed ticket on fresh window denied",flush=True)
            finally:
                os.close(fd)
                host_exit=launch.stop(host);cleanup=workers.finish();assert cleanup["allExited"]
                if composed and report.exists():
                    proof=json.loads((profile/"native-runtime-proof.json").read_text())
                    assert host_exit==0 and proof["runtimeClosed"] and proof["restartActorClosed"] and not proof["remainingSocketOwners"]
                    assert len(proof["generations"])==1 and set(proof["generations"][0]["backends"])=={"agent","developer","quant","chart","market"}
                    value=json.loads(report.read_text());value.update(nativeRuntime=proof,nativeRuntimeArtifacts=artifacts,ownedWorkerCleanup=cleanup)
                    if native_transport:
                        transport=json.loads((profile/"native-host-transport-proof.json").read_text())
                        assert transport["singleAdoption"] and transport["listenerRetired"] and transport["originalRequestsRetired"]
                        assert transport["httpScopes"]>=10 and transport["websocketScopes"]>=5
                        value["nativeHostTransportProof"]=transport
                    value["originalHostAndOriginGuards"]=True
                    report.write_text(json.dumps(value,indent=2))
                if not report.exists():print((profile/"host.log").read_text()[-6000:],flush=True)
if __name__=="__main__":main()
