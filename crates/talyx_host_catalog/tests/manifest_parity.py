"""Pinned full v5 Draft2020-12 Rust vs the existing Python validator."""
from __future__ import annotations

import copy
import hashlib
import json
import os
from pathlib import Path
import random
import sys
import tempfile
from unittest.mock import patch

from jsonschema import Draft202012Validator

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT))
from host import catalog
from host.catalog import read_manifest,read_contract,MANIFEST_SCHEMA
from host.files import platform_locale_files
from host.native_catalog import NativeCatalog,NativeCatalogUnavailable
from talyx_sdk.errors import ContractError
from talyx_sdk import i18n

BINARY=Path(os.environ["TALYX_HOST_CATALOG_TEST_BINARY"]).resolve()
SHA=hashlib.sha256(BINARY.read_bytes()).hexdigest()

def encode(value):return json.dumps(value,ensure_ascii=True,separators=(",",":"))

def capture(fn,*args,**kw):
    try:return {"ok":fn(*args,**kw)}
    except ContractError as exc:return {"error":exc.to_dict()}

def base_manifest():
    return {"manifestVersion":5,"id":"native_fixture","name":"中文 Fixture","version":"1.2.3-rc.1",
        "description":"Fixture description","author":"Author","homepage":"https://example.test",
        "repository":"https://github.com/example/native-fixture","minPlatformVersion":"0.4.11",
        "preview":"frontend/a.png","previewLight":"frontend/a-light.webp","platforms":["win32","linux"],
        "ai":{"guide":"GUIDE.md","docs":[{"topic":"doc","title":"Title","file":"doc.md"}]},
        "locales":{"zh-CN":"locales/zh-CN.json"},
        "entries":{"backend":"backend.entry","frontend":"frontend/module.tsx"},
        "requires":{"market":{},"optional":{"optional":True}},
        "python":{"requirements":["fixture>=1"]},
        "panels":{"main":{"title":"Main","icon":"icon","launcher":True,"description":"panel",
            "visibility":"public","actions":{"a":{"description":"opaque"}}}},
        "views":{"v":{"description":"view","props":{"$ref":"https://example.invalid/opaque-not-a-retrieval"},
            "emits":{"event":{"type":"object"}}}},
        "provides":{"owner.point":[{"id":"one","descriptor":{"opaque":{"z":1,"a":[True,False]}}}]}}

def paths(v,p=()):
    if isinstance(v,dict):
        for k,x in v.items():
            yield p+(k,)
            yield from paths(x,p+(k,))
    elif isinstance(v,list):
        for k,x in enumerate(v):
            yield p+(k,)
            yield from paths(x,p+(k,))

def replace_path(base,path,value):
    v=copy.deepcopy(base);target=v
    for k in path[:-1]:target=target[k]
    target[path[-1]]=copy.deepcopy(value);return v

def delete_path(base,path):
    v=copy.deepcopy(base);target=v
    for k in path[:-1]:target=target[k]
    del target[path[-1]];return v

def get_path(v,path):
    for k in path:v=v[k]
    return v

def build_cases():
    base=base_manifest()
    candidates=[({}, "root empty"),([], "root list"),(None,"root null"),(base,"all valid fields")]
    values=[None,False,True,-1,0,1,5.0,"","中文","a\n","x"*81,[],{},["x"],{"x":True}]
    for path in list(paths(base)):
        for i,value in enumerate(values):
            candidates.append((replace_path(base,path,value),f"mutation {path}:{i}"))
        candidates.append((delete_path(base,path),f"delete {path}"))
        if isinstance(get_path(base,path),dict):
            obj=copy.deepcopy(get_path(base,path));obj["unknown_extra"]=1
            candidates.append((replace_path(base,path,obj),f"extra property {path}"))
    targets={
        ("id",):["a","a"*64,"a"*65,"platform","bad-id","A","a\n","a\r\n","a_b"],
        ("name",):["文"*80,"文"*81,""," "],
        ("description",):["文"*2000,"文"*2001],
        ("author",):["a"*80,"a"*81],
        ("version",):["0.0.0","01.2.3","1.2.3+build","1.2.3-beta.1","1.2","1.2.3\n","1.2.3+"],
        ("homepage",):["https://","http://example.test","https://"+("a"*492),"https://"+("a"*493)],
        ("repository",):["https://github.com/a/b","https://github.com/a/b/","https://github.com/a/b\n","http://github.com/a/b"],
        ("preview",):["frontend/a.webp","frontend/.a.png","frontend/a..b.png","frontend/../a.png","frontend/a.png\n","backend/a.png","frontend/a.PNG"],
        ("previewLight",):["frontend/x/y.jpg","frontend/x\\y.jpg","frontend/x.jpeg"],
        ("platforms",):[["win32"],["linux","linux"],["darwin","linux","win32"],["ios"],[]],
        ("ai","docs"):[[{"topic":"x","title":"t","file":"a.md"}]*20,[{"topic":"x","title":"t","file":"a.md"}]*21],
        ("locales",):[{"zh-CN":"a.json"},{"en":"en.json"},{"zh-CN":"a.JSON"},{"zh-CN":"a.json\n"},{}],
        ("entries","backend"):["backend.entry","_x._y","bad-name","backend.entry\n","backend..entry"],
        ("requires",):[{"":{}},{"ghost":{"optional":False}},{"ghost":{"optional":0}},{"a\n":{}}],
        ("python","requirements"):[[],[" "],[""],[1]],
        ("provides",):[{"owner.point":[]},{"owner.point\n":[]},{"owner-point":[]},{"owner.Point":[]},{"owner.point":[{"id":"x","descriptor":{}}]}],
        ("views","v","props"):[{"$ref":"https://external.invalid/not-retrieved","$schema":"x","large":10**130},{"nested":[1,2,{"x":"y"}]}],
    }
    for path,variants in targets.items():
        for i,x in enumerate(variants):candidates.append((replace_path(base,path,x),f"boundary {path}:{i}"))
    # Stable unique instances; includes many valid opaque-schema cases.
    seen=set();unique=[]
    for value,label in candidates:
        raw=encode(value)
        if raw not in seen:seen.add(raw);unique.append((value,label))
    return unique

