"""Restricted mixed Chart + Market navigation capture for disposable editor fixture.
Original native_save.chart_manifest remains Chart-only and default deny.
Market's current frontend module exposes captureState, no prepareSave/onSaved.
This fixed inventory supports only original Board sources/watchlists navigation;
no provider operation, watchlist change, or Market backend save.
"""
from __future__ import annotations
from copy import deepcopy
from .native_save import chart_manifest

def require(ok,message):
    from .native_journal import JournalConflict
    if not ok:raise JournalConflict(message)

def market_state(value):
    required={"area","market","page","list","mode","data","getTab"}
    require(isinstance(value,dict) and set(value)==required
            and value["area"] in ("data","watchlists") and value["data"]=="sources"
            and value["market"] in ("global","a-shares","us","hk","tw","crypto")
            and value["page"] in ("overview","sectors","dragon-tiger")
            and value["list"] in ("mine","limit","yest","margin")
            and value["mode"] in ("conditions","formula","script")
            and value["getTab"] in ("history","live"),
            "Unsupported Market Board capture; only exact read-only sources/watchlists")
    return value

def panels(workspace,scope):
    ps=workspace["panels"]
    require(isinstance(ps,list) and len(ps)==2 and ps[0]["id"]==scope["panel"]
            and ps[0]["kind"]=="module:chart" and ps[1]["id"]==scope["market"]["panel"]
            and ps[1]["kind"]=="module:market" and ps[0]["id"]!=ps[1]["id"]
            and set(workspace["layout"]["panels"])=={p["id"] for p in ps},
            "Exact ordered Chart+Market panel inventory required")
    envelope=ps[1]["state"]
    require(envelope["panelType"]=="market.main" and all(type(envelope[k]) is int and envelope[k]==1
            for k in ("linkageVersion","stateVersion") if k in envelope),
            "Unsupported Market panel envelope")
    market_state(envelope["state"])
    return ps

def manifest(workspace,scope):
    if "market" not in scope:return chart_manifest(workspace)
    chart,market=panels(workspace,scope)
    subset=deepcopy(workspace)
    subset["panels"]=[chart]
    subset["layout"]["panels"]={chart["id"]:workspace["layout"]["panels"][chart["id"]]}
    return chart_manifest(subset)

def expected_market(old,proposed):
    old=market_state(old);proposed=market_state(proposed)
    require(proposed==old|{"area":proposed["area"]},"Market changed more than local Board navigation")
    return proposed

def inventory(scope,chart_state,market):
    return [{"panel":scope["panel"],"kind":"module:chart","state":chart_state},
            {"panel":scope["market"]["panel"],"kind":"module:market","state":market}]
