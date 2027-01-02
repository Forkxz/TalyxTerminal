"""Disposable A/B actual Electron and egui single Chart panel benchmark.

No Market/provider migration; use the existing deterministic synthetic test
Market worker, exact original Chart worker, original installer-built frontend.
The original Host retains auth/transport. Native Runtime excludes Chart/Market;
its same-SDK matched measurements are a separate benchmark, not desktop C.
"""
from __future__ import annotations
import argparse, asyncio, contextlib, hashlib, json, math, os, secrets, shutil, signal, socket, sqlite3, subprocess, sys, tempfile, threading, time
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
sys.path[:0]=[str(ROOT),str(ROOT/"sdk")]
def emit(**data): print(json.dumps(data,sort_keys=True),flush=True)
async def host_child(profile, package, anchor):
    # Internal private child: never reuse or accept an existing data profile.
    if (not profile.name.startswith("talyx-native-performance-") or profile.is_symlink()
            or profile.stat().st_uid!=os.getuid() or profile.stat().st_mode&0o077
            or any((profile/name).exists() for name in ("official","data","user"))):
        raise RuntimeError("Expected a new owner-private disposable benchmark profile")
    import uvicorn
    from host.app import Host,HostConfig
    from host.server import create_app,server_options
    from host.instance import HostInstance
    from host.secrets import MemorySecrets
    from tests.platform.harness import prepare,Running,route
    from scripts.native_shell_demo import panel,saved_layout
    # Private fixture only; use original copied Market test worker, not an
    # actual external provider. Exact deterministic base and values across runs.
    official=profile/"official"; prepare(official,("market",))
    entry=official/"market/backend/entry.py"; source=entry.read_text()
    start=source.index("START = ");end=source.index("SESSIONS:",start)
    source=source[:start]+f"""import math
START = {anchor} - 240 * MINUTE
HISTORY = []
for i in range(120):
    op = 100.0+i*.13+4*math.sin(i/7.0)
    close=op+1.4*math.sin(i*1.7)
    HISTORY.append({{"time":START+i*MINUTE,"open":op,"high":max(op,close)+.7,"low":min(op,close)-.6,"close":close,"volume":1.0+i%7}})
"""+source[end:]
    entry.write_text(source)
    shutil.copytree(package/"modules/chart",official/"chart",ignore=shutil.ignore_patterns("__pycache__"))
    # Only original private disposable token; never an existing user token.
    reserved=socket.socket();reserved.bind(("127.0.0.1",0));reserved.listen(128);port=reserved.getsockname()[1]
    origin=f"http://127.0.0.1:{port}/";data=profile/"data";token=secrets.token_urlsafe(32)
    lock=HostInstance(data);lock.acquire({"port":port,"uiUrl":origin,"desktopToken":token})
    host=Host(HostConfig(data_dir=data,user_dir=profile/"user",port=port,official_root=official,
                         only={"market","chart"},ui_url=origin,desktop=False,desktop_token=token,
                         web_dist=package/"web/dist",secrets_store=MemorySecrets(),signal_port=-1))
    server=uvicorn.Server(uvicorn.Config(create_app(host),**server_options(port)))
    serving=asyncio.create_task(server.serve(sockets=[reserved]))
    try:
        while not server.started:
            if serving.done():serving.result()
            await asyncio.sleep(.02)
        p=Running(host,port);await p.ready("market","chart",seconds=60)
        workspace=(await p.call("platform.workspace.open",{"name":"Synthetic benchmark","show":False}))["workspaceId"]
        chart=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":"okx:BTC/USDT","timeframe":"1m"}},workspace=workspace)
        cid,rev=chart["chartId"],chart["revision"]
        await route(p,"chart","POST","/charts/save",workspace,{"charts":[{"chartId":cid,"revision":rev}]})
        state=saved_layout(panel("chart-panel","chart","chart.main",{"version":1,"layout":{"charts":[cid],"active":cid},"revisions":{cid:rev}},"Chart"))
        saved=await host.workspaces.save({"name":"Synthetic benchmark","workspace":state},workspace)
        snap_path=host.workspaces._snapshot_path(saved["snapshotId"]);original=snap_path.read_bytes()
        def rows():
            with contextlib.closing(sqlite3.connect((data/"modules/chart/chart.db").as_uri()+"?mode=ro",uri=True)) as db:
                return db.execute("SELECT id,workspace,revision,document,saved_revision,saved_document FROM charts WHERE workspace=? ORDER BY id",(workspace,)).fetchall()
        before=rows()
        emit(event="ready",port=port,workspace=workspace,snapshot=saved["snapshotId"],revision=saved["revision"],chart=cid,
             workers={m:p.process(m).endpoint.pid for m in ("market","chart")})
        while True:
            line=await asyncio.to_thread(sys.stdin.readline)
            if not line:break
            cmd=json.loads(line)
            if cmd["op"]=="status":
                emit(event="status",subscribers=(await p.call("market.subscribers"))["sessions"],
                     observer=workspace in host.workspaces.native_chart_previews,
                     owner_sequence=getattr(host.workspaces.native_window_owners.get(workspace),"sequence",0),
                     ordinary=workspace in host.workspaces.chart_window_streams,
                     snapshot_unchanged=snap_path.read_bytes()==original,rows_unchanged=before==rows())
            elif cmd["op"]=="push":
                result=await p.call("market.push",{"close":cmd["close"]})
                emit(event="pushed",seq=cmd["seq"],subscribers=result["sessions"])
            elif cmd["op"]=="stop":
                emit(event="verify",snapshot_unchanged=snap_path.read_bytes()==original,rows_unchanged=before==rows())
                break
            else:raise AssertionError("invalid private benchmark command")
    finally:
        server.should_exit=True;await serving;lock.close();reserved.close()

