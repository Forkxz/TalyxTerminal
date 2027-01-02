"""Audit the unchanged original SDK; offline counterfactuals never installed."""
from __future__ import annotations
import argparse, asyncio, hashlib, json, platform, random, statistics, sys, time
from dataclasses import dataclass
from datetime import date, datetime, timezone
from enum import Enum
from pathlib import Path
from typing import Annotated, Any, Literal
from typing_extensions import TypedDict
import numpy as np
import orjson, pydantic, pydantic_core
from pydantic import Field, ValidationError
from talyx_sdk import wire
from talyx_sdk.columns import TextColumn, text_column
from talyx_sdk.declare import Model
from talyx_sdk.errors import ContractError
from talyx_sdk.process import Codec, _plain, _short
sys.path.insert(0,str(Path(__file__).resolve().parents[2]))

class Alias(Model):
    count: int = Field(alias="n")
    ready: bool = True
    optional: str | None = None
class Number(Model):
    x:int
class Row(TypedDict):
    x:int
@dataclass
class Data:
    x:int
class Color(str,Enum):
    red="red"
class A(Model):
    kind:Literal["a"]
    n:int
class B(Model):
    kind:Literal["b"]
    text:str="默认"
Union=Annotated[A|B,Field(discriminator="kind")]
Decimal=Annotated[str,Field(pattern=r"^-?(0|[1-9][0-9]*)(\.[0-9]+)?$")]
Column=text_column(Decimal,nullable=True)

def corpus():
    rows=[
        ("alias-dict",Alias,{"n":1}),("alias-extra",Alias,{"n":1,"extra":False}),
        ("alias-model",Alias,Alias(n=1)),("alias-explicit-default",Alias,Alias(n=1,ready=True)),
        ("alias-dict-order",Alias,{"ready":False,"n":1}),("alias-wrong-key",Alias,{"count":1}),
        ("union-default",Union,{"kind":"b"}),("union-wrong-tag",Union,{"kind":"c","n":1}),
        ("union-wrong-type",Union,{"kind":"a","n":"1"}),("union-int-str",int|str,"1"),
        ("model-constructed-invalid",Number,Number.model_construct(x="1")),
        ("date-instance",date,date(2024,6,3)),("date-json",date,"2024-06-03"),
        ("date-bad",date,"2024/06/03"),("datetime-zone",datetime,datetime(2024,6,3,tzinfo=timezone.utc)),
        ("enum-instance",Color,Color.red),("enum-json",Color,"red"),("enum-invalid",Color,"blue"),
        ("tuple-as-list",tuple[int,...],[1,2]),("list-as-tuple",list[int],(1,2)),
        ("dataclass",Data,Data(1)),("dataclass-dict",Data,{"x":1}),
        ("typed-dict",Row,{"x":1}),("typed-dict-extra",Row,{"x":1,"y":2}),
        ("text-column",Column,TextColumn('["1",null,"-0.5"]')),
        ("text-column-whitespace",Column,TextColumn('[ "1", null, "-0.5" ]')),
        ("text-column-bad",Column,TextColumn('["1e3"]')),("text-column-malformed",Column,TextColumn('["1"')),
        ("text-list",Column,["1",None,"-0.5"]),("numpy-int-safe",Any,np.int64(2**53-1)),
        ("numpy-int-unsafe",Any,np.int64(2**53)),("numpy-array-safe",Any,np.array([-(2**53-1)],dtype=np.int64)),
        ("numpy-array-unsafe",Any,np.array([-(2**53)],dtype=np.int64)),("numpy-nan",Any,np.array([float("nan")])),
        ("any-nan",Any,{"nested":[float("nan")]}),("unicode",str,"汉字🟢"),("lone-surrogate",str,"\ud800"),
        ("dict-int-key",dict[int,int],{1:2}),
    ]
    scalars=[None,False,True,0,1,-1,1.0,-0.0,1.25,float("nan"),float("inf"),float("-inf"),
             2**53-1,2**53,-(2**53-1),-2**53,"1","false","", "汉字",b"1",[1],{"x":1}]
    for typ in (int,float,bool,str,int|None,float|None,int|str,Any):
        for i,v in enumerate(scalars):
            rows.extend([(f"scalar-{typ}-{i}",typ,v),(f"list-{typ}-{i}",list[typ],[v]),
                         (f"dict-{typ}-{i}",dict[str,typ],{"x":v})])
    rng=random.Random(871)
    for i in range(300):
        v=[rng.choice(scalars) for _ in range(rng.randrange(0,8))]
        rows.append((f"mixed-{i}",rng.choice((list[int],list[float],list[int|str],list[Any])),v))
    return rows

