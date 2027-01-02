"""Actual one-command Linux native demo launch, GUI, authority and cleanup.
Every case invokes the user-facing disposable launcher, not a test-only
native writer or an existing profile.
"""
from __future__ import annotations
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import time

import psutil
from PIL import Image
from Xlib import X,display,protocol
from Xlib.ext import xtest
from websockets.sync.client import connect
from websockets.exceptions import InvalidStatus
from live_native_module_attention import words

ROOT=Path(__file__).resolve().parents[3]
COMMAND=[sys.executable,str(ROOT/"scripts/native_shell_preview.py"),"--confirm-disposable"]
MODES={"chart-market":{"market","chart"},"quant":{"market","quant"},"agent":{"agent"},"developer":{"developer"}}

def wait(predicate,seconds=120):
    deadline=time.monotonic()+seconds
    while time.monotonic()<deadline:
        value=predicate()
        if value:return value
        time.sleep(.1)
    raise AssertionError("Timed out waiting for actual demo lifecycle")

def launch(mode,report,*args,env=None):
    return subprocess.Popen([*COMMAND,"--demo",mode,"--report",str(report),*args],cwd=ROOT,env=env,
                            stdout=subprocess.PIPE,stderr=subprocess.STDOUT,text=True)

def finished(proc,report,expected):
    raw,_=proc.communicate(timeout=45)
    assert proc.returncode==expected,(raw,report)
    data=json.loads(report.read_text())
    assert data["exit"]==expected
    if data.get("profile"):
        assert data["profileRemoved"] and not Path(data["profile"]).exists(),data
    for key in ("hostPid","shellPid"):
        if key in data:assert not psutil.pid_exists(data[key]),(key,data[key])
    if data.get("ownedWorkerCleanup"):
        assert data["ownedWorkerCleanup"]["allExited"],data
    if data.get("demoIdentity"):
        assert set(data["demoIdentity"]["workers"])==MODES[data["demo"]],data
        assert set(data["demoIdentity"]["workers"].values())<=set(data["ownedWorkerCleanup"]["trackedPids"]),data
        assert all(f"ready {pid}" in data["workerAudit"] for pid in data["demoIdentity"]["workers"].values()),data
        assert not any(v.startswith("blocked ") for v in data["workerAudit"]),data
    if data.get("port") and data.get("hostPid"):
        with socket.socket() as client:
            client.settimeout(.3)
            assert client.connect_ex(("127.0.0.1",data["port"]))!=0
    print(report.stem,{k:data.get(k) for k in ("exit","ready","profileRemoved","ownedWorkerCleanup","workerAudit","error")},flush=True)
    return data

def host_pid(proc):
    for child in psutil.Process(proc.pid).children():
        try:
            if any(k in child.cmdline() for k in ("--internal-demo","--internal-demo-runtime","--internal-demo-composed","--internal-demo-native-host","--internal-demo-native-storage","--internal-demo-native-settings","--internal-demo-native-records")):return child.pid
        except psutil.Error:pass
    return None

def actual_window(conn):
    return next((w for w in conn.screen().root.query_tree().children
                 if "Native Shell Preview" in (w.get_wm_name() or "") and w.get_attributes().map_state==X.IsViewable),None)

def shot(win):
    geo=win.get_geometry();raw=win.get_image(0,0,geo.width,geo.height,X.ZPixmap,0xffffffff)
    return Image.frombytes("RGB",(geo.width,geo.height),raw.data,"raw","BGRX")

def locator(win,word,box):
    return wait(lambda:next((v for v in words(shot(win),box) if v["text"].lower().rstrip(".,:;")==word.lower()),None),35)

def click(conn,win,word,box):
    row=locator(win,word,box)
    point=conn.screen().root.translate_coords(win,round(row["x"]+row["w"]/2),round(row["y"]+row["h"]/2))
    xtest.fake_input(conn,X.MotionNotify,x=point.x,y=point.y)
    xtest.fake_input(conn,X.ButtonPress,1);conn.sync();time.sleep(.08)
    xtest.fake_input(conn,X.ButtonRelease,1);conn.sync()

def close(conn,win):
    event=protocol.event.ClientMessage(window=win,client_type=conn.intern_atom("WM_PROTOCOLS"),
        data=(32,[conn.intern_atom("WM_DELETE_WINDOW"),X.CurrentTime,0,0,0]))
    win.send_event(event,event_mask=0);conn.sync()

