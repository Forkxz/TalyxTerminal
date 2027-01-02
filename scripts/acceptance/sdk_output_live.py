"""Genuine original SDK output, authorization and restart audit in private fixture."""
from __future__ import annotations
import asyncio, ctypes, hashlib, json, os, sys
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
sys.path[:0]=[str(ROOT),str(ROOT/"sdk"),str(ROOT/"crates/talyx_worker_supervisor/tests")]
from live_worker import actual,authenticated,setup,BINARY,SHA,NativeWorkerFixture,wait_new
from tests.platform.harness import write_contract

EXTRA='''
from pydantic import Field
class FixtureTyped(Model):
    number:int=Field(alias="n")
    ready:bool=True
class FixtureCase(Model):
    case:str
FIXTURE_COUNT=0
@module.action(effects=["read"],callers=["module"])
async def fixture_typed(input:FixtureCase,call:Call)->FixtureTyped:
    """Test declared typed output without mutating any saved data."""
    global FIXTURE_COUNT
    FIXTURE_COUNT+=1
    values={"alias":{"n":7},"order":{"ready":False,"n":7},
            "model":FixtureTyped(n=7),"wrong":{"n":"7"},"extra":{"n":7,"extra":True},
            "unsafe":{"n":2**53}}
    return values[input.case]
@module.action(effects=["write"])
async def fixture_write_invalid(input:Empty,call:Call)->FixtureTyped:
    """Test a genuine in-memory fixture effect and invalid returned output."""
    global FIXTURE_COUNT
    FIXTURE_COUNT+=1
    return {"n":"7"}
@module.action(effects=["read"])
async def fixture_count(input:Empty,call:Call)->dict[str,int]:
    """Report the disposable fixture in-memory execution marker."""
    return {"count":FIXTURE_COUNT}
'''
CONSUMER='''
class FixtureCase(Model):
    case:str
@module.action(effects=["read"])
async def fixture_forward(input:FixtureCase,call:Call)->dict[str,Any]:
    """Call the ordinary original SDK and report its actual result/error."""
    from talyx_sdk.errors import ContractError
    try:return {"value":await CTX.call("echo.fixture_typed",{"case":input.case})}
    except ContractError as e:
        d=e.to_dict();d.pop("callId",None)
        return {"error":d}
'''
async def request(s,seq,cap,value,**extra):
    await s.send(json.dumps({"t":"call","id":str(seq),"cap":cap,**extra}).encode()+b"\n"+json.dumps(value).encode())
    while True:
        raw=await asyncio.wait_for(s.recv(),10);head,_,body=raw.partition(b"\n");env=json.loads(head)
        if env.get("id")!=str(seq):continue
        if env["t"]=="result":return ("result",json.loads(body) if body else None,body.decode())
        assert env["t"]=="error",env
        err=env["err"];err.pop("callId",None)
        return ("error",err,None)

async def run(native):
    kwargs={}
    if native:
        lib=Path(os.environ["TALYX_KERNEL_WAITING_LIBRARY"]).resolve()
        kwargs=dict(waiting_binary=lib,waiting_digest=hashlib.sha256(lib.read_bytes()).hexdigest(),
                    inflight=True,streams=True,events=True,native_socket=True,registry=True,
                    coordinated=True,unified=True,promotion=True,owned_sockets=True,
                    direct_send=True,promotion_send=True,recorded_send=True,
                    recorded_waiting=True,module_read_send=True,batched_read_status=True,
                    outbound_budget=(48*1024*1024,1024*1024))
    f=NativeWorkerFixture(BINARY,SHA,**kwargs)
    try:
        setup(f)
        for name,source in (("echo",EXTRA),("consumer",CONSUMER)):
            path=f.official/name/"backend/entry.py";path.write_text(path.read_text()+source);write_contract(f.official/name)
        async with actual(f,native) as p:
            async with await authenticated(p) as s:
                assert json.loads((await s.recv()).partition(b"\n")[0])["t"]=="welcome"
                rows={};seq=0
                async def call(label,cap,value,**extra):
                    nonlocal seq
                    seq+=1;result=await request(s,seq,cap,value,**extra);rows[label]=result;return result
                denied=await call("permission","echo.fixture_typed",{"case":"alias"})
                assert denied[0]=="error" and denied[1]["code"]=="permission_denied"
                spoof=await call("spoof","echo.fixture_typed",{"case":"alias"},**{"from":{"origin":"module","module":"consumer"}})
                assert spoof[0]=="error" and spoof[1]["code"]=="permission_denied"
                assert (await call("precount","echo.fixture_count",{}))[1]=={"count":0}
                for name,expected in (("alias",{"n":7}),("order",{"ready":False,"n":7}),("model",{"n":7})):
                    result=await call(name,"consumer.fixture_forward",{"case":name})
                    assert result[0]=="result" and result[1]=={"value":expected}
                    if name=="order":assert result[2]=='{"value":{"ready":false,"n":7}}'
                for name in ("wrong","extra","unsafe"):
                    result=await call(name,"consumer.fixture_forward",{"case":name})
                    assert result[0]=="result" and result[1]["error"]["code"]=="invalid_output",result
                    assert result[1]["error"]["execution"]=="failed",result
                for name in ("not_finite","infinite_untyped","big_integer"):
                    result=await call(name,"echo."+name,{})
                    assert result[0]=="error" and result[1]["code"]=="invalid_output"
                write=await call("write_effect","echo.fixture_write_invalid",{})
                assert write[0]=="error" and write[1]["code"]=="invalid_output"
                assert (write[1]["execution"],write[1]["effects"])==("unknown","may_have_occurred")
                assert (await call("postcount","echo.fixture_count",{}))[1]=={"count":7}
                extension=await call("extension","echo.greet_all",{})
                assert extension[1]=={"echo:own":{"text":"Hi Ann"},"consumer:polite":{"text":"Hello Ann"},
                                      "consumer:rude":{"error":"invalid_output"},"not text":{"error":"invalid_output"}}
                old=p.process("echo").process;old_pid=p.process("echo").endpoint.pid
                assert (await call("exit","echo.fixture_exit",{}))[0]=="result"
                await wait_new(p,old,native,7)
                assert p.process("echo").endpoint.pid!=old_pid
                assert (await call("fresh_count","echo.fixture_count",{}))[1]=={"count":0}
                assert (await call("fresh_alias","consumer.fixture_forward",{"case":"alias"}))[1]=={"value":{"n":7}}
                assert (await call("fresh_end_count","echo.fixture_count",{}))[1]=={"count":1}
                return rows
    finally:f.close()
async def main():
    a=await run(False);b=await run(True)
    assert a==b,(a,b)
    print(json.dumps({"default":a,"selected":b},sort_keys=True))
    print("PASS exact genuine original SDK output/permission/error/restart parity in default and selected runtime")
if __name__=="__main__":
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    asyncio.run(main())
