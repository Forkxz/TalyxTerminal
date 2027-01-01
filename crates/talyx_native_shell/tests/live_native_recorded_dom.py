"""Actual Shell Canvas + shared ChartScene recorded-only DOM, using the
original Market worker and Stage24 one-use scoped test transport. All data
synthetic; actual Host lease, fixed read_series fill:none, no live Market
book, replay manipulation, trading or production route.
"""
from __future__ import annotations
import asyncio
from contextlib import closing
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import sys
import tempfile
from urllib.parse import urlencode

import httpx
import websockets

from live_native_market_history import running,ROOT,canonical
from harness import route,window_state
from live_native_chart_module import wait_for

async def live_gui(p,gate,ws,saved,cid,rev,seed,d,mode,output):
    from Xlib import X,display,protocol
    from Xlib.ext import xtest
    from PIL import Image
    fixture=d/mode;fixture.mkdir()
    grant_file=fixture/"recorded-grant.json";report=fixture/"recorded-report.json"
    base=f"ws://127.0.0.1:{p.port}";origin=f"http://127.0.0.1:{p.port}"
    binary=os.environ["TALYX_RECORDED_FIXTURE_GUI"]
    env=dict(os.environ,TALYX_FIXTURE_HOST=base+"/ws/bridge",TALYX_FIXTURE_ORIGIN=origin,
        TALYX_FIXTURE_SNAPSHOT=saved["snapshotId"],TALYX_FIXTURE_GRANT_FILE=str(grant_file),
        LIBGL_ALWAYS_SOFTWARE="1")
    proc=await asyncio.create_subprocess_exec(binary,env=env)
    conn=None
    def status():
        try:return json.loads(report.read_text())
        except (FileNotFoundError,ValueError):return {}
    try:
        await wait_for(lambda:ws in p.host.workspaces.native_window_owners or proc.returncode is not None)
        assert proc.returncode is None and not p.host.workspaces.sessions
        owner=p.host.workspaces.native_window_owners[ws]
        await wait_for(lambda:owner.sequence>=2)
        conn=display.Display();root=conn.screen().root
        win=next(w for w in root.query_tree().children if "TALYX" in (w.get_wm_name() or ""))
        win.set_input_focus(X.RevertToParent,X.CurrentTime)
        async def click(x,y):
            point=root.translate_coords(win,x,y)
            xtest.fake_input(conn,X.MotionNotify,x=point.x,y=point.y)
            xtest.fake_input(conn,X.ButtonPress,1);conn.sync();await asyncio.sleep(.1)
            xtest.fake_input(conn,X.ButtonRelease,1);conn.sync();await asyncio.sleep(.3)
        await click(120,252);await asyncio.sleep(2)
        await click(266,304)
        await wait_for(lambda:ws in p.host.workspaces.native_chart_previews or proc.returncode is not None)
        assert proc.returncode is None
        lease=p.host.workspaces.native_chart_previews[ws]
        assert lease.chart_id==cid and not lease.revoked.is_set()
        # Read the actual original Chart document through its existing Host-
        # mediated read route, scoped by the real Canvas observer's session.
        # No direct worker secret, generic new route or forged window/Origin.
        async with httpx.AsyncClient(trust_env=False,follow_redirects=False,timeout=5) as client:
            read=await client.post(origin+"/m/chart/charts/open",headers={"x-talyx-session":lease.session,
                "x-talyx-workspace":ws},json={"chartId":cid})
            assert read.status_code==200,read.status_code
            chart=read.json()
        assert p.host.workspaces.native_chart_previews.get(ws) is lease and lease.module_valid()
        assert chart["chartId"]==cid and chart["revision"]==rev and chart["document"]["id"]==cid
        grant=gate.issue(lease,chart["document"],rev,seed,hold_result=mode=="late")
        # Explicit one-use synthetic grant through owner-private atomic test
        # file. No user desktop credentials or token printed/forwarded.
        tmp=grant_file.with_suffix(".tmp")
        with os.fdopen(os.open(tmp,os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600),"w") as f:
            f.write(canonical({"token":grant.token if mode!="denied" else "wrong-fixture-capability",
                "request":grant.expected}))
        os.replace(tmp,grant_file)
        if mode=="denied":
            await wait_for(lambda:status().get("state")=="refused" or proc.returncode is not None)
            assert proc.returncode is None
            failed=status()
            assert failed["cacheRecords"]==0 and not failed["recordedVisible"] and not failed["liveBook"]
            assert grant.dispatched==0
            print("Wrong fixture token: actual native Canvas refused, no cached DOM, zero Market dispatch")
        else:
            if mode=="visible":
                await wait_for(lambda:status().get("state") in ("recorded","refused") or proc.returncode is not None)
                assert proc.returncode is None
                shown=status()
                assert shown["state"]=="recorded",(shown,grant.dispatched,grant.provider_returned.is_set())
                assert shown["recordedVisible"] and not shown["liveBook"] and shown["cacheRecords"]==2
                assert shown["canonicalWidgetRows"] and shown["closedBars"]>=100 and shown["chartRevision"]==rev
                assert grant.dispatched==1 and grant.provider_returned.is_set()
                await asyncio.sleep(1)
                # Actual native eframe window, not a conceptual image.
                geo=win.get_geometry();snap=win.get_image(0,0,geo.width,geo.height,X.ZPixmap,0xffffffff)
                image=Image.frombytes("RGB",(geo.width,geo.height),snap.data,"raw","BGRX")
                assert image.size==(1180,760)
                image.save(output/"TalyxShell-Stage25-recorded-DOM-native.png")
                print("Actual native Canvas shared ChartScene/RecordedOnly DOM",shown,flush=True)
            else:
                await wait_for(lambda:grant.provider_returned.is_set() or proc.returncode is not None)
                assert proc.returncode is None and grant.dispatched==1
                assert status().get("cacheRecords",0)==0
            # Actual original ordinary Chart socket wins pre-shown. The late
            # mode has received the provider reply but fixture gate holds it.
            # Both modes must clear/retain zero recorded cache after revoke.
            async with websockets.connect(base+"/ws/bridge",origin=origin) as other:
                rival=json.loads((await other.recv()).split(b"\n")[0])
                normal=base+f"/m/chart/streams/chart/{cid}?"+urlencode({"talyx-session":rival["session"],"talyx-workspace":ws})
                async with websockets.connect(normal) as sock:
                    await sock.recv()
                    await wait_for(lambda:lease.revoked.is_set() and status().get("state") in ("reset","disposed","refused")
                                   and status().get("cacheRecords")==0)
                    await asyncio.sleep(1)
                    retired=status()
                    assert not retired["recordedVisible"] and not retired["liveBook"] and retired["cacheRecords"]==0
                    assert not p.host.workspaces.native_chart_previews
                    print(mode,"actual ordinary revocation; native cache retired",retired,flush=True)
        event=protocol.event.ClientMessage(window=win,client_type=conn.intern_atom("WM_PROTOCOLS"),
            data=(32,[conn.intern_atom("WM_DELETE_WINDOW"),X.CurrentTime,0,0,0]))
        win.send_event(event,propagate=False);conn.flush()
        assert await asyncio.wait_for(proc.wait(),10)==0
        await wait_for(lambda:not p.host.workspaces.native_chart_previews and not p.host.workspaces.native_window_owners)
    finally:
        if conn:conn.close()
        if proc.returncode is None:proc.kill();await proc.wait()

