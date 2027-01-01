"""Exact saved-state metadata is not a global Developer registry oracle."""
import asyncio
from copy import deepcopy
from types import SimpleNamespace

import pytest
from talyx_sdk import ContractError
from modules.developer.backend.models import SavedProjectMetadataInput
from modules.developer.backend.saved_metadata import project_snapshot, read_saved_metadata

REQUEST=SavedProjectMetadataInput(snapshotId="saved",revision="a"*64,panelId="developer-panel")

def snapshot(project="registered-or-unknown"):
    sources=[{"kind":"file","uri":"file:///synthetic/private-name.txt","projectId":project}]
    return {"snapshotId":"saved","revision":"a"*64,"workspaceId":"workspace","workspace":{
        "version":6,"activePanelId":"developer-panel",
        "panels":[{"id":"developer-panel","kind":"module:developer","state":{
            "panelType":"developer.main","state":{"view":"editor","activeProjectId":project,
                "sources":sources,"activeSource":sources[0],"treeWidth":240}}}],
        "layout":{"panels":{"developer-panel":{}},
                  "grid":{"orientation":"HORIZONTAL","root":{"type":"branch","data":[
                     {"type":"leaf","data":{"id":"group","views":["developer-panel"]}}]}}}}}

def test_saved_reference_projection_does_not_claim_registration_or_expose_uri():
    original=snapshot()
    result=project_snapshot(original,"workspace",REQUEST)
    assert result=={"workspaceId":"workspace","snapshotId":"saved","revision":"a"*64,
                    "panelId":"developer-panel","projectReference":"registered-or-unknown",
                    "documentReferences":1,"activeDocumentIndex":0,"referenceOnly":True}
    assert "file:" not in str(result) and "private-name" not in str(result)
    unknown=project_snapshot(snapshot("unknown"),"workspace",REQUEST)
    assert {**result,"projectReference":"unknown"}==unknown
    for invalid in (
        ["workspace","panels",0,"state","state","checkpoint"],
        ["workspace","panels",0,"state","state","objectId"],
        ["workspace","layout","floatingGroups"],
        ["workspace","layout","grid","root","visible"],
    ):
        changed=deepcopy(original);obj=changed
        for key in invalid[:-1]:obj=obj[key]
        obj[invalid[-1]]=False if invalid[-1]=="visible" else {"unsupported":True}
        with pytest.raises(ContractError):project_snapshot(changed,"workspace",REQUEST)
    with pytest.raises(ContractError):project_snapshot(original,"foreign",REQUEST)
    changed=deepcopy(original)
    changed["workspace"]["panels"][0]["state"]["state"]["sources"][0]["projectId"]="foreign"
    with pytest.raises(ContractError):project_snapshot(changed,"workspace",REQUEST)

class Call:
    workspace_id="workspace"
    caller=SimpleNamespace(origin="user")
    def __init__(self,*,foreign=False,stale=False,busy=False):
        self.foreign=foreign;self.stale=stale;self.busy=busy;self.calls=[];self.loads=0
    async def call(self,name,body):
        self.calls.append((name,body))
        if name=="platform.workspace.list_open":
            return [{"workspaceId":"foreign" if self.foreign else "workspace","snapshotId":"saved","hasWindow":self.busy,"unsaved":False}]
        assert name=="platform.workspace.load" and body=={"snapshotId":"saved"}
        self.loads+=1
        value=snapshot()
        if self.stale and self.loads==2:value["revision"]="b"*64
        return value

def test_exact_scope_before_load_and_compare_after_no_other_calls():
    call=Call()
    assert asyncio.run(read_saved_metadata(REQUEST,call))["referenceOnly"]
    assert [n for n,_ in call.calls]==["platform.workspace.list_open","platform.workspace.load","platform.workspace.load","platform.workspace.list_open"]
    for refused in (Call(foreign=True),Call(busy=True)):
        with pytest.raises(ContractError):asyncio.run(read_saved_metadata(REQUEST,refused))
        assert refused.loads==0
    changed=Call(stale=True)
    with pytest.raises(ContractError):asyncio.run(read_saved_metadata(REQUEST,changed))
    assert changed.loads==2
