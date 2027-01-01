"""Exact original public AI metadata projections on genuine contracts and edge schemas."""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import random
import sys
import tempfile
from unittest.mock import patch

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT))
from host.ai import tool_schema,summary_paths,output_fields
from host.native_catalog import NativeCatalog,NativeCatalogUnavailable
from tests.platform.harness import prepare

BINARY=Path(os.environ["TALYX_HOST_CATALOG_TEST_BINARY"]).resolve()
SHA=hashlib.sha256(BINARY.read_bytes()).hexdigest()
SUMMARY={"type":"object","x-talyx-vocabulary":"https://talyx.local/vocab/v2#/$defs/Summary"}

def compact(value):
    return json.dumps(value,ensure_ascii=False,separators=(",",":"),allow_nan=False)

def equal(a,b,detail):
    # Dict equality hides insertion order and int-vs-float differences.
    assert compact(a)==compact(b),(detail,a,b)

def expected(schemas,definitions):
    return [{"index":i,"input":tool_schema(item["input"],definitions),
             "summaryPaths":[list(path) for path in sorted(set(summary_paths(item["output"],definitions)))]}
            for i,item in enumerate(schemas)]

def refuse(fn):
    try:fn()
    except NativeCatalogUnavailable:return
    raise AssertionError("Invalid native projection accepted")

def official(engine,root):
    paths=[ROOT/"host/public/contract.json",*sorted((ROOT/"modules").glob("*/public/contract.json")),
           *sorted(prepare(root/"fixture-modules",("echo","consumer","late")).glob("*/public/contract.json"))]
    contracts=actions=hidden=fields=summaries=0
    for path in paths:
        contract=json.loads(path.read_text(encoding="utf-8"));defs=contract["$defs"]
        schemas=[];names=[]
        for name,spec in contract["actions"].items():
            if "callers" in spec and "ai" not in spec["callers"]:
                hidden+=1;continue
            schemas.append({"input":spec["input"],"output":spec["output"]});names.append(name)
        native=engine.ai_tool_projection(schemas,defs)
        equal(native,expected(schemas,defs),str(path.relative_to(ROOT) if path.is_relative_to(ROOT) else path.parent.parent.name))
        contracts+=1;actions+=len(schemas);summaries+=sum(len(row["summaryPaths"]) for row in native)
        for name,schema in zip(names,schemas,strict=True):
            detail=engine.ai_output_fields(schema["output"],defs)
            equal(detail,output_fields(schema["output"],defs),name)
            fields+=len(detail)
    print("PASS actual ordered public official+generated fixture contract metadata differential",json.dumps({
        "contracts":contracts,"visibleActions":actions,"hiddenPrefiltered":hidden,"outputFields":fields,"summaryPaths":summaries},sort_keys=True),flush=True)

