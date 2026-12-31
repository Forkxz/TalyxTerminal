"""Host-only lease generation/identity regression, independent of transport timing."""
import asyncio

import pytest
from talyx_sdk.errors import ContractError
from host.workspaces import Workspaces


def test_revoked_preview_cleanup_cannot_remove_new_generation(tmp_path):
    async def scenario():
        workspaces = Workspaces(tmp_path/"platform", tmp_path/"folders", (tmp_path/"platform",))
        ws = (await workspaces.open({"name":"Preview lease fixture"}))["workspaceId"]
        state = {"version":6, "panels":[], "activePanelId":"",
                 "layout":{"grid":{"root":{"type":"branch","data":[]},"width":1000,"height":1000,
                                   "orientation":"HORIZONTAL"},"panels":{}}}
        saved = await workspaces.save({"name":"Preview lease fixture","workspace":state}, ws)
        async def acquire(session, valid=lambda:True):
            return await workspaces.acquire_native_chart_preview(
                ws, session, saved["snapshotId"], saved["revision"], valid)
        old = await acquire("old-session")
        with pytest.raises(ContractError) as denied:
            await acquire("other-session")
        assert denied.value.code == "conflict"
        workspaces.window_closed("old-session")
        assert old.revoked.is_set()
        new = await acquire("new-session")
        workspaces.release_native_chart_preview(old)
        assert workspaces.native_chart_previews[ws] is new
        assert not new.revoked.is_set()
        token = workspaces.begin_chart_window_stream(ws)
        assert new.revoked.is_set()
        with pytest.raises(ContractError):
            await acquire("third-session")
        workspaces.end_chart_window_stream(ws, token)
        alive = True
        third = await acquire("third-session", lambda:alive)
        workspaces.release_native_chart_preview(new)
        assert workspaces.native_chart_previews[ws] is third
        alive = False
        workspaces.invalidate_native_chart_modules()
        assert third.revoked.is_set()
        workspaces.release_native_chart_preview(third)
        assert not workspaces.native_chart_previews
        assert not workspaces.sessions
    asyncio.run(scenario())
