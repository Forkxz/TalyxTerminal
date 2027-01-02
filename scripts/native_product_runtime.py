"""Explicit isolated product deployment of the existing owning Rust Runtime.

The original Host and SDK are still the only authorization, module routing,
private route, callback and business authority. No arbitrary artifact path,
installed module or live profile is selectable here.
"""
from __future__ import annotations
import hashlib,json,shutil,subprocess
from pathlib import Path

FILES={
    "supervisor":("talyx_worker_supervisor","talyx-worker-supervisor"),
    "restart":("talyx_worker_supervisor","talyx-restart-controller"),
    "kernel":("talyx_kernel_waiting","libtalyx_kernel_waiting.so"),
}

def freeze(root,profile):
    """Parent launcher builds exact locked artifacts and freezes them before
    the original Host receives its private bound socket and profile."""
    folder=profile/"native-runtime";folder.mkdir(mode=0o700)
    digests={}
    for crate in sorted({spec[0] for spec in FILES.values()}):
        d=root/"crates"/crate
        subprocess.run(["cargo","build","--release","--locked","--offline","--jobs","1",
                        "--manifest-path",str(d/"Cargo.toml"),"--target-dir",str(d/"target")],cwd=root,check=True)
        digests[crate+"Lock"]=hashlib.sha256((d/"Cargo.lock").read_bytes()).hexdigest()
    for key,(crate,name) in FILES.items():
        source=root/"crates"/crate/"target/release"/name
        destination=folder/name
        shutil.copyfile(source,destination)
        destination.chmod(0o500)
        digests[key]=hashlib.sha256(destination.read_bytes()).hexdigest()
    (folder/"manifest.json").write_text(json.dumps(digests,sort_keys=True))
    return digests

def create(profile):
    from host.native_worker_fixture import NativeWorkerFixture,NativeWorkerUnavailable
    folder=profile/"native-runtime"
    expected=set(key for key in FILES)|{crate+"Lock" for crate,_ in FILES.values()}
    manifest=json.loads((folder/"manifest.json").read_bytes())
    root=Path(__file__).resolve().parents[1]
    if (set(manifest)!=expected or folder.resolve()!=folder or not folder.is_dir()
        or any(hashlib.sha256((root/"crates"/crate/"Cargo.lock").read_bytes()).hexdigest()!=manifest[crate+"Lock"]
               for crate,_ in FILES.values())):
        raise NativeWorkerUnavailable()
    def artifact(key):
        return folder/FILES[key][1],manifest[key]
    supervisor,sd=artifact("supervisor");restart,rd=artifact("restart");kernel,kd=artifact("kernel")
    return NativeWorkerFixture(supervisor,sd,restart_binary=restart,restart_digest=rd,
        waiting_binary=kernel,waiting_digest=kd,inflight=True,streams=True,events=True,
        native_socket=True,registry=True,coordinated=True,unified=True,promotion=True,
        owned_sockets=True,direct_send=True,promotion_send=True,recorded_send=True,
        recorded_waiting=True,module_read_send=True,retirement_receipt=True,
        retirement_lifecycle=True,_product_profile=profile)

class Proof:
    """Local launcher evidence only; no extra API or raw protocol bodies."""
    def __init__(self,host,fixture,profile,composed=False):
        self.host=host;self.fixture=fixture;self.path=profile/"native-runtime-proof.json"
        self.generations=[];self.last=None;self.error=None;self.profile=profile;self.composed=composed
    def sample(self):
        runtime=self.fixture._runtime;registry=self.host.router.native_registry
        from host.native_worker_fixture import _PRODUCT
        processes=self.host.supervisor.processes
        if set(processes)!=_PRODUCT or any(p.state!="ready" or p.endpoint is None for p in processes.values()):return
        workers={}
        for module,p in sorted(processes.items()):
            launch=p.native_launch
            if launch is None or not launch.admits(p,p.endpoint.pid) or launch.framing is not p.endpoint.framing:
                raise RuntimeError("Actual SDK launch or native socket identity unavailable")
            key=registry.key(p.endpoint)
            if p.endpoint.framing.runtime is not runtime or key not in runtime.sockets:
                raise RuntimeError("Actual current authenticated SDK socket not owned by the Rust runtime")
            receipt=launch.receipt
            workers[module]={"sdk":receipt.worker,"wrapper":receipt.wrapper,"guardian":receipt.guardian,"registryKey":key}
        if runtime.socket_count()!=5 or set(runtime.sockets)!={p["registryKey"] for p in workers.values()} or registry.inventory()!=runtime.inventory():
            raise RuntimeError("Actual product native runtime ownership differs")
        if workers!=self.last:
            self.last=workers
            sample={"workers":workers,"socketCount":runtime.socket_count(),"registryInventory":runtime.inventory(),
                    "typedDomains":sorted(runtime.claims)}
            if self.composed:
                from scripts.native_product_composition import observed
                sample["backends"]={m:observed(self.profile,m,v["sdk"]) for m,v in workers.items() if m in {"agent","developer","quant"}}
                sample["backends"].update({m:{"mode":"original-worker","workerPid":workers[m]["sdk"]} for m in ("chart","market")})
            self.generations.append(sample)
            self.write(False)
    def write(self,closed):
        runtime=self.fixture._runtime
        result={"generations":self.generations,"runtimeClosed":closed and runtime.handle is None,
                "remainingSocketOwners":len(runtime.sockets),"remainingTypedDomains":sorted(runtime.claims),
                "restartActorClosed":closed and self.fixture.restart_actor._closed,"error":self.error}
        self.path.write_text(json.dumps(result,sort_keys=True))