def main():
    native=NativeCatalog(BINARY,SHA,persistent=os.environ.get('TALYX_HOST_CATALOG_TEST_PERSISTENT')=='1');__import__('atexit').register(native.close)
    schema=json.loads(MANIFEST_SCHEMA.read_text())
    py=Draft202012Validator(schema)
    counts={"valid":0,"invalid":0,"conservative":0,"diagnostics":0,"original":0,"contracts":0}
    conservative=[]
    with tempfile.TemporaryDirectory(prefix="talyx-manifest-parity-") as name:
        root=Path(name);directory=root/"fixture";directory.mkdir()
        manifest_path=directory/catalog.MANIFEST
        for location in sorted((ROOT/"modules").glob("*/talyx.module.json"))+sorted((ROOT/"tests/fixtures/platform").glob("*/talyx.module.json")):
            a=read_manifest(location.parent);b=read_manifest(location.parent,native=native)
            assert encode(a)==encode(b),(location,a,b)
            with patch.object(catalog,"_manifest_schema",side_effect=AssertionError("Python success validator invoked")):
                assert encode(read_manifest(location.parent,native=native))==encode(a)
            counts["original"]+=1
        rng=random.Random(5601)
        for i,(value,label) in enumerate(build_cases()):
            original=py.is_valid(value);selected=native.validate_manifest(value,MANIFEST_SCHEMA)
            if selected and not original:
                raise AssertionError(("Native accepted Python-invalid schema",label,value))
            if original and not selected:
                counts["conservative"]+=1;conservative.append(label)
            else:
                counts["valid" if original else "invalid"]+=1
            if i%5==0 or label.startswith("boundary") or original!=selected:
                manifest_path.write_text(encode(value),encoding="utf-8")
                a=capture(read_manifest,directory);b=capture(read_manifest,directory,native=native)
                if a.get("ok") is not None and not selected:
                    assert b["error"]["code"]=="invalid_module", (label,a,b)
                else:
                    assert a==b,(label,a,b)
                counts["diagnostics"]+=1
        # Original malformed input and custom type/version diagnostics,
        # selected validator errors mapped in both platform languages.
        diagnostics={}
        for language in ("en","zh-CN"):
            i18n.configure(platform_locale_files(),language)
            messages=[]
            for raw in ('{"id":','[]','{"manifestVersion":4}',encode({"manifestVersion":5,"id":"BAD"})):
                manifest_path.write_text(raw,encoding="utf-8")
                a=capture(read_manifest,directory);b=capture(read_manifest,directory,native=native)
                assert a==b and "error" in a
                messages.append(a["error"]["message"]);counts["diagnostics"]+=1
            contract_path=directory/"public/contract.json";contract_path.parent.mkdir(exist_ok=True)
            for raw in ('{"module":','[]','null','{"module":true}','{"module":7}','{"module":"foreign"}','{}',
                        '{"module":"fixture","opaque":{"z":1,"a":"中文"}}'):
                contract_path.write_text(raw,encoding="utf-8")
                a=capture(read_contract,directory,"fixture");b=capture(read_contract,directory,"fixture",native=native)
                assert a==b,(raw,a,b);counts["contracts"]+=1
            diagnostics[language]=messages
        assert diagnostics["en"]!=diagnostics["zh-CN"]
        i18n.configure(platform_locale_files(),"en")
        # Explicit selected fail-closed input not supported by standard
        # lexical decoder (Python-specific nonstandard or internal marker).
        base=base_manifest()
        for raw_fragment in ('NaN','"\\ud800"','{"\\u0024serde_json::private::Number":"123"}'):
            raw=encode(base).replace('"opaque":',f'"unsupported":{raw_fragment},"opaque":',1)
            manifest_path.write_text(raw,encoding="utf-8")
            assert "ok" in capture(read_manifest,directory)
            assert capture(read_manifest,directory,native=native)["error"]["code"]=="invalid_module"
        stale=root/"schema.json";stale.write_bytes(MANIFEST_SCHEMA.read_bytes()+b" ")
        try:native.validate_manifest(base,stale)
        except NativeCatalogUnavailable:pass
        else:raise AssertionError("Wrong schema SHA accepted")
        print("PASS actual standard Rust/Python full manifest schema differential",json.dumps(counts,sort_keys=True),flush=True)
        print("PASS selected conservative Python-valid cases",json.dumps(conservative,ensure_ascii=False),flush=True)
        print("PASS original English/Chinese malformed/schema/contract diagnostics, unsupported lexical refusal and exact schema SHA mismatch",flush=True)

if __name__=="__main__":main()
