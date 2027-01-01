"""Actually reconcile/release a mixed transaction and reopen original Host,
original Chart, and original Market handlers with no providers. Not a live UI
workspace mount; the exact native capture GUI is independently exercised.
"""
from __future__ import annotations
import asyncio
from pathlib import Path
import tempfile

import orjson
from host.instance import HostInstance
from host.native_dirty_save import read_journal
from live_native_dirty_release_fixture import seed_recovered
from native_dirty_recovery_fixture import evidence
from native_dirty_release_fixture import authorize_release,release
from live_native_editor_fixture import ROOT
from live_native_mixed_save_fixture import market_contents
from harness import running
from talyx_sdk.native_save_fence import admission_state

async def reopen(base,expected,original_market):
    root=base/"data";i=read_journal(root).intent
    modules=base/"original-reopen";modules.mkdir(exist_ok=True)
    if not (modules/"chart").exists():
        (modules/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
        (modules/"market").symlink_to(base/"modules/market",target_is_directory=True)
    lock=HostInstance(root);lock.acquire({"fixture":"mixed-original-reopen"})
    try:
        async with running(base,official_root=modules,wait=("market","chart")) as p:
            saved=await p.host.workspaces.load(i.scope["snapshot"])
            assert saved==orjson.loads(expected[0])
            assert saved["workspace"]["panels"][1]["state"]["state"]==i.capture["marketState"]
            listed=await p.call("chart.read_chart",{"view":"list"},workspace=i.scope["workspace"])
            assert {r["chartId"]:r["revision"] for r in listed["charts"]}=={r[0]:r[2] for r in expected[1]}
            src=await p.call("market.read_source",{"view":"list"},workspace=i.scope["workspace"])
            watch=await p.call("market.read_watchlist",{"view":"list","includeQuotes":False,"limit":40},workspace=i.scope["workspace"])
            assert len(src["sources"])==1 and any(v["name"]=="Fixture BTC" for v in watch["watchlists"])
            assert evidence(root)[4:7]==expected and admission_state(root)=="clear"
            # Existing synthetic source+watchlist database remains exact;
            # no navigation state is fabricated from the Market worker.
            current=market_contents(root/"modules/market")
            assert current==original_market, [k for k in original_market.keys()|current.keys() if current.get(k)!=original_market.get(k)]
    finally:lock.close()

def main():
    with tempfile.TemporaryDirectory(prefix="talyx-native-dirty-recovery-market-",dir="/tmp") as name:
        base=Path(name);root=base/"data"
        seed_recovered(base,"after_commit","finalize-commit",mixed=True)
        expected=evidence(root)[4:7]
        market=market_contents(root/"modules/market")
        assert release(root,authorize_release(root))=="released"
        for _ in range(2):asyncio.run(reopen(base,expected,market))
        assert evidence(root)[4:7]==expected and admission_state(root)=="clear"
        print("PASS actual mixed recovered/released Host and original Chart/Market reopen twice: exact mixed snapshot navigation and both saved Chart rows; Market stored files/rows unchanged")

if __name__=="__main__":main()
