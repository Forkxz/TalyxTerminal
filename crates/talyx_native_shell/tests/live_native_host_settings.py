"""Original authenticated platform settings lifecycle with real Host restart.

A module-free disposable original Host isolates public platform settings.
The selected native library is the only settings state and fixed-file store;
the original declarations, validation, authority, events and workspace
copy/delete services remain genuine. No installed module/provider/user data.
"""
from __future__ import annotations
import hashlib,json,os,socket,subprocess,sys,tempfile,threading,time
from contextlib import contextmanager
from pathlib import Path
from websockets.sync.client import connect
from host.app import Host,HostConfig
from host.instance import HostInstance,HostAlreadyRunning
from host.native_host_settings import NativeSettings,freeze
from host.secrets import MemorySecrets
from host.server import HostServer,create_app
ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"scripts"))
import native_shell_preview as launcher
STATE={"version":6,"layout":{"grid":{"root":{"type":"branch","data":[]},"width":1000,"height":1000,"orientation":"HORIZONTAL"},"panels":{}},"activePanelId":"","panels":[]}

def call(sock,cap,body,scope=None,error=None):
    cid="setting-proof-"+str(time.monotonic_ns())
    head={"t":"call","id":cid,"cap":cap}
    if scope:head["ws"]=scope
    sock.send((json.dumps(head)+"\n"+json.dumps(body)).encode())
    while True:
        header,raw=sock.recv(timeout=8).split(b"\n",1);h=json.loads(header)
        if h.get("id")!=cid:continue
        if error:
            assert h["t"]=="error" and h["err"]["code"]==error,(cap,h)
            return h["err"]
        assert h["t"]=="result",(cap,h)
        return json.loads(raw)

def setting(sock,op,scope,**kw):
    return call(sock,"platform.settings."+op,{"module":"platform","workspaceId":scope,**kw},None if scope=="global" else scope)

def child(profile,fd,selected):
    data=profile/"host-data"
    with socket.socket(fileno=fd) as reserved:
        port=reserved.getsockname()[1];origin=f"http://127.0.0.1:{port}/"
        assert reserved.getsockname()[0]=="127.0.0.1"
        lock=HostInstance(data);lock.acquire({"port":port,"uiUrl":origin})
        repository=NativeSettings(profile,lock) if selected else None
        try:
            host=Host(HostConfig(data_dir=data,user_dir=data,official_root=profile/"empty-official",
              only=set(),port=port,ui_url=origin,secrets_store=MemorySecrets(),signal_port=-1,native_host_settings=repository))
            server=HostServer(create_app(host),port,origin)
            threading.Thread(target=lambda:(os.read(0,1),setattr(server,"should_exit",True)),daemon=True).start()
            server.run(sockets=[reserved]);return 0 if server.started else 1
        finally:
            if repository:repository.close()
            lock.close()

def start(profile,selected):
    with socket.socket() as reserved:
        reserved.bind(("127.0.0.1",0));port=reserved.getsockname()[1]
        proc=subprocess.Popen([sys.executable,__file__,"child",str(profile),str(reserved.fileno()),str(int(selected))],
          cwd=ROOT,env=launcher.child_environment(profile),pass_fds=(reserved.fileno(),),stdin=subprocess.PIPE,
          stdout=subprocess.PIPE,stderr=subprocess.STDOUT,start_new_session=True)
    import httpx
    deadline=time.monotonic()+30
    with httpx.Client(trust_env=False,timeout=.5) as client:
        while time.monotonic()<deadline:
            if proc.poll() is not None:raise RuntimeError(proc.communicate()[0].decode()[-2000:])
            try:
                info=json.loads((profile/"host-data/host/instance.json").read_text())
                if info["pid"]==proc.pid and info["port"]==port and client.get(f"http://127.0.0.1:{port}/api/platform/health").status_code==200:
                    return proc,port
            except (OSError,ValueError,httpx.HTTPError):pass
            time.sleep(.05)
    launcher.stop(proc);raise RuntimeError("Original Host readiness failed")

@contextmanager
def bridge(port):
    with connect(f"ws://127.0.0.1:{port}/ws/bridge",origin=f"http://127.0.0.1:{port}",proxy=None,open_timeout=2) as sock:
        assert json.loads(sock.recv(timeout=3).split(b"\n",1)[0])["t"]=="welcome"
        yield sock

def subscribe(sock,wid):
    head={"t":"sub","cap":"platform.settings.changes","sub":"settings-proof","id":"settings-start","ws":wid}
    sock.send((json.dumps(head)+"\n{}").encode())
    while True:
        h=json.loads(sock.recv(timeout=5).split(b"\n",1)[0])
        if h.get("id")=="settings-start":
            assert h["t"]=="result",h
            return

def changed(sock,scope,keys):
    h,b=sock.recv(timeout=5).split(b"\n",1);h=json.loads(h);v=json.loads(b)
    assert h["t"]=="item" and h["sub"]=="settings-proof" and v=={"module":"platform","workspaceId":scope,"keys":keys},(h,v)
    return {"scope":"global" if scope=="global" else "workspace","keys":keys}

def stop(proc):
    assert launcher.stop(proc)==0,proc.communicate()[0].decode()[-2000:]

