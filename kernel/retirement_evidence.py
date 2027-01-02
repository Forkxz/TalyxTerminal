"""Fixture-only exact local observations of original retirement delivery.

No payload/remote delivery or task-effect proof; no changes to original
callbacks, no retries. Exact subject and actual endpoint invocation scope.
"""
from __future__ import annotations
import threading
from contextlib import contextmanager
import ctypes
import inspect

# Original retirement delivery helpers are synchronous on the owner thread.
# Do not use ContextVar: a real create_task inside a callback would copy
# the observer and retain old subject/envelope in an unrelated async task.
_state=threading.local()
_MISSING=object()

def note_local_delivery(endpoint,envelope,accepted):
    """Called only at concrete original local action or explicit no-op."""
    probe=getattr(_state,"probe",None)
    if probe is not None and probe[0] is endpoint and probe[1] is envelope:
        probe[2].append(1 if accepted else 2)

def _exact(subject):
    item=getattr(_state,"item",None)
    return item if subject is not None and item is not None and item.subject is subject else None
def observe_status(subject,error):
    item=_exact(subject)
    if item is not None and type(error) is dict:
        execution=error.get("execution")
        if execution in ("unknown","not_started","failed"):item.statuses.add(execution)
        if error.get("code")=="cancelled":item.cancelled=True
def observe_delivery(subject,endpoint,envelope,body=_MISSING):
    item=_exact(subject)
    if item is None:return endpoint.deliver(envelope) if body is _MISSING else endpoint.deliver(envelope,body)
    observe_status(subject,envelope.get("err"))
    probe=(endpoint,envelope,[])
    previous=getattr(_state,"probe",None);_state.probe=probe
    try:
        result=endpoint.deliver(envelope) if body is _MISSING else endpoint.deliver(envelope,body)
        if len(probe[2])!=1 or inspect.isawaitable(result):item.uncertain=True
        else:item.local.append(probe[2][0])
        return result
    except BaseException:
        item.uncertain=True;raise
    finally:_state.probe=previous
def observe_callback(subject,callback,body,error):
    item=_exact(subject)
    if item is None:return callback(body,error)
    observe_status(subject,error)
    try:
        result=callback(body,error)
        if inspect.isawaitable(result):item.uncertain=True;item.callback_failed=True
        else:item.callbacks+=1
        return result
    except BaseException:
        item.uncertain=True;item.callback_failed=True;raise
def observe_fault(subject):
    item=_exact(subject)
    if item is not None:item.uncertain=True
def observe_skip(subject):
    item=_exact(subject)
    if item is not None:item.local.append(2)

class ItemObservation:
    def __init__(self,subject,require_callback=False,skip=False,uncertain=False):
        self.subject=subject;self.require_callback=require_callback
        self.local=[2] if skip else [];self.callbacks=0;self.callback_failed=False;self.uncertain=uncertain
        self.statuses=set();self.cancelled=False
    def callback_outcome(self):
        if self.callback_failed or self.callbacks>1 or (self.require_callback and self.callbacks!=1):return 1
        return 0 if self.callbacks==1 else 2
    def outcome(self):
        if self.callback_outcome()==1 or self.uncertain or not self.local or (self.require_callback and self.callbacks!=1) or self.callbacks>1 or len(self.statuses)>1:return 2
        # Explicit local original queue/write/future vs explicit local skip.
        # Mixed accepted+skipped isn't a complete local delivery claim.
        if 2 in self.local:return 1
        return 0

class RetirementDelivery:
    def __init__(self,rt,result):
        self.rt=rt;self.key=result.lifecycle_key;self.plan=result.lifecycle_plan
        self.expected=[result.waiting_origin,len(result.waiting),len(result.calls),len(result.streams),len(result.events)]
        self.observed=[result.waiting_origin,0,0,0,len(result.events)]
        self.outcomes=[0,0,0];self.statuses=[0,0,0,0];self.callbacks=[0,0,0]
        if not all(x.terminal for x in result.events):raise ValueError("original event detach")
        raw=(ctypes.c_uint32*5)(*self.expected)
        if rt.lib.talyx_runtime_retirement_delivery_begin(rt.handle,self.key,self.plan,raw,5)!=0:raise ValueError("local begin receipt")
        v=rt.lifecycle_view(self.key)
        if v[:2]!=(1,1) or v[3]&1 or v[4]!=self.plan or list(v[5:10])!=self.expected:
            raise ValueError("local begin view")
    @contextmanager
    def item(self,domain,subject,**kwargs):
        info=ItemObservation(subject,**kwargs)
        previous=getattr(_state,"item",None);_state.item=info
        try:yield
        except BaseException:
            info.uncertain=True;raise
        finally:
            _state.item=previous
            self.observed[domain]+=1;self.outcomes[info.outcome()]+=1;self.callbacks[info.callback_outcome()]+=1
            if len(info.statuses)==1:
                k=next(iter(info.statuses));self.statuses[("unknown","not_started","failed").index(k)]+=1
            if info.cancelled:self.statuses[3]+=1
    def finish(self,normal):
        rt=self.rt;values=[*self.observed,*self.outcomes,*self.statuses,*self.callbacks]
        try:
            raw=(ctypes.c_uint32*15)(*values)
            if rt.lib.talyx_runtime_retirement_delivery_finish(rt.handle,self.key,self.plan,raw,15,int(normal))!=0:
                raise ValueError("local finish receipt")
            phase=2 if normal and self.expected==self.observed and not self.outcomes[2] and not self.callbacks[1] else 3
            v=rt.lifecycle_view(self.key)
            if v[1]!=phase or v[3]&1 or v[4]!=self.plan or list(v[5:10])!=self.expected or list(v[10:25])!=values:
                raise ValueError("local finish view")
        except Exception:rt.lifecycle_fault(self.key,self.plan)