class HostChild:
    def __init__(self,profile,package,anchor,env,log):
        self.log=log.open("w")
        self.proc=subprocess.Popen([sys.executable,"-B",__file__,"--host-child",str(profile),"--package",str(package),"--anchor",str(anchor)],
                                   stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=self.log,env=env,text=True,bufsize=1,start_new_session=True)
        try: self.ready=self.read("ready",90)
        except BaseException:
            if self.proc.poll() is None:
                self.proc.stdin.close()
                try:self.proc.wait(timeout=12)
                except subprocess.TimeoutExpired:
                    os.killpg(self.proc.pid,signal.SIGTERM);self.proc.wait(timeout=10)
            self.log.close()
            raise
    def read(self,kind,timeout):
        import select
        deadline=time.monotonic()+timeout
        while time.monotonic()<deadline:
            if not select.select([self.proc.stdout],[],[],.2)[0]:continue
            s=self.proc.stdout.readline()
            if not s:raise RuntimeError(f"Host exited {self.proc.poll()}")
            try:x=json.loads(s)
            except ValueError:continue
            if x.get("event")==kind:return x
        raise TimeoutError("Host "+kind)
    def cmd(self,op,event=None,**extra):
        self.proc.stdin.write(json.dumps({"op":op,**extra})+"\n");self.proc.stdin.flush()
        return self.read(event or op,20)
    def close(self):
        try:
            if self.proc.poll() is None:
                result=self.cmd("stop","verify");assert result["snapshot_unchanged"] and result["rows_unchanged"],result
                self.proc.stdin.close();assert self.proc.wait(timeout=15)==0
        finally:
            if self.proc.poll() is None:
                os.killpg(self.proc.pid,signal.SIGTERM);self.proc.wait(timeout=10)
            self.log.close()

def capture(window,roi=None):
    from Xlib import X
    import numpy as np
    geo=window.get_geometry()
    x,y,w,h=roi or (0,0,geo.width,geo.height)
    image=window.get_image(x,y,w,h,X.ZPixmap,0xffffffff)
    return np.frombuffer(image.data,dtype=np.uint8).reshape(h,w,4)[:,:,:3][:,:,::-1].copy()

def save_rgb(image,path):
    from PIL import Image
    Image.fromarray(image).save(path)

def find_window(d,timeout=30,proc=None):
    from Xlib import X
    root=d.screen().root;end=time.monotonic()+timeout
    while time.monotonic()<end:
        if proc is not None and proc.poll() is not None:raise RuntimeError(f"Actual GUI exited {proc.returncode} before any window")
        for w in root.query_tree().children:
            try:
                if "TALYX" in (w.get_wm_name() or "") and w.get_attributes().map_state==X.IsViewable and w.get_geometry().width>800:
                    return w
            except Exception:continue
        time.sleep(.02)
    raise TimeoutError("actual TALYX X11 window")

