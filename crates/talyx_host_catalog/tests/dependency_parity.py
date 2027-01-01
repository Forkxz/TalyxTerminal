"""Differential original Python Catalog vs selected real sealed Rust graph."""
from __future__ import annotations

import hashlib
import itertools
import os
from pathlib import Path
import random
import sys
import tempfile

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT))
from host.catalog import Catalog,Installed
from host.files import platform_locale_files
from host.native_catalog import NativeCatalog,NativeCatalogUnavailable
from talyx_sdk.errors import ContractError
from talyx_sdk import i18n

BINARY=Path(os.environ["TALYX_HOST_CATALOG_TEST_BINARY"]).resolve()
SHA=hashlib.sha256(BINARY.read_bytes()).hexdigest()

def capture(call,*args,**kw):
    try:return {"ok":call(*args,**kw)}
    except ContractError as exc:return {"error":exc.to_dict()}

def main():
    rng=random.Random(5505);counts={"check":0,"dependents":0,"missing":0,"cycle":0,"ok":0}
    with tempfile.TemporaryDirectory(prefix="talyx-native-dependency-oracle-") as name:
        root=Path(name);engine=NativeCatalog(BINARY,SHA,persistent=os.environ.get('TALYX_HOST_CATALOG_TEST_PERSISTENT')=='1');__import__('atexit').register(engine.close)
        py=Catalog(root/"official",root/"installed",root/"py.json",root/"env")
        rs=Catalog(root/"official",root/"installed",root/"rs.json",root/"env",native=engine)
        def set_graph(graph,enabled):
            items={mid:Installed(mid,root/mid,{"requires":req,"id":mid},{},"installed","fixture",enabled=enabled[mid])
                   for mid,req in graph.items()}
            py.modules=items;rs.modules=items
        def check(mid,req,required):
            a=capture(py.check_dependencies,mid,req,require_enabled=required)
            b=capture(rs.check_dependencies,mid,req,require_enabled=required)
            assert a==b,(mid,req,required,py.modules,a,b)
            counts["check"]+=1
            code=a.get("error",{}).get("code")
            counts["missing" if code=="unavailable" else "cycle" if code=="conflict" else "ok"]+=1
            return a
        def deps(mid):
            assert py.dependents(mid)==rs.dependents(mid),(mid,py.modules)
            counts["dependents"]+=1
        def edges(names,states):
            return {n:({"optional":True} if k==2 else {}) for n,k in zip(names,states,strict=True) if k}
        for states in itertools.product(range(3),repeat=4):
            for e in itertools.product((False,True),repeat=2):
                names=("a","b") if e[0] else ("b","a")
                graph={"b":edges(names,states[:2]),"a":edges(names,states[2:])}
                set_graph(graph,{"a":e[0],"b":e[1]})
                for mid in ("a","b"):
                    for required in (False,True):check(mid,graph[mid],required)
                for mid in ("a","b","absent"):deps(mid)
        for _ in range(192):
            names=[chr(ord("a")+j) for j in range(rng.randint(3,8))]
            rng.shuffle(names)
            candidates=names+["z_missing","a_missing","外部",""]
            graph={}
            for mid in names:
                inside=list(candidates);rng.shuffle(inside)
                graph[mid]=edges(inside,[rng.randrange(3) for _ in inside])
            set_graph(graph,{m:bool(rng.getrandbits(1)) for m in names})
            candidate=list(candidates);rng.shuffle(candidate)
            proposal=edges(candidate,[rng.randrange(3) for _ in candidate])
            mid=rng.choice(names+["new"])
            for required in (False,True):check(mid,proposal,required)
            deps(rng.choice(candidates))
        graph={"b":{"a":{"optional":True}},"a":{},"unrelated":{"unrelated":{}}}
        set_graph(graph,{"b":False,"a":True,"unrelated":True})
        messages={}
        for language in ("en","zh-CN"):
            i18n.configure(platform_locale_files(),language)
            messages[language]=[
                check("a",{"z_missing":{},"a_missing":{},"b":{},"ignored":{"optional":True}},True)["error"]["message"],
                check("a",{"b":{"optional":True}},False)["error"]["message"]]
            assert check("a",{"ignored":{"optional":True}},True)=={"ok":None}
            deps("a")
        assert messages["en"]!=messages["zh-CN"],messages
        i18n.configure(platform_locale_files(),"en")
        malformed={"moduleId":"a","modules":[{"id":"a","enabled":True,"requires":[{"id":"x","optional":False},{"id":"x","optional":True}]}]}
        try:engine.dependents("a",malformed["modules"])
        except NativeCatalogUnavailable:pass
        else:raise AssertionError("Duplicate native graph facts accepted")
        chain=[{"id":str(n),"enabled":True,"requires":[{"id":str(n+1),"optional":True}] if n<513 else []} for n in range(514)]
        try:engine.dependency_check("0",[{"id":"1","optional":True}],False,chain)
        except NativeCatalogUnavailable:pass
        else:raise AssertionError("Over-depth graph accepted")
        print("PASS original Python/Rust dependency oracle",counts,flush=True)
        print("PASS exact original localized diagnostic mapping",messages,flush=True)
        print("PASS duplicate graph fact and over-depth refusal (no fallback)",flush=True)
        assert not (root/"py.json").exists() and not (root/"rs.json").exists()

if __name__=="__main__":main()