def authority(proc):
    pid=wait(lambda:host_pid(proc))
    args=psutil.Process(pid).cmdline()
    profile=Path(args[args.index(next(k for k in ("--internal-demo-native-records","--internal-demo-native-settings","--internal-demo-native-storage","--internal-demo-native-host","--internal-demo-composed","--internal-demo-runtime","--internal-demo") if k in args))+2])
    file=profile/"host-data/host/instance.json"
    data=json.loads(file.read_text())
    assert data["pid"]==pid and file.stat().st_mode&0o077==0 and profile.stat().st_mode&0o077==0
    uri=f"ws://127.0.0.1:{data['port']}/ws/bridge"
    for origin in (None,"http://127.0.0.1:9/"):
        try:
            with connect(uri,origin=origin,open_timeout=2,proxy=None):
                raise AssertionError("Unexpected unauthorized bridge")
        except InvalidStatus as error:
            assert error.response.status_code==403
    with connect(uri,origin=data["uiUrl"].rstrip("/"),open_timeout=2,proxy=None) as bridge:
        raw=bridge.recv(timeout=3)
        head=json.loads(raw.split(b"\n",1)[0])
        assert head["t"]=="welcome" and head["session"] and head["bootId"]
    return pid,profile

def gui(mode,conn,out,kill_host=False):
    report=out/(mode+("-host-kill" if kill_host else "")+".json")
    xtest.fake_input(conn,X.MotionNotify,x=1300,y=850);conn.sync()
    proc=launch(mode,report)
    win=None
    try:
        win=wait(lambda:actual_window(conn))
        win.set_input_focus(X.RevertToParent,X.CurrentTime)
        pid,_profile=authority(proc)
        if mode=="chart-market":
            chart=(0,100,880,700);market=(830,100,1180,700)
            locator(win,"saved",chart);locator(win,"Demo",market)
            click(conn,win,"Open",chart);locator(win,"Verified",chart)
            def bars():
                frame=shot(win);tokens=words(frame,chart)
                if any(i>0 and v["text"].lower()=="closed" and tokens[i-1]["text"].isdigit() and int(tokens[i-1]["text"])>0
                       and i+1<len(tokens) and tokens[i+1]["text"].lower()=="bars" for i,v in enumerate(tokens)):
                    frame.save(out/"chart-market-actual-bars.png");return True
            wait(bars,35)
        elif mode=="quant":
            locator(win,"Momentum",(20,300,340,440));locator(win,"Verified",(590,130,1180,700))
            shot(win).save(out/"quant-saved.png")
            click(conn,win,"Crossover",(20,310,340,355));locator(win,"unchanged",(590,130,1180,700))
        elif mode=="agent":
            locator(win,"Research",(20,300,340,360));locator(win,"messages",(590,130,1180,700))
            shot(win).save(out/"agent-saved.png")
            click(conn,win,"Review",(20,360,340,430));locator(win,"unchanged",(590,130,1180,700))
        else:
            locator(win,"unverified",(590,250,1180,450));locator(win,"selected",(590,250,1180,450))
        shot(win).save(out/(mode+("-host-kill" if kill_host else "")+".png"))
        if kill_host:os.kill(pid,signal.SIGKILL)
        else:close(conn,win)
        result=finished(proc,report,1 if kill_host else 0)
        assert result["ready"] and result["demoIdentity"]["revision"] and result["ownedWorkerCleanup"]["allExited"]
        if kill_host:assert result["hostExit"]==-signal.SIGKILL
        else:assert result["shellExit"]==0 and result["hostExit"]==0
    except BaseException:
        if win is not None:
            try:shot(win).save(out/(mode+"-locator-failure.png"))
            except Exception:pass
        raise
    finally:
        if proc.poll() is None:
            proc.terminate();proc.communicate(timeout=45)

def main():
    assert os.environ.get("TALYX_NATIVE_DISPOSABLE_LAUNCHER")=="yes"
    out=Path(sys.argv[1]);out.mkdir(parents=True,exist_ok=False)
    with socket.socket() as existing:
        existing.bind(("127.0.0.1",0));existing.listen();existing.settimeout(.1)
        port=existing.getsockname()[1];report=out/"occupied.json"
        result=finished(launch("developer",report,"--port",str(port),"--check-only"),report,1)
        assert not result["ready"] and "hostPid" not in result
        try:existing.accept()
        except TimeoutError:pass
        else:raise AssertionError("Foreign occupied socket was contacted")
    report=out/"startup-timeout.json"
    # Warm exact feature build must already exist before testing a tiny
    # Host startup deadline; no network or external build involved.
    result=finished(launch("developer",report,"--startup-timeout",".001","--check-only"),report,1)
    assert not result["ready"] and result["profileRemoved"]
    conn=display.Display()
    try:
        for mode in MODES:gui(mode,conn,out)
        gui("agent",conn,out,kill_host=True)
    finally:conn.close()
    invalid_env=dict(os.environ,DISPLAY="127.0.0.1:19999");report=out/"invalid-display.json"
    result=finished(launch("developer",report,env=invalid_env),report,1)
    assert result["ready"] and result["ownedWorkerCleanup"]["allExited"]
    print("PASS four actual one-command demo GUI launches, occupied/timeout/Host kill/invalid display and exact cleanup",flush=True)
if __name__=="__main__":main()