def encode_first(codec,value):
    data=wire.encode(_plain(value))
    try:codec.adapter.validate_json(data,strict=True)
    except ValidationError as exc:raise ContractError("invalid_output",_short(exc),execution="failed") from exc
    return data
def validated_dump(codec,value):
    try:normalized=codec.adapter.validate_python(value,strict=True)
    except ValidationError:return codec.check(value)
    return codec.adapter.dump_json(normalized,by_alias=True,exclude_unset=True)
def failure(e):
    return ({"kind":"contract","error":e.to_dict()} if isinstance(e,ContractError)
            else {"kind":"other","type":type(e).__name__,"message":str(e)})
def outcome(fn):
    try:return {"kind":"bytes","hex":fn().hex()}
    except Exception as e:return failure(e)
def corpus_report():
    rows=[]
    for name,annotation,value in corpus():
        try:codec=Codec(annotation)
        except Exception as e:
            err={"kind":"constructor","type":type(e).__name__,"message":str(e)}
            rows.append({"case":name,"original":err,"accept":err,"encode_first":err,"validated_dump":err})
            continue
        origin=outcome(lambda:codec.check(value))
        try:
            assert codec.accept(value) is value
            accept={"kind":"identity"}
        except Exception as e:accept=failure(e)
        rows.append({"case":name,"original":origin,"accept":accept,
                     "encode_first":outcome(lambda:encode_first(codec,value)),
                     "validated_dump":outcome(lambda:validated_dump(codec,value))})
    for alt in ("encode_first","validated_dump"):
        assert any(r["original"]!=r[alt] for r in rows)
    assert any(r["original"]["kind"]!="bytes" and r["validated_dump"]["kind"]=="bytes" for r in rows)
    assert any(r["original"]["kind"]==r["validated_dump"]["kind"]=="bytes" and r["original"]!=r["validated_dump"] for r in rows)
    return rows

async def local_report():
    from tests.fixtures.platform.echo.backend.entry import page,Page,PageOut
    value=await page(Page(rows=10000),None)
    codec=Codec(PageOut)
    body=codec.check(value)
    assert len(orjson.loads(body)["columns"]["time"])==10000
    methods={"validate_python":lambda:codec.adapter.validate_python(value,strict=True),
             "wire_encode":lambda:wire.encode(value,checked=codec.finite),
             "original_check":lambda:codec.check(value),
             "encode_first_counterfactual":lambda:encode_first(codec,value),
             "validated_dump_counterfactual":lambda:validated_dump(codec,value),
             "decode":lambda:wire.decode(body)}
    assert methods["encode_first_counterfactual"]()==body
    assert methods["validated_dump_counterfactual"]()==body
    samples=[]
    for block in range(7):
        names=list(methods)
        if block%2:names.reverse()
        for name in names:
            func=methods[name]
            for _ in range(20):func()
            t=time.thread_time_ns()
            for _ in range(300):func()
            samples.append({"block":block,"operation":name,"cpu_ms_per_page":(time.thread_time_ns()-t)/300/1e6})
    return {"body_bytes":len(body),"body_sha256":hashlib.sha256(body).hexdigest(),"samples":samples,
            "medians":{n:statistics.median(r["cpu_ms_per_page"] for r in samples if r["operation"]==n) for n in methods}}
def main():
    ap=argparse.ArgumentParser();ap.add_argument("--out",type=Path,required=True);args=ap.parse_args()
    rows=corpus_report();local=asyncio.run(local_report())
    args.out.write_text(json.dumps({"versions":{"python":platform.python_version(),"pydantic":pydantic.__version__,
        "pydantic_core":pydantic_core.__version__,"orjson":orjson.__version__,"numpy":np.__version__},
        "corpus":rows,"local":local},ensure_ascii=True,indent=2))
    for alt in ("encode_first","validated_dump"):
        bad=[r for r in rows if r["original"]!=r[alt]]
        print(alt,"different observations",len(bad),"/",len(rows),
              "new acceptance",sum(r["original"]["kind"]!="bytes" and r[alt]["kind"]=="bytes" for r in bad),
              "new refusal",sum(r["original"]["kind"]=="bytes" and r[alt]["kind"]!="bytes" for r in bad),
              "changed bytes",sum(r["original"]["kind"]==r[alt]["kind"]=="bytes" for r in bad))
    print(json.dumps(local["medians"],sort_keys=True))
    print("PASS original differential corpus and CPU attribution; alternatives not installed")
if __name__=="__main__":main()