async def main():
    assert os.environ.get("TALYX_NATIVE_DISPOSABLE_MARKET")=="yes"
    os.environ["TALYX_RECORDED_DOM_FIXTURE"]="yes"
    output=Path(sys.argv[1]).resolve();output.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="talyx-native-market-dom-") as directory:
        d=Path(directory)
        async with running(d) as (p,gate):
            root=d/"data/modules/market"
            seed=json.loads((root/"native-market-fixture-scope.json").read_text())
            book_dir=root/"series"/seed["instrumentId"]/"order_book.last.continuous.1m"
            def book_bytes():
                return {str(f.relative_to(book_dir)):hashlib.sha256(f.read_bytes()).hexdigest()
                    for f in book_dir.rglob("*") if f.is_file()}
            original_book=book_bytes()
            assert original_book and any(x.endswith(".parquet") for x in original_book)
            ws=await p.workspace("Recorded DOM · synthetic fixture")
            chart=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":seed["instrumentId"],"timeframe":"1m"}},workspace=ws)
            cid,rev=chart["chartId"],chart["revision"]
            await route(p,"chart","POST","/charts/save",ws,{"charts":[{"chartId":cid,"revision":rev}]})
            state=window_state({"id":"chart","kind":"module:chart","state":{"panelType":"chart.main","state":{
                "version":1,"layout":{"arrangement":"1","charts":[cid],"active":cid},"revisions":{cid:rev},"opaque":[None,1]}}})
            saved=await p.host.workspaces.save({"name":"Recorded DOM · synthetic fixture","workspace":state},ws)
            path=p.host.workspaces._snapshot_path(saved["snapshotId"]);before=path.read_bytes()
            def rows():
                with closing(sqlite3.connect((d/"data/modules/chart/chart.db").as_uri()+"?mode=ro",uri=True)) as db:
                    db.execute("PRAGMA query_only=ON")
                    return db.execute("SELECT id,workspace,revision,document,saved_revision,saved_document FROM charts WHERE workspace=? ORDER BY id",(ws,)).fetchall()
            original=rows()
            for mode in ("visible","denied","late"):
                await live_gui(p,gate,ws,saved,cid,rev,seed,d,mode,output)
                assert rows()==original and path.read_bytes()==before and book_bytes()==original_book
            assert not (root/"unexpected-book-provider-fetch").exists()
            assert not (root/"unexpected-book-provider-live").exists()
            assert not p.host.workspaces.sessions
            print("Actual recorded-only native Shell/ChartScene DOM, exact Market page, wrong token and late revocation refusal, no stale cache, raw Chart/Market bytes preserved; no production route or live book")
if __name__=="__main__":asyncio.run(main())