def click(d,w,x,y):
    from Xlib import X
    from Xlib.ext import xtest
    point=d.screen().root.translate_coords(w,x,y)
    xtest.fake_input(d,X.MotionNotify,x=point.x,y=point.y);xtest.fake_input(d,X.ButtonPress,1);d.sync()
    time.sleep(.05);xtest.fake_input(d,X.ButtonRelease,1);d.sync()

def cdp(port, workspace, deadline=20):
    import urllib.request, websocket
    until=time.monotonic()+deadline
    while time.monotonic()<until:
        try:
            with urllib.request.urlopen(f"http://127.0.0.1:{port}/json/list",timeout=1) as res:entries=json.load(res)
            for e in entries:
                if workspace in e.get("url","") and e.get("type")=="page":
                    return websocket.create_connection(e["webSocketDebuggerUrl"],timeout=2,suppress_origin=True)
        except Exception:pass
        time.sleep(.02)
    raise TimeoutError("Electron workspace CDP target")
def evaluate(ws,expr):
    ident=secrets.randbits(24)
    ws.send(json.dumps({"id":ident,"method":"Runtime.evaluate","params":{"expression":expr,"returnByValue":True}}))
    while True:
        result=json.loads(ws.recv())
        if result.get("id")==ident:
            return result.get("result",{}).get("result",{}).get("value")
def stop_gui(proc):
    if proc.poll() is None:
        os.killpg(proc.pid,signal.SIGTERM)
        try:proc.wait(timeout=8)
        except subprocess.TimeoutExpired:os.killpg(proc.pid,signal.SIGKILL);proc.wait(timeout=4)
def child_env(profile):
    # No inherited tokens/provider proxies or user paths.
    env={k:os.environ[k] for k in ("PATH","DISPLAY","XAUTHORITY","LANG","LC_ALL","LIBGL_ALWAYS_SOFTWARE") if k in os.environ}
    for k,n in (("HOME","home"),("XDG_CONFIG_HOME","config"),("XDG_CACHE_HOME","cache"),("XDG_DATA_HOME","xdg-data"),("TMPDIR","tmp")):
        p=profile/n;p.mkdir(exist_ok=True);env[k]=str(p)
    env.update(PYTHONPATH=os.environ["PYTHONPATH"],PYTHONDONTWRITEBYTECODE="1",TALYX_NO_AUTO_LAUNCH="1",
               PYTHONNOUSERSITE="1",LIBGL_ALWAYS_SOFTWARE="1",NO_PROXY="127.0.0.1,localhost")
    return env

