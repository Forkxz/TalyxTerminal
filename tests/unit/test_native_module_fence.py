import pytest
from talyx_sdk.errors import ContractError
from talyx_sdk.native_module import NativeModuleOperation, NativeOperationFence

GEN="a"*32; ID="b"*32

def operation(**extra):
    return NativeModuleOperation.model_validate({"generation":GEN,"sequence":1,"op":"prepare",
        "operationId":ID,"action":"read_chart","chartRevision":3,**extra})

def test_native_read_commit_and_anti_replay():
    fence=NativeOperationFence(GEN,3)
    assert fence.apply(operation())["writeAuthorized"] is False
    assert fence.apply(operation(sequence=2,op="commit",confirmed=True))["writeAuthorized"] is False
    with pytest.raises(ContractError):fence.apply(operation(sequence=3))

@pytest.mark.parametrize("bad",[
    {"generation":"c"*32},{"sequence":2},{"chartRevision":4},{"confirmed":True},
    {"op":"cancel"},{"op":"commit","confirmed":True},
])
def test_unknown_or_unprepared_operations_fail_closed(bad):
    fence=NativeOperationFence(GEN,3)
    with pytest.raises(ContractError):fence.apply(operation(**bad))
    assert fence.sequence==0 and fence.prepared is None

@pytest.mark.parametrize("action,confirm", [("read_chart",False),("write_chart",True),("write_chart",False)])
def test_prepare_is_not_write_authority(action,confirm):
    fence=NativeOperationFence(GEN,3)
    fence.apply(operation(action=action))
    with pytest.raises(ContractError):
        fence.apply(operation(action=action,sequence=2,op="commit",confirmed=confirm))
    assert fence.sequence==1
    assert fence.apply(operation(action=action,sequence=2,op="cancel"))["writeAuthorized"] is False
