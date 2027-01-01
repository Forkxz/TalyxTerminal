"""Actually reconcile/release a mixed transaction and reopen original Host,
original Chart, and original Market handlers with no providers. Not a live UI
workspace mount; the exact native capture GUI is independently exercised.
"""
from __future__ import annotations
import asyncio
import json
import hashlib
import os
import sys
from pathlib import Path
import tempfile

import orjson
from host.instance import HostInstance
from host.native_dirty_save import read_journal
from live_native_dirty_release_fixture import seed_recovered
from native_dirty_recovery_fixture import evidence
from native_dirty_release_fixture import authorize_release,release
from live_native_editor_fixture import ROOT
from live_native_mixed_save_fixture import market_contents
from harness import running
from talyx_sdk.native_save_fence import admission_state

async def reopen(base,expected,original_market,original_pointers,preview=None):
    root=base/"data";i=read_journal(root).intent
    modules=base/"original-reopen";modules.mkdir(exist_ok=True)
    if not (modules/"chart").exists():
        (modules/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
        (modules/"market").symlink_to(base/"modules/market",target_is_directory=True)
    lock=HostInstance(root);lock.acquire({"fixture":"mixed-original-reopen"})
    try:
        async with running(base,official_root=modules,wait=("market","chart")) as p:
            saved=await p.host.workspaces.load(i.scope["snapshot"])
            assert saved==orjson.loads(expected[0])
            assert saved["workspace"]["panels"][1]["state"]["state"]==i.capture["marketState"]
            listed=await p.call("chart.read_chart",{"view":"list"},workspace=i.scope["workspace"])
            assert {r["chartId"]:r["revision"] for r in listed["charts"]}=={r[0]:r[2] for r in expected[1]}
            src=await p.call("market.read_source",{"view":"list"},workspace=i.scope["workspace"])
            watch=await p.call("market.read_watchlist",{"view":"list","includeQuotes":False,"limit":40},workspace=i.scope["workspace"])
            assert len(src["sources"])==1 and any(v["name"]=="Fixture BTC" for v in watch["watchlists"])
            assert evidence(root)[4:7]==expected and admission_state(root)=="clear"
            # Existing synthetic source+watchlist database remains exact;
            # no navigation state is fabricated from the Market worker.
            if preview:
                await native_preview(p,i,expected,preview)
            current=market_contents(root/"modules/market")
            changes=[k for k in original_market.keys()|current.keys() if current.get(k)!=original_market.get(k)]
            # Original startup may lazily create/rebuild its derived exchange
            # calendar schedule cache after the crash, before any native view.
            # Do not ignore any actual SQLite, watchlist, source or series change.
            calendar=[k for k in changes if k.startswith("calendar-cache/") and k.endswith(".npz") and k in current]
            pointers=[k for k in changes if k in original_pointers and k in current and k.endswith("/ohlcv.last.continuous.1m/pointer.json")]
            assert set(changes)==set(calendar+pointers) and (not pointers or preview is not None),changes
            if pointers:
                # Normal Chart observer may extend original Market's local
                # fetched coverage metadata. Require actual stored
                # immutable parts, data identity, rows, hashes and every
                # other object/file identical, not blanket-ignore pointer.
                seed=json.loads((root/"modules/market/native-market-fixture-scope.json").read_text())
                expected_key=f"series/{seed['instrumentId']}/ohlcv.last.continuous.1m/pointer.json"
                assert pointers==[expected_key]
                for k in pointers:
                    old=original_pointers[k];path=root/"modules/market"/k;new=json.loads(path.read_text())
                    changed={field for field in old.keys()|new.keys() if old.get(field)!=new.get(field)}
                    print("Original read-only Chart observer local series pointer fields",changed,"before",old,"after",new,flush=True)
                    # Original SeriesStore "have" means fetched coverage,
                    # not existence of rows. The actual observer asked for
                    # a seven-day history window from the local synthetic
                    # source; only coverage expanded, no revision or part
                    # data changed. Demand bounded monotonic coverage.
                    assert changed=={"spans"} and new["revision"]==old["revision"]
                    assert all(s=="have" and a<b and b-a<=14*24*3600*10**9 for a,b,s in new["spans"])
                    assert all(s=="have" and any(c<=a<b<=d for c,d,_ in new["spans"]) for a,b,s in old["spans"])
                    for name,sha in new.get("partHashes",{}).items():
                        assert name in new["parts"].values() and hashlib.sha256((path.parent/name).read_bytes()).hexdigest()==sha
            if calendar:
                import numpy as np
                for k in calendar:
                    with np.load(root/"modules/market"/k,allow_pickle=False) as cached:
                        assert set(cached.files)=={"fingerprint","timezone","days","opens","closes","break_start","break_end","midnights","close_offset_ns","regular_length"}
                        assert len(cached["days"])>0 and len(cached["days"])==len(cached["opens"])==len(cached["closes"])
                print("Original startup derived calendar cache generated/rebuilt:",calendar,flush=True)
    finally:lock.close()

async def native_preview(p,intent,expected,output):
    from PIL import Image
    from Xlib import X,display,protocol
    from Xlib.ext import xtest
    from live_native_module_attention import words,until
    conn=display.Display();root=conn.screen().root;proc=None
    try:
        proc=await asyncio.create_subprocess_exec(os.environ["TALYX_NATIVE_SHELL_BINARY"],
            "--host",f"ws://127.0.0.1:{p.port}/ws/bridge","--origin",f"http://127.0.0.1:{p.port}/",
            "--open-snapshot",intent.scope["snapshot"],"--disposable-mixed-preview",
            stdin=asyncio.subprocess.DEVNULL,stdout=asyncio.subprocess.PIPE,env=dict(os.environ,LIBGL_ALWAYS_SOFTWARE="1"))
        win=await until(lambda:next((w for w in root.query_tree().children if "Native Shell Preview" in (w.get_wm_name() or "")
                      and w.get_attributes().map_state==X.IsViewable),None))
        win.set_input_focus(X.RevertToParent,X.CurrentTime)
        def capture():
            geo=win.get_geometry();raw=win.get_image(0,0,geo.width,geo.height,X.ZPixmap,0xffffffff)
            return Image.frombytes("RGB",(geo.width,geo.height),raw.data,"raw","BGRX")
        async def has(word,box):
            async with asyncio.timeout(35):
                while True:
                    values=await asyncio.to_thread(words,capture(),box)
                    v=next((v for v in values if v["text"].lower().rstrip(".,:;")==word.lower()),None)
                    if v:return v
                    await asyncio.sleep(.2)
        async def click(word,box):
            v=await has(word,box)
            point=root.translate_coords(win,round(v["x"]+v["w"]/2),round(v["y"]+v["h"]/2))
            xtest.fake_input(conn,X.MotionNotify,x=point.x,y=point.y)
            xtest.fake_input(conn,X.ButtonPress,1);conn.sync();await asyncio.sleep(.08)
            xtest.fake_input(conn,X.ButtonRelease,1);conn.sync();await asyncio.sleep(.25)
        market=(830,100,1180,650);chart=(0,100,880,650)
        await has("restored",market);await has("Fixture",market);await has("saved",chart)
        capture().save(output/"main-reopened-inventory.png")
        # Restored state is read-only, no old editor ticket and no navigation writes.
        await click("Sources",market);await has("Fixture",market)
        await click("Open",chart)
        lease=await until(lambda:p.host.workspaces.native_chart_previews.get(intent.scope["workspace"]))
        assert lease.chart_id==intent.scope["chart"]
        # Actual observer lease proves the scope; wait for its real canvas UI
        # label (may include source-qualified BTC/USDT, not standalone symbol).
        await has("Back",chart)
        await has("Verified",chart)
        try:
            async with asyncio.timeout(35):
                while True:
                    shot=capture();tokens=await asyncio.to_thread(words,shot,chart)
                    if any(tokens[ix-1]["text"].isdigit() and int(tokens[ix-1]["text"])>0
                           and v["text"].lower()=="closed" and ix>0
                           and ix+1<len(tokens) and tokens[ix+1]["text"].lower()=="bars"
                           for ix,v in enumerate(tokens)):
                        shot.save(output/"main-reopened-chart.png");break
                    await asyncio.sleep(.2)
        except TimeoutError:
            capture().save(output/"locator-reopened-canvas.png")
            raise
        assert evidence(p.host.config.data_dir)[4:7]==expected
        assert not p.host.workspaces.native_chart_module_owners
        event=protocol.event.ClientMessage(window=win,client_type=conn.intern_atom("WM_PROTOCOLS"),
            data=(32,[conn.intern_atom("WM_DELETE_WINDOW"),X.CurrentTime,0,0,0]))
        win.send_event(event,event_mask=0);conn.sync()
        assert await asyncio.wait_for(proc.wait(),15)==0
        print("PASS actual fresh main Dock restored saved Market Watchlists and read-only Chart canvas; no old editor ticket",flush=True)
    finally:
        if proc is not None and proc.returncode is None:proc.terminate();await proc.wait()
        conn.close()

def main():
    with tempfile.TemporaryDirectory(prefix="talyx-native-dirty-recovery-market-",dir="/tmp") as name:
        base=Path(name);root=base/"data"
        output=Path(sys.argv[1]) if len(sys.argv)>1 else None
        if output:output.mkdir(parents=True,exist_ok=False)
        seed_recovered(base,"after_commit","finalize-commit",mixed=True,main_dock=output is not None)
        expected=evidence(root)[4:7]
        market=market_contents(root/"modules/market")
        pointers={str(p.relative_to(root/"modules/market")):json.loads(p.read_text())
                  for p in (root/"modules/market/series").rglob("pointer.json")}
        assert release(root,authorize_release(root))=="released"
        for ix in range(2):asyncio.run(reopen(base,expected,market,pointers,output if ix==1 else None))
        assert evidence(root)[4:7]==expected and admission_state(root)=="clear"
        print("PASS actual mixed recovered/released Host and original Chart/Market reopen twice: exact mixed snapshot navigation and both saved Chart rows; Market business files/rows unchanged; separately reported original derived calendar cache")

if __name__=="__main__":main()