def trial(mode, args, run):
    from Xlib import display,X
    profile=Path(tempfile.mkdtemp(prefix="talyx-native-performance-"))
    env=child_env(profile);host=None;gui=None;d=None;ws=None;log=None
    try:
        stamp=time.perf_counter()
        host=HostChild(profile,args.package,args.anchor,env,args.out/f"{mode}-{run}-host.log")
        host_ready=time.perf_counter()-stamp; info=host.ready
        emit(event="host-ready",mode=mode,seconds=host_ready)
        origin=f"http://127.0.0.1:{info['port']}/"
        if mode=="A":
            sock=socket.socket();sock.bind(("127.0.0.1",0));port=sock.getsockname()[1];sock.close()
            cmd=[str(args.electron),str(ROOT/"desktop"),"--no-sandbox","--disable-gpu","--disable-background-networking",
                 "--disable-component-update","--disable-sync","--no-first-run",f"--remote-debugging-port={port}",
                 "--attach","--data-root",str(profile/"data"),"--profile",str(profile/"electron"),
                 "--backend-port",str(info["port"]),"--ui-url",origin,"--workspace-id",info["workspace"]]
        else:
            cmd=[str(args.native),"--host",f"ws://127.0.0.1:{info['port']}/ws/bridge","--origin",origin,
                 "--open-snapshot",info["snapshot"]]
        log=(args.out/f"{mode}-{run}-gui.log").open("w")
        stamp=time.perf_counter();gui=subprocess.Popen(cmd,env=env,stdout=log,stderr=log,start_new_session=True)
        d=display.Display();win=find_window(d,45,gui);shown=time.perf_counter()-stamp
        win.set_input_focus(X.RevertToParent,X.CurrentTime);d.sync()
        # Force a common physical viewport for both apps (actual X11 resize,
        # not a render emulator). No window manager in this private display.
        win.configure(x=0,y=0,width=1180,height=760);d.sync()
        time.sleep(.5)
        save_rgb(capture(win),args.out/f"{mode}-{run}-initial.png")
        if mode=="A":
            ws=cdp(port,info["workspace"])
            until=time.monotonic()+25
            while time.monotonic()<until:
                detail=evaluate(ws,"({text:[...document.querySelectorAll('.chart-legend-title')].map(x=>x.parentElement.parentElement.innerText),canvases:document.querySelectorAll('canvas').length})")
                if detail and detail["canvases"] and detail["text"] and all("O" in t and "H" in t and "L" in t for t in detail["text"]):break
                time.sleep(.025)
            else:raise AssertionError(f"Original chart not usable: {detail}")
            emit(event="original-ready-dom",detail=detail)
        else:
            click(d,win,120,245);time.sleep(1)
            save_rgb(capture(win),args.out/f"{mode}-{run}-inspect.png")
            click(d,win,265,304)
            until=time.monotonic()+25
            while time.monotonic()<until:
                status=host.cmd("status")
                if status["observer"] and status["subscribers"]>0:break
                time.sleep(.025)
            else:raise AssertionError("Native Chart observer not mounted")
        # Pilot captures actual populated canvas, later use per-mode fixed
        # independently reviewed ROIs to make a common visible-change metric.
        ready=host.cmd("status");assert ready["subscribers"]>0
        save_rgb(capture(win),args.out/f"{mode}-{run}-populated.png")
        emit(event="populated-pilot",mode=mode,launch_s=time.perf_counter()-stamp,window_s=shown,host_status=ready)
        for seq,close in enumerate((123.,112.,127.)):
            host.cmd("push","pushed",seq=seq,close=close)
            time.sleep(.5);save_rgb(capture(win),args.out/f"{mode}-{run}-bar{seq}.png")
        if ws:ws.close();ws=None
    finally:
        if ws:ws.close()
        if gui:stop_gui(gui)
        if d:d.close()
        if log:log.close()
        if host:host.close()
        shutil.rmtree(profile,ignore_errors=True)

def changed(a,b):
    import numpy as np
    return int(np.count_nonzero(np.max(np.abs(a.astype(np.int16)-b.astype(np.int16)),axis=2)>8))

def wait_visual(window,roi,before,stamp,timeout=2,min_pixels=25):
    """First sampled visible pixel delta; XGetImage polling upper bound."""
    last=time.perf_counter();polls=[]
    while time.perf_counter()-stamp<timeout:
        image=capture(window,roi);now=time.perf_counter();polls.append((now-last)*1000);last=now
        if changed(before,image)>=min_pixels:
            return {"latency_ms":(now-stamp)*1000,"changed_pixels":changed(before,image),"poll_intervals_ms":polls},image
        time.sleep(.004)
    return {"latency_ms":None,"changed_pixels":0,"poll_intervals_ms":polls},before

def sample_tree(roots,stop,records,t0):
    import psutil
    while not stop.is_set():
        processes={};complete=True
        for root in roots:
            try:
                proc=psutil.Process(root)
                for member in [proc]+proc.children(recursive=True):
                    try:
                        m=member.memory_full_info();c=member.cpu_times();key=f"{member.pid}:{member.create_time():.6f}"
                        processes[key]={"pss":m.pss,"rss":m.rss,"cpu_s":c.user+c.system}
                    except (psutil.Error,OSError,AttributeError):complete=False
            except psutil.Error:complete=False
        records.append({"at_s":time.perf_counter()-t0,"complete":complete and bool(processes),
            "pss_bytes":sum(x["pss"] for x in processes.values()),"rss_sum_bytes":sum(x["rss"] for x in processes.values()),
            "cpu_s":sum(x["cpu_s"] for x in processes.values()),"processes":processes})
        stop.wait(.10)

def graceful_native(d,win,proc):
    from Xlib import X,protocol
    event=protocol.event.ClientMessage(window=win,client_type=d.intern_atom("WM_PROTOCOLS"),
            data=(32,[d.intern_atom("WM_DELETE_WINDOW"),X.CurrentTime,0,0,0]))
    win.send_event(event,propagate=False);d.flush()
    assert proc.wait(timeout=15)==0

