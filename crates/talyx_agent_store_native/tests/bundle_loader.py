"""Isolated original Worker-relative bundle loader and refusal tests."""
from __future__ import annotations
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT=Path(__file__).resolve().parents[3]
SOURCE=Path(sys.argv[1]).resolve()
assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT")=="yes"
PROBE="""import os,sys
from pathlib import Path
sys.path[:0]=[sys.argv[1],sys.argv[2]]
from agent.backend.store import ConversationStore,native_core
root=Path(sys.argv[3]);case=sys.argv[4]
if case=="foreign_module":
    import types
    sys.modules["talyx_agent_store_native"]=types.ModuleType("talyx_agent_store_native")
if case=="default":
    assert native_core() is None and "talyx_agent_store_native" not in sys.modules
elif case=="valid":
    from agent.backend.providers.catalog import ProviderCatalog
    from agent.backend.usage.ledger import UsageLedger
    core=native_core();s=ConversationStore(root);c=ProviderCatalog(root/"models.sqlite");u=UsageLedger(root/"usage.sqlite")
    assert s._native_core is c._native_core is u._native_core is core is native_core()
    assert core.BUNDLE_ABI==4 and Path(core.__file__).parent==Path(sys.argv[1])/"agent"/"native"/"store"
    s.close();c.close();u.close()
else:
    try: ConversationStore(root)
    except (RuntimeError,ValueError): pass
    else: raise AssertionError("selected incompatible bundle accepted")
    assert not root.exists(), "database opened before native verification"
print("PASS",case)"""

def main():
    manifest=json.loads((SOURCE/"manifest.json").read_text())
    cases=("valid","default","guard","missing","abi","runtime","capabilities","path","source","digest","symlink","foreign_module")
    with tempfile.TemporaryDirectory(prefix="agent-bundle-loader-") as td:
        root=Path(td)
        for case in cases:
            scenario=root/case
            modules=scenario/"modules"
            worker=modules/"agent"
            shutil.copytree(ROOT/"modules/agent",worker,ignore=shutil.ignore_patterns("__pycache__","native"))
            bundle=worker/"native"/"store"
            shutil.copytree(SOURCE,bundle)
            metadata=bundle/"manifest.json"
            data=json.loads(metadata.read_text())
            if case=="missing":metadata.unlink()
            if case=="abi":data["abi"]+=1
            if case=="runtime":data["runtime"]["cacheTag"]="foreign"
            if case=="capabilities":data["capabilities"].pop()
            if case=="path":data["binary"]="../foreign.so"
            if case=="source":data["sourceSha256"]="0"*64
            if case in ("abi","runtime","capabilities","path","source"):metadata.write_text(json.dumps(data))
            binary=bundle/manifest["binary"]
            if case=="digest":
                with binary.open("r+b") as f:
                    b=f.read(1);f.seek(0);f.write(bytes([b[0]^1]))
            if case=="symlink":
                binary.unlink();binary.symlink_to(SOURCE/manifest["binary"])
            if case=="default":
                # Artifact present but corrupted: default must never inspect it.
                metadata.write_text("invalid")
            env=dict(os.environ,TALYX_AGENT_NATIVE_STORE="0" if case=="default" else "1",
                     TALYX_AGENT_NATIVE_BUNDLE="1",TALYX_NATIVE_DISPOSABLE_AGENT="no" if case=="guard" else "yes")
            subprocess.run([sys.executable,"-I","-c",PROBE,str(modules),str(ROOT/"sdk"),
                            str(scenario/"original-db"),case],check=True,env=env)
    print(f"PASS {len(cases)} actual module-local bundle activation and refusal cases; no real data or network")
if __name__=="__main__":main()
