from copy import deepcopy
import pytest
from host.native_save import chart_manifest
from talyx_sdk.errors import ContractError


def panel(id="p", chart="chart-abc", revision=3):
    return {"id":id, "kind":"module:chart",
            "state":{"panelType":"chart.main", "opaqueEnvelope": {"keep":[None,1]},
                     "state":{"version":1,"layout":{"active":chart,"charts":[chart],"opaqueLayout future":[1, None]},
                              "revisions":{chart:revision},"opaqueInner":{"untouched":True}}}}


def workspace(*panels):
    return {"version":6,"panels":list(panels),
            "layout":{"panels":{p["id"]:{} for p in panels},"opaqueDock":"keep"}}


def test_derive_complete_manifest_preserves_opaque_state():
    value=workspace(panel("p2","chart-b",7),panel("p1","chart-a",3))
    before=deepcopy(value)
    assert chart_manifest(value)==[{"chartId":"chart-a","revision":3},{"chartId":"chart-b","revision":7}]
    assert value==before


@pytest.mark.parametrize("bad", ["unsupported_module","duplicate_panel","duplicate_chart","missing_revision",
                                "extra_revision","bool_revision","fractional_revision","unsafe_integer",
                                "wrong_panel_type","unmounted","future_version","invalid_active","wrong_dock"])
def test_refuses_ambiguous_or_incomplete_captures(bad):
    value=workspace(panel())
    p=value["panels"][0]; state=p["state"]["state"]; layout=state["layout"]
    if bad=="unsupported_module": p["kind"]="module:market"
    elif bad=="duplicate_panel": value["panels"].append(panel())
    elif bad=="duplicate_chart":
        value["panels"].append(panel("other"));value["layout"]["panels"]["other"]={}
    elif bad=="missing_revision": state["revisions"]={}
    elif bad=="extra_revision": state["revisions"]["chart-extra"]=3
    elif bad=="bool_revision": state["revisions"]["chart-abc"]=True
    elif bad=="fractional_revision": state["revisions"]["chart-abc"]=2.5
    elif bad=="unsafe_integer": state["revisions"]["chart-abc"]=2**53
    elif bad=="wrong_panel_type": p["state"]["panelType"]="chart.other"
    elif bad=="unmounted": p["state"]["state"]=None
    elif bad=="future_version": state["version"]=2
    elif bad=="invalid_active": layout["active"]="chart-other"
    elif bad=="wrong_dock": value["layout"]["panels"]={}
    before=deepcopy(value)
    with pytest.raises(ContractError) as error: chart_manifest(value)
    assert error.value.code=="unsupported"
    assert value==before