def native_measure(args,run):
    """First/warm process launch on the same ready Host; then actual input/bar
    sequence. This is B-only if original Electron cannot launch."""
    import numpy as np
    from Xlib import display,X
    from Xlib.ext import xtest
    from PIL import Image
    profile=Path(tempfile.mkdtemp(prefix="talyx-native-performance-"))
    env=child_env(profile);host=None;gui=None;d=None;log=None
    result={"run":run,"starts":[],"pointer":[],"bar":[],"burst":None}
    try:
        stamp=time.perf_counter();host=HostChild(profile,args.package,args.anchor,env,args.out/f"B-{run}-host.log")
        result["host_to_seeded_ready_s"]=time.perf_counter()-stamp
        info=host.ready;origin=f"http://127.0.0.1:{info['port']}/"
        # The same read-only snapshot, no re-seeding or market updates between
        # first and warm frontend launches. OS cache not flushed.
        cmd=[str(args.native),"--host",f"ws://127.0.0.1:{info['port']}/ws/bridge","--origin",origin,"--open-snapshot",info["snapshot"]]
        template=np.array(Image.open(args.inspect_template).convert("RGB"))
        bx,by,bw,bh=args.button_roi
        template=template[by:by+bh,bx:bx+bw,:]
        for launch in ("first","warm"):
            log=(args.out/f"B-{run}-{launch}-gui.log").open("w")
            samples=[];stop=threading.Event();t0=time.perf_counter()
            gui=subprocess.Popen(cmd,env=env,stdout=log,stderr=log,start_new_session=True)
            sampler=threading.Thread(target=sample_tree,args=([host.proc.pid,gui.pid],stop,samples,t0),daemon=True);sampler.start()
            d=display.Display()
            try:
                win=find_window(d,30,gui);shown=time.perf_counter()-t0
                win.set_input_focus(X.RevertToParent,X.CurrentTime);win.configure(x=0,y=0,width=1180,height=760);d.sync()
                deadline=time.monotonic()+25
                while time.monotonic()<deadline:
                    status=host.cmd("status")
                    if status["owner_sequence"]>=2:break
                    time.sleep(.02)
                else:raise TimeoutError("native original owner not presented")
                click(d,win,120,245)
                # Wait for the actual inspected Open native canvas button
                # pixels in the independently captured pilot template.
                deadline=time.monotonic()+20
                while time.monotonic()<deadline:
                    candidate=capture(win,args.button_roi)
                    if changed(candidate,template)<=round(bw*bh*.12):break
                    time.sleep(.012)
                else:raise TimeoutError("actual canvas open control did not paint")
                click(d,win,265,304)
                # A populated frame is independently identified by visible
                # candlestick color count within the pilot-reviewed plot ROI
                # plus the real original scoped observer and Market subscriber.
                deadline=time.monotonic()+25
                while time.monotonic()<deadline:
                    pixels=capture(win,args.roi);r,g,b=[pixels[:,:,i].astype(np.int16) for i in range(3)]
                    colors=int(np.count_nonzero(((g>r+25)&(g>b+10))|((r>g+35)&(r>b+15))))
                    st=host.cmd("status")
                    if st["observer"] and st["subscribers"]>0 and colors>=args.min_candle_pixels:break
                    time.sleep(.015)
                else:raise TimeoutError("actual scoped native chart did not paint prices")
                populated=time.perf_counter()-t0
                save_rgb(capture(win),args.out/f"B-{run}-{launch}-populated.png")
                start={"launch":launch,"window_s":shown,"populated_s":populated,
                       "plot_color_pixels":colors,"sampled_process_tree":samples}
                result["starts"].append(start)
                emit(event="native-populated",run=run,launch=launch,window_s=shown,populated_s=populated,plot_color_pixels=colors)
                if launch=="warm":
                    # Stop all incoming test-data changes during actual pointer
                    # responsiveness. XGetImage does not include cursor sprite.
                    x,y,w,h=args.roi;root=d.screen().root
                    def move(px,py):
                        point=root.translate_coords(win,px,py)
                        xtest.fake_input(d,X.MotionNotify,x=point.x,y=point.y);d.sync()
                    move(x+w//2,y+h//2);time.sleep(.2)
                    for seq in range(args.samples):
                        before=capture(win,args.roi)
                        stamp=time.perf_counter();move(x+w//4 if seq%2==0 else x+3*w//4,y+h//3 if seq%2==0 else y+2*h//3)
                        data,_=wait_visual(win,args.roi,before,stamp)
                        result["pointer"].append({"seq":seq,**data})
                        time.sleep(.075)
                    move(15,15);time.sleep(.2)
                    save_rgb(capture(win),args.out/f"B-{run}-before-bars.png")
                    for seq in range(args.samples):
                        before=capture(win,args.roi);close=114.+(seq%7)*.5+(8. if seq%2 else 0.)
                        stamp=time.perf_counter();receipt=host.cmd("push","pushed",seq=seq,close=close)
                        assert receipt["subscribers"]>0
                        data,_=wait_visual(win,args.roi,before,stamp)
                        result["bar"].append({"seq":seq,"close":close,**data})
                        time.sleep(.075)
                    save_rgb(capture(win),args.out/f"B-{run}-after-bars.png")
                    # Genuine burst of ordered original producer updates. Count
                    # observed distinct pixel changes, not inferred dropped
                    # bars or authoritative renderer queue behavior.
                    N=30;done=threading.Event();replies=[];errors=[]
                    def push():
                        try:
                            for seq in range(N):
                                receipt=host.cmd("push","pushed",seq=args.samples+seq,close=116.+(seq%9)*1.15)
                                assert receipt["subscribers"]>0;replies.append(receipt["seq"])
                        except Exception as exc:errors.append(str(exc))
                        finally:done.set()
                    before=capture(win,args.roi);stamp=time.perf_counter()
                    thread=threading.Thread(target=push);thread.start();frames=[];tail=None
                    while not done.is_set() or tail is None or time.monotonic()-tail<.6:
                        if done.is_set() and tail is None:tail=time.monotonic()
                        current=capture(win,args.roi)
                        if changed(current,before)>=25:frames.append((time.perf_counter()-stamp)*1000);before=current
                        time.sleep(.004)
                    thread.join(timeout=2);assert len(replies)==N and not errors,errors
                    result["burst"]={"submitted_and_acknowledged":N,"distinct_sampled_visible_changes":len(frames),"change_at_ms":frames}
                    save_rgb(capture(win),args.out/f"B-{run}-after-burst.png")
                graceful_native(d,win,gui);gui=None
                deadline=time.monotonic()+10
                while time.monotonic()<deadline:
                    st=host.cmd("status")
                    if not st["observer"] and st["subscribers"]==0:break
                    time.sleep(.05)
                else:raise TimeoutError("actual original observer not retired on close")
                assert st["snapshot_unchanged"] and st["rows_unchanged"],st
            finally:
                if gui:stop_gui(gui);gui=None
                stop.set();sampler.join(timeout=3)
                d.close();d=None;log.close();log=None
        return result
    finally:
        if gui:stop_gui(gui)
        if d:d.close()
        if log:log.close()
        if host:host.close()
        shutil.rmtree(profile,ignore_errors=True)

if __name__=="__main__":
    ap=argparse.ArgumentParser();ap.add_argument("--host-child",type=Path);ap.add_argument("--package",type=Path,required=True)
    ap.add_argument("--anchor",type=int,required=True);ap.add_argument("--out",type=Path);ap.add_argument("--electron",type=Path);ap.add_argument("--native",type=Path)
    ap.add_argument("--mode",choices=["A","B"],default="A")
    ap.add_argument("--measure",action="store_true");ap.add_argument("--repeats",type=int,default=3)
    ap.add_argument("--samples",type=int,default=50);ap.add_argument("--roi",nargs=4,type=int)
    ap.add_argument("--button-roi",nargs=4,type=int);ap.add_argument("--inspect-template",type=Path)
    ap.add_argument("--min-candle-pixels",type=int,default=300)
    a=ap.parse_args()
    if a.host_child:asyncio.run(host_child(a.host_child,a.package,a.anchor))
    else:
        assert a.out and a.electron and a.native
        a.out.mkdir(parents=True,exist_ok=True)
        if a.measure:
            assert a.mode=="B" and a.roi and a.button_roi and a.inspect_template and 1<=a.repeats<=5 and 1<=a.samples<=100
            records=[]
            for i in range(a.repeats):
                records.append(native_measure(a,i))
                (a.out/"native_measurements.json").write_text(json.dumps(records,indent=2))
            emit(event="pass",trials=len(records),samples_per_trial=a.samples)
        else:trial(a.mode,a,0)