def synthetic(engine):
    rng=random.Random(5901)
    # All definitions are static schema metadata, never actual action input.
    defs={
        "Z": {"type":"integer","minimum":10**130,"maximum":10**130+17},
        "中": {"type":"number","x-unit":"百分比"},
        "A": {"title":"root","type":"object","properties":{"nested":{"$ref":"#/$defs/Z"},"self":{"$ref":"#/$defs/A"}}},
        "B": {"$ref":"#/$defs/A","title":"override","description":"静态元数据"},
        "Shared": {"properties":{"summary":SUMMARY,"recur":{"$ref":"#/$defs/Shared"}}},
        "Rate": {"type":"number","x-unit":"percent"},
        "Unused":{"type":"null"},
        "https://not-a-resolver.invalid/root":{"type":"object","properties":{"v":{"type":"integer","const":10**100}}},
    }
    schemas=[
        {"input":{"$ref":"#/$defs/B","title":"用户","properties":{"z":{"$ref":"#/$defs/Z"},"中":{"$ref":"#/$defs/中"}}},
         "output":{"properties":{"a":{"$ref":"#/$defs/Shared","properties":{"direct":SUMMARY}},
                                   "b":{"additionalProperties":SUMMARY},"c":{"prefixItems":[SUMMARY,True,SUMMARY]}}}},
        {"input":{"anyOf":[{"$ref":"#/$defs/A"},{"type":"object"}],"$defs":{"old":{"type":"string"}},"type":None},
         "output":{"allOf":[{"properties":{"x":SUMMARY}}],"oneOf":[{"properties":{"x":SUMMARY,"é":SUMMARY}}],
                   "anyOf":[{"properties":{"z":SUMMARY}}],"properties":{"bad":True,"中":SUMMARY}}},
        {"input":{"$ref":"https://not-a-resolver.invalid/root","title":"no network"},
         "output":{"properties":{"x":{"$ref":"missing/path/Rate","type":"integer","x-unit":"tick"},
                                  "nested":{"type":"object","properties":{"items":{"type":"array","items":{"type":"number"}}}}}}},
        {"input":{"type":"object","opaque":{"$ref":"https://not-fetched.invalid/x"},"const":10**100+1},
         "output":{"type":"array","items":{"type":"array","items":{"type":"integer"}}}},
        {"input":{"properties":{"raw":{"type":"integer","enum":[10**100,0,-1]},"bool":True}},
         "output":{"properties":{"empty":{"type":""},"zero":{"type":0},"odd":{"type":["","string","string"]},
                                  "units":{"anyOf":[{"type":"number","x-unit":10**110},{"type":"integer","x-unit":0}]}}}},
        {"input":{},"output":{"properties":{"marker":{"x-talyx-vocabulary":SUMMARY["x-talyx-vocabulary"],"properties":{"ignored":SUMMARY}},
                                         "missing":{"$ref":"#/$defs/missing"}}}},
        {"input":{"$defs":{"nested":{"type":"object","properties":{"ref":{"$ref":"#/$defs/Z"}}}}},
         "output":{"type":"object","properties":{"a":{"type":"object","properties":{"b":{"type":"object","properties":{"deeper":{"type":"string"}}}}}}}},
        {"input":{"type":"object","properties":{"a":{"$ref":"#/$defs/A"}}},
         "output":True},
    ]
    # Seeded generated edge combinations around ordered unions and field/unit
    # merge, same data for both real transports and legacy oracle.
    for i in range(180):
        keys=["z","a","é","中",f"v{i}"];rng.shuffle(keys)
        props={}
        types=["string","integer","number","object","array","boolean"]
        for key in keys:
            choices=types[:];rng.shuffle(choices)
            props[key]={"anyOf":[{"type":choices[0],"x-unit":"old"},{"type":[choices[1],choices[0]],"x-unit":False}],
                        "oneOf":[{"type":choices[2]}],"allOf":[{"type":choices[3],"x-unit":"新"}],
                        "type":choices[4],"x-unit":"" if i%3==0 else "last"}
        schema={"properties":props}
        if i%3==0:schema["properties"]["wild"]={"items":SUMMARY}
        if i%4==0:schema["properties"]["r"]={"$ref":"#/$defs/Shared"}
        inp={"title":str(i),"properties":{key:{"$ref":rng.choice(["#/$defs/A","#/$defs/Z","#/$defs/中"])} for key in keys},
             "default":{"integer":10**120+i,"unicode":"中","bool":True,"float":1.0}}
        schemas.append({"input":inp,"output":schema})
    equal(engine.ai_tool_projection(schemas,defs),expected(schemas,defs),"synthetic tool and summary")
    detail_count=0
    for i,item in enumerate(schemas):
        try:want=output_fields(item["output"],defs)
        except (KeyError,TypeError,AttributeError,IndexError):
            refuse(lambda:engine.ai_output_fields(item["output"],defs));continue
        equal(engine.ai_output_fields(item["output"],defs),want,("synthetic output fields",i))
        detail_count+=1
    # Original generator ignores a missing local summary ref and non-object
    # schema; detail follows original suffix ref rules and refuses missing.
    assert engine.ai_tool_projection([{"input":{},"output":{"$ref":"#/$defs/absent"}}],defs)[0]["summaryPaths"]==[]
    # Noncanonical root reference cycle could loop forever in old helper;
    # selected refuses rather than executing old Python success/fallback.
    cyclic={"A":{"$ref":"#/$defs/B"},"B":{"$ref":"#/$defs/A"}}
    refuse(lambda:engine.ai_tool_projection([{"input":{"$ref":"#/$defs/A"},"output":{}}],cyclic))
    long_refs={f"R{i}":{"$ref":f"#/$defs/R{i+1}"} for i in range(150)}
    long_refs["R150"]={"type":"string"}
    for input_schema in ({"$ref":"#/$defs/R0"},{"type":"object","properties":{"missing":{"$ref":"#/$defs/absent"}}}):
        refuse(lambda:engine.ai_tool_projection([{"input":input_schema,"output":{}}],long_refs))
    refuse(lambda:engine.ai_tool_projection([{"input":{},"output":{"$ref":"#/$defs/R0"}}],long_refs))
    refuse(lambda:engine.ai_output_fields({"$ref":"#/$defs/R0"},long_refs))
    refuse(lambda:engine.ai_output_fields({"properties":{"bad":{"type":[1]}}},{}))
    refuse(lambda:engine.ai_tool_projection([{"input":{},"output":{"allOf":{"not":"an array"}}}],{}))
    refuse(lambda:engine.ai_tool_projection([{"input":{},"output":{}}]*4097,{}))
    # A wrong slot or malformed field record cannot be adopted.
    with patch.object(engine,"request",return_value=[{"index":1,"input":{},"summaryPaths":[]}]):
        refuse(lambda:engine.ai_tool_projection([{"input":{},"output":{}}],{}))
    with patch.object(engine,"request",return_value=[{"name":"x","type":"string","unit":None},{"name":"x","type":"number","unit":None}]):
        refuse(lambda:engine.ai_output_fields({},{}))
    assert engine.ai_tool_projection([{"input":{},"output":{}}],{})==[{"index":0,"input":{"type":"object"},"summaryPaths":[]}]
    print("PASS seeded synthetic ordering/ref/union/summary/field/integer/Unicode projections and bounded malformed/cycle/slot refusal",len(schemas),"tool+summary cases",detail_count,"exact detail cases",flush=True)

def main():
    for persistent in (False,True):
        engine=NativeCatalog(BINARY,SHA,persistent=persistent)
        try:
            with tempfile.TemporaryDirectory(prefix="talyx-ai-projection-") as path:
                official(engine,Path(path));synthetic(engine)
            print("PASS original AI metadata static corpus transport","persistent" if persistent else "one-shot",flush=True)
        finally:engine.close()

if __name__=="__main__":main()
