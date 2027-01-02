"""Long original synthetic workload with exact source/receiver tick sequence.

Only private copied original fixture modules are instrumented. The source
counts successful original SDK writer.write returns for the tick item,
not presumed scheduled ticks. Post-work receipt trace is joined by the
exact sequence and original send timestamp after a bounded drain interval.
No extra tick subscription, provider call, or production SDK modification.
"""
from __future__ import annotations

ECHO_SOURCE = '''
# Test-only observation of actual original SDK send (not a replacement).
import orjson
_tick_emit_trace=[]
_tick_trace_subscription=None
def _install_tick_trace(call):
    global _tick_trace_subscription
    if _tick_trace_subscription is not None:raise RuntimeError("expected one fixture stream")
    _tick_trace_subscription=call.request_id
    original=call.process.send
    def observe(envelope,body=b""):
        result=original(envelope,body)
        if envelope.get("t")=="item" and envelope.get("sub")==_tick_trace_subscription:
            item=orjson.loads(body)
            assert isinstance(item,dict) and set(item)=={"n","sentAt"}
            _tick_emit_trace.append([str(envelope["sub"]),item["n"],item["sentAt"]])
            if len(_tick_emit_trace)>10000:raise RuntimeError("fixture trace capacity")
        return result
    # Original process is executed via python -m, so capture its *actual*
    # instance rather than patching a second import of its class.
    call.process.send=observe
@module.action(effects=["read"])
async def fixture_tick_emit_trace(input:Empty,call:Call)->dict[str,Any]:
    """Actual successful original SDK send returns, synthetic tick only."""
    return {"ticks":list(_tick_emit_trace)}
'''

CONSUMER_SOURCE = '''
_tick_receive_trace=[]
class FixtureSustained(Model):
    rows:int
    duration_s:float
@module.action(effects=["read"])
async def fixture_sustained(input:FixtureSustained,call:Call)->dict[str,Any]:
    """Identical original two-hop page read loop for measured duration."""
    if input.rows!=10000 or not 1<=input.duration_s<=35:raise ValueError("fixture limits")
    STATE["latencies"].clear()
    durations=[]
    start_wall=time.time()*1000
    until=time.perf_counter()+input.duration_s
    while time.perf_counter()<until:
        stamp=time.perf_counter()
        page=await CTX.call("echo.page",{"rows":input.rows})
        durations.append((time.perf_counter()-stamp)*1000)
        assert len(page["columns"]["time"])==input.rows
    finish_wall=time.time()*1000
    return {"pages":durations,"ticks":list(STATE["latencies"]),"start_wall_ms":start_wall,"finish_wall_ms":finish_wall}
@module.action(effects=["read"])
async def fixture_tick_receive_trace(input:Empty,call:Call)->dict[str,Any]:
    """Actual consumer stream iterator receipt sequence."""
    return {"ticks":list(_tick_receive_trace)}
'''

def prepare(fixture):
    from tests.platform.harness import write_contract
    assert fixture._root_valid() and not fixture._bound
    e=fixture.official/"echo/backend/entry.py"
    c=fixture.official/"consumer/backend/entry.py"
    assert e.resolve().is_relative_to(fixture.official) and c.resolve().is_relative_to(fixture.official)
    echo=e.read_text()
    tick_mark='    n = 0\n    while True:\n        n += 1\n        yield {"n": n, "sentAt": time.time() * 1000}'
    assert echo.count(tick_mark)==1
    echo=echo.replace(tick_mark,'    _install_tick_trace(call)\n'+tick_mark)
    e.write_text(echo+ECHO_SOURCE)
    src=c.read_text()
    mark='        STATE["ticks"] += 1'
    assert src.count(mark)==1
    src=src.replace(mark,mark+'\n        _tick_receive_trace.append([tick["n"],tick["sentAt"],time.time()*1000])\n        if len(_tick_receive_trace)>10000:raise RuntimeError("fixture trace capacity")')
    c.write_text(src+CONSUMER_SOURCE)
    write_contract(fixture.official/"echo");write_contract(fixture.official/"consumer")

def compare(result,emitted,received):
    start,end=result["start_wall_ms"],result["finish_wall_ms"]
    tracks={x[0] for x in emitted}
    # Only one real echo.ticks subscription in the existing fixture.
    assert len(tracks)==1,tracks
    matching=[(n,stamp) for _,n,stamp in emitted if start<=stamp<=end]
    assert matching and len(matching)==len(set(matching))
    received_keys=[(n,stamp) for n,stamp,at in received]
    expect=set(matching)
    actual=[x for x in received_keys if x in expect]
    assert len(actual)==len(set(actual)), "duplicate actual tick receipt"
    gaps=sorted(expect-set(actual))
    ordered=[x for x in matching if x in set(actual)]
    assert actual==ordered, "actual tick reordering"
    inside=[(n,stamp,at) for n,stamp,at in received if (n,stamp) in expect and at<=end]
    return {"emitted":len(matching),"received_by_work_end":len(inside),
            "received_after_bounded_drain":len(actual),"missing_after_bounded_drain":len(gaps),
            "duplicates":0,"reordered":0,"missing_sequence":gaps,
            "source_ticks_in_work":matching,"receiver_ticks_in_work_or_drain":
            [(n,stamp,at) for n,stamp,at in received if (n,stamp) in expect]}