def main(out):
    with tempfile.TemporaryDirectory(prefix="talyx-native-market-preview-") as tmp:
        profile=Path(tmp);(profile/"empty-official").mkdir()
        manifest=freeze(ROOT,profile)
        proc,port=start(profile,True)
        changes=[]
        path=profile/"host-data/platform/settings.json"
        try:
            try:
                other=HostInstance(profile/"host-data");other.acquire({})
            except HostAlreadyRunning:pass
            else:raise AssertionError("Second Host acquired original profile")
            with bridge(port) as ws:
                wid=call(ws,"platform.workspace.open",{"name":"Synthetic settings","show":False})["workspaceId"]
                saved=call(ws,"platform.workspace.save",{"name":"Synthetic settings","workspace":STATE},wid)
                with bridge(port) as observer:
                    subscribe(observer,wid)
                    d=setting(ws,"read",wid,keys=["themePreset","themeContrast","autoSaveWorkspaces"])["values"]
                    assert d=={"themePreset":{"value":"dark","source":"default","globalOnly":False},"themeContrast":{"value":50,"source":"default","globalOnly":False},"autoSaveWorkspaces":{"value":False,"source":"default","globalOnly":True}}
                    assert setting(ws,"write","global",values={"themePreset":"light","themeContrast":61})["values"]["themePreset"]["source"]=="global"
                    changes.append(changed(observer,"global",["themePreset","themeContrast"]))
                    assert setting(ws,"read",wid,keys=["themePreset"])["values"]["themePreset"]=={"value":"light","source":"global","globalOnly":False}
                    patch={"themePreset":"dark","themeContrast":73,"inAppModules":{"chart":False},"themeBackground":None}
                    assert setting(ws,"write",wid,values=patch)["values"]["themePreset"]["source"]=="workspace"
                    changes.append(changed(observer,wid,list(patch)))
                    raw=path.read_bytes()
                    for value,code in (({"autoSaveWorkspaces":True},"permission_denied"),({"themeContrast":-1},"invalid_input"),({"unknown":True},"invalid_input")):
                        call(ws,"platform.settings.write",{"module":"platform","workspaceId":wid,"values":value},wid,error=code)
                        assert path.read_bytes()==raw
                    copied=call(ws,"platform.workspace.copy",{"workspaceId":wid,"name":"Copied synthetic settings"},wid)
                    copyid=copied["workspaceId"]
                    assert call(ws,"platform.workspace.open",{"snapshotId":copied["snapshotId"],"show":False})["workspaceId"]==copyid
                    assert setting(ws,"read",copyid,keys=list(patch))["values"]==setting(ws,"read",wid,keys=list(patch))["values"]
                    assert setting(ws,"reset",wid,keys=["themePreset"])["values"]["themePreset"]=={"value":"light","source":"global","globalOnly":False}
                    changes.append(changed(observer,wid,["themePreset"]))
                    assert setting(ws,"read",copyid,keys=["themePreset"])["values"]["themePreset"]["value"]=="dark"
                    call(ws,"platform.workspace.delete",{"snapshotId":copied["snapshotId"],"expectedRevision":copied["revision"]})
                    call(ws,"platform.settings.read",{"module":"platform","workspaceId":copyid,"keys":["themePreset"]},error="invalid_input")
                    final=setting(ws,"read",wid,keys=list(patch))["values"]
                    raw=path.read_bytes()
                    state=json.loads(raw)
                    assert set(state["workspaces"])=={wid} and state["global"]["platform"]["themePreset"]=="light"
                    assert "themePreset" not in state["workspaces"][wid]["platform"] and state["workspaces"][wid]["platform"]["themeContrast"]==73
                    # Actual acknowledged commit, then owned original Host death.
                    proc.kill();assert proc.wait(timeout=5)==-9
            first_pid=proc.pid
        finally:
            if proc.poll() is None:stop(proc)
        assert path.read_bytes()==raw
        proc,port=start(profile,False);second=proc.pid
        try:
            with bridge(port) as ws:assert setting(ws,"read",wid,keys=list(patch))["values"]==final
            assert path.read_bytes()==raw
        finally:stop(proc)
        proc,port=start(profile,True);third=proc.pid
        try:
            with bridge(port) as ws:assert setting(ws,"read",wid,keys=list(patch))["values"]==final
            assert path.read_bytes()==raw
        finally:stop(proc)
        proof=json.loads((profile/"native-host-settings-proof.json").read_text())
        assert proof["closed"] and proof["status"]["pending"]==0
        assert not list(path.parent.glob(".native-settings-*.tmp"))
        out.write_text(json.dumps({"artifact":manifest,"actualHostPids":[first_pid,second,third],
          "exactOriginalLockContention":True,"originalDefaultGlobalOverride":True,"originalSchemaAndGlobalOnlyRefused":True,
          "originalSettingsChanges":changes,"originalWorkspaceCopyDelete":True,"actualAcknowledgedCommitThenSigkill":True,
          "originalPythonAndNativeRestartExactBytes":True,"settingsSha256":hashlib.sha256(raw).hexdigest(),"nativeFinalProof":proof},indent=2))
        print("PASS actual authenticated original settings global/workspace override, schema and global-only, exact observer order, workspace copy/delete, real Host SIGKILL, original default+native restart",flush=True)

if __name__=="__main__":
    if sys.argv[1]=="child":raise SystemExit(child(Path(sys.argv[2]),int(sys.argv[3]),bool(int(sys.argv[4]))))
    main(Path(sys.argv[1]))
