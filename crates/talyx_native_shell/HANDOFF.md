# TALYX native Shell — first-round handoff

**Source acceptance point:** Shell stage 33, commit
`afe72dc4e8ef63eeeba1cceeef9177e6bb4f13cf`, tree
`24f35f0222bdeb41c49d0db65ecece4daac8a560`.
This is the independent `feat/rust-egui-shell` branch based on upstream/fork
Electron main `4f0ef745dbf40682c6007dbd9a4f99c35f49404f`.
No main merge, installer rollout or production workspace overwrite is part of this handoff.
The latest implementation acceptance is a functional **read-only native Shell
preview**, not a replacement for all Electron workflows.

At the first-round implementation acceptance point, the dependency was pinned
to `a20ea23664d81b8cd33c745c2048c8835a435104` (Chart stage 33). The subsequent
second-round Stage 34 pin integration moves [Cargo.toml](Cargo.toml) and
[Cargo.lock](Cargo.lock) to exact Chart first-round handoff
`d104544737c6b0d60ad75fe92e825b7ce8775579` (see Stage 34 in [README.md](README.md));
the matrix below remains a historical first-round acceptance record. Both pins
use the single resolved egui-charts git revision `125bae96e92a5720a72c5bd3d6ee35f0c781bd62` and
eframe 0.37.0. At initial handoff inspection the **independent** Chart branch was
`17ac8a88fdf5eef9b26544f99aa0194833836cdb`; it then independently published
Chart stage 38 `22286317dd2c6fd3155a12ffbdc0a4dabcaa14d8`, tree
`de5aea4de80cdcc2e6cfde0c5fd6f9667df92ccd` with 118 standalone Chart tests.
At first-round acceptance, features introduced after the then-pinned Chart
commit were **not** claimed to be present in Shell. Stage 34 changes the
dependency, not the production Shell capability boundary: standalone Chart
alert actions and future editor participant APIs are not automatically
wired into Shell. Further dependency updates are explicit pin/integration
checkpoints, not
a merge of Chart implementation files. Verify the exact branch SHA, tree,
Cargo graph, ABI/wire compatibility and genuine embedded fixtures before
accepting a different pin.

## Try the native Shell safely

**Recommended developer preview (Linux only):** a repository checkout and
an already provisioned developer Python environment that imports the original
TALYX Host dependencies; Rust >=1.95 (tested 1.101.0), warm Cargo dependency
cache, OpenGL, X11/Wayland. From the repo root:

```sh
python scripts/native_shell_preview.py --confirm-disposable
# No window, verify the real read-only bridge/catalog then tear down:
python scripts/native_shell_preview.py --confirm-disposable --check-only
# Optional evidence, a new file (no overwrite):
python scripts/native_shell_preview.py --confirm-disposable --report preview-result.json
```

The launcher builds the default executable with `--release --locked --offline
--no-default-features`, reserves an actual inherited loopback socket, starts
the **original Python Host** with a new private temporary profile/MemorySecrets,
checks its exact private-pipe instance against health, runs native
`--check-host` using the actual allowed Origin and Host-assigned session, then
opens the real eframe window. All business workers are deliberately stopped:
catalog icons/details are real installed manifests, not running Chart/Market
processes. Close the window to stop the owned children; errors also trigger
bounded cleanup. No token/user profile/provider is accessed. No new network
sandbox is provided and SIGKILL of the launcher itself cannot guarantee GUI or
directory cleanup. The original Host's production entry point and Electron
installers are untouched. Linux Python dependencies are developer-provisioned,
not a shipped or officially locked Linux distribution: upstream `uv.lock`
declares Windows AMD64 and Apple Silicon CPython 3.13, while actual Linux
verification used Python 3.12. Do not run a full dependency sync or install
platform-specific native wheels on a real user computer merely to try this.

For a completely offline UI, with the Rust dependencies already available:

```sh
cargo run --locked --offline --manifest-path crates/talyx_native_shell/Cargo.toml
```

Advanced fixture-only integration connects the default binary to a separately
prepared **disposable** actual Host with the exact UI Origin configured by
that Host and a verified saved snapshot. The optional recorded Market/replay/
layout-link examples are specifically feature-gated lab executables; none is
a default live provider/authentication path. See the test recipes below.
Do not connect this incomplete preview to an existing user data root to test
editing, lifecycle, recovery or deployment. The existing Electron app remains
the production path.

## Parity and acceptance matrix

Status: **native** = implemented and tested for the stated scope; **partial**
= working slice with explicitly missing behavior; **lab** = isolated fixture
only, not enabled in production; **missing** = no verified implementation.

| Original Electron / platform surface | Native status at stage 33 | Exact verified behavior / evidence | Not yet accepted |
|---|---|---|---|
| Home (`HomeWindow.tsx`, `HomeScreen.css`), clock, six zones, recent workspace, dark/light | Native/partial | Native eframe Home and Workspaces, real Host catalog, static amber mineral mesh, default fonts, 1180x760/540x530 test; actual default window (stages 1, 30) | Animated HomeStone WebGL and exact fonts, OS chrome/accessibility and full responsive parity |
| Workspaces (`ManagerScreen`, `savedWorkspaces`) | Native/partial | Search/recent, open saved snapshot with original Host `show=false`, local tab focus/close, stale boot/revision and closed open-record invalidation/reload, actual catalog lifecycle stage 23 `81622ab342c56124870e3388d6cf0b50a63cbe1f` | Full native multi-window registration, close/stop/delete/duplicate workflow and simultaneous live multi-observer |
| Dockview v6 (`workspacePersistence.ts`, `WorkspaceFrame`) | Native/partial | Nested weighted tabs/split/resize; scratch add/remove/rename and first-save; saved local resize preview only; strict fallback for unsupported floating/popout/malformed snapshots; recursive native UI layout tests stages 2–3 | Floating/popouts, full reorder/outer-edge compatibility, saved-layout overwrite, real opaque module capture |
| Host bridge/catalog | Native/partial | Existing loopback `/ws/bridge` allowed Origin and Host session, exact revision/module PID/digest, independent current native presentation and preview leases; no broad desktopToken; real Host ordinary precedence/reconnect/stale clearing stage 21 `430f586d74181c2bd64907d396343d0bcb977c52` | Real native editor registration, safe scoped live Market bridge; desktop bootstrap/configuration/updates parity |
| Workspace writes | Partial | Explicit first-save of new scratch **layout only**, unique UUID/named confirmation; exact revision-guarded rename of saved metadata; no overwrite of an existing workspace; first-save may leave a scratch open record if failed. Host snapshot remains authoritative | Existing saved state persistence, mounted module hooks, native edit/dirty/flush/rollback, multistore transaction/recovery |
| Saved Chart panel registry / canvas | Native/partial | Real official Chart inventory, actual shared read-only `ChartScene`, canonical stream, local visual controls and scope/epoch fencing. Stage 21 removed duplicate scene orchestration; stage 22 `a0670a1be5854232b3d5bb352ca268f2243bc9c5` multiple panel layout/inventory, **one actual active observer at a time** | Writable editor, multiple simultaneous production Chart observers, native replay commands, full settings and latest Chart dependency |
| Market/Orderflow/DOM | Lab/partial | Stage 24 test-only bounded historical `market.read_series fill:none` grant; stage 25 `5afbafaefb43be9a9b6b5a7d32a2cfa8ce72d368` actual recorded-only DOM path via shared cache; stage 29 `26d0a6746b659433555444fdc97c59d139949935` real native narrow rail precisely separates Mid/Spread and full price hover; no live quote | Production authenticated Market bridge, provider permission/cost, live orderflow/Footprint/Market UI |
| Realized liquidation profile | Lab | Stage 26 `ae940ea0e49dca9165c676bf539b6b72ce7efc75`: original worker untagged rows withheld; exact disposable source-composed worker with newer profile window verified; shared rendering and revoke | Real production worker compatibility/merge, live derivative feed, complete Chart parity |
| Crosshair/time navigation and replay | Lab/partial | Stage 27 `0f631f09ffedc21fc4b9ed15d0b51ddedfccf5b0` two genuine stopped recorded scenes, one pointer move/leave, one repaint and peer pixels 875→0, shared dispatch; stage 28 `db5bd7d00e9c9e53f329c316dad45341800d226e` actual ordinary replay frames, stopped recording, split metadata withheld until coherent, 160→61→160 | Two concurrent live observer windows, replay command ownership, multi-scene native production wiring; no fake live scope |
| Installed Community status | Native/partial | Stage 31 `7867fcce212220a4dc97da41d495408103e3c539`: real failed module + unreadable manifest separate from definitions, Home attention filter/details, failed or stale launch disabled, real PID omitted on disconnect | Module enable/disable/reload/install/update/deletion, source discovery, permissions, pinning, full Community |
| Declared panels & capabilities | Native/partial | Stage 32 `f6d82b2d6ca20083255fdaeec451e2e4a087cb58`: exact current definition, static actions/panels/effect/callers/task only. Real Host requests chart/echo/chart, 18/18 actions, wrong boot/digest denied by Rust tests, actual disconnect hides metadata | Actions cannot be invoked here; runtime logs intentionally deferred (arbitrary output may contain private data despite redaction), examples/schema/runtime payloads excluded |
| Save diagnostic (`WorkspaceFrame`) | Native/partial | Stage 33 `afe72dc4e8ef63eeeba1cceeef9177e6bb4f13cf`: real read-only UI on same presented window, retire own Chart observer, explicitly confirm; Host complete saved inventory and real module owner; ops prepare1/read2/prepare3/read4, no write authorization; ordinary revocation retires result; hidden unsaved rejected before module operation; raw rows/snapshot unchanged | **Not Save, prepareSave/settle, flush/onSaved, write lease, or replay of opaque saved data.** One saved Chart panel and one chart only. |
| Atomic save/recovery | Lab | Stages 12–18 isolated actual journal/worker/store fault injection, durable same-db receipt and Host snapshot checkpoint, genuine kill/restart and quarantine; stage 19 `ba77a183fc187179024d22214ec6667a68e7efe1` read-only Rust capture and independent ack/expiry/reconnect | Production all-writer admission, actual mounted editor flush and durable terminal recovery/release, rollback of both stores without overwriting newer ordinary work; no native existing-save activation |
| Close/exit and notifications | Missing/partial | Local close disposes native presentation and observer, leaves actual Host workspace open; actual preview launcher owns only its own children. Original Electron close/exit flow retained | Actual `WorkspaceCloseFlow.tsx` unsaved/activity/delete-preview confirmation, prepareLeave, derived-save, live flush, Host close/stop, desktop exit/tray/notification/settings sync |
| Other module bodies (Market, Quant, Agent, Developer) | Missing | Manifest-based placeholders/status only; no duplicate business implementation | Each module requires separate native UI/adapter, exact original module contracts and own lifecycle. Trade is not an existing sixth official business module. |
| Distribution/native bootstrap | Partial/lab | Stage 30 `64f2365d73bd719a088b13ea794364e5f3cd157a`: actual Linux source launcher, occupied port no foreign connection, timeout, exact Origin/session, genuine window close, Host SIGKILL, invalid display, own process/profile removal; cold rebuild binary hash identical after reset | Linux production package/locked Python runtime, macOS Apple Silicon CPython3.13 genuine GUI and installer, Windows GUI/installer, updates/mutex/OS permissions/real crash recovery. No paid CI or user Mac changes. |

## Ownership and integration boundary

**Chart owns:** canonical data reduction/bar projection, visual selection,
indicators, Pine plots/drawings, price formatting/DOM/footprint/heatmap/profile,
replay reduction, crosshair/navigation, chart alert behavior and Chart widget
painting. These must be implemented once in the independent shared Rust Chart
crate, not copied into Shell. The actual Shell `chart_canvas.rs` uses the pinned
`ChartScene`/`FeedBatch` public layer, owns only local transport/observer generation,
verified UI binding, and delegates scene sync/render. Shared egui-charts identity
must remain unique. No fallback reducer, duplicate painter or chart-specific
algorithm tests should be introduced in Shell.

**Shell owns:** native Home/workspaces/Community, Dock/outer windows,
Host origin/session/transport authentication, exact catalog/participant/snapshot
identity, mount lifecycle, local layout and outer save/close confirmation,
packaging of the application/Host. Shell must consume Chart's public lifecycle
and renderer APIs; it does not own Chart storage semantics or expose a general
Market/Chart write path. The Python Host and original module contracts stay
authoritative. No parallel database or synthesized workspace content.

**Exact source-overlap review.** Independent comparison to common baseline
`4f0ef745dbf40682c6007dbd9a4f99c35f49404f` at Chart stage 38
`22286317dd2c6fd3155a12ffbdc0a4dabcaa14d8` (38 commits ahead, 150 changed files)
and Shell implementation stage 33 `afe72dc4e8ef63eeeba1cceeef9177e6bb4f13cf`
(34 commits ahead, 72 changed files) found **one common changed path**:
`modules/chart/backend/wire.py`. The actual common-baseline diffs were
disjoint hunks: Chart adds the generic indicator `profileWindow` extra key
and `IndicatorItem` field (original lines 40/726); Shell adds
`NativeSavedChart`/`NativeSaveCheck` models and the
`/charts/native-save-check` route (original lines 146/580). This is not
duplicated implementation. Preserve Chart's profile window and Shell's
native-save check independently; integration must combine and test both
hunks against the original Host/worker contract, never overwrite the entire
shared wire file with either branch's version. The documented counts describe
those implementation heads, not these subsequent docs-only commits.

**Current integration lag is intentional.** Compare original pinned revision
and newer standalone Chart, select an exact qualified target, verify one
resolved egui-charts package and only shared public API usage, then validate
actual Shell observer revocation/reconnect, embedded rendering and recorded-only
scope on unchanged disposable Host snapshot/module rows. Where newer standalone
backend protocol differs, report exact incompatibility, preserve original live
Host route/auth contract and avoid a production source composition. Chart's
standalone algorithm benchmarks and tests belong to Chart and need not be
duplicated in Shell. No production Market/live provider or alert mutation until
real authorized integration is separately proved.

## Why a production existing-workspace Save remains blocked

Reference the original Electron code: `web/src/shell/WorkspaceFrame.tsx`
explicitly awaits each mounted panel's `prepareSave`, `composeWorkspace`
(`workspacePersistence.ts`) reads live state with exact layout, and
`writeSaved` uses expected snapshot revision. Only after the Host snapshot
receipt does `kernel.workspace.saved` call participating module persistence;
if any fails, `rollbackSaved` restores/deletes the unfinished snapshot.
`workspaceFrameState.ts` debounces presentation and has a real flush;
`WorkspaceCloseFlow.tsx` independently handles unsaved work, activities,
deletion preview and exit/close. The Chart module itself settles/captures
chart revisions and may adopt/delete unreferenced charts as part of
its actual `onSaved`. Sending a stale captured snapshot to original
`workspace.save` could silently lose module changes or overwrite ordinary work.

The native Stage 33 check uses the exact original
`host/server.py` native-save-check, window-owner and read-only Chart module
owner, with `host/native_save.py` deriving the complete saved inventory and
worker/Host fences. Actual UI pauses its own observer and confirms **read**
only, and `save_lifecycle.rs` captures/acknowledges two actual reads. It
never calls an editor `prepareSave`, flushes new local data, runs `onSaved`,
adopts chart state, creates a writer reservation, changes a snapshot, closes
a Host workspace, or returns a write token. Passing this diagnostic is not
an authorization to save, and it can expire immediately on ordinary work.

Stages 12–18 lab results do not prove production atomicity: independently
persisted SQLite Chart data and Host snapshot file need transaction identity,
fencing accepted by all mutation participants, durable decision/receipt,
exact revision checks and crash recovery/compensation. Lab-only startup
quarantine protects ambiguous interrupted operations, but ordinary Electron
writes must retain priority and must never be overwritten by stale recovery.
No automatic production terminal release or recovery is authorized by these
experiments.

## Next safe milestones (priority order)

1. **Real editor participant interface and single-Chart transaction:** coordinate
   the Chart-owned native editor with Shell's exact presented-window scope,
   module boot/PID/digest, expected workspace/snapshot/chart revisions and
   separate writer lease. Explicit user confirmation only. Introduce only when
   actual editor prepare/settle/capture/onSaved acknowledgments and no hidden
   participants are verified. Do not treat read-only diagnostics, observer leases
   or captured saved images as writer authority.
2. **Atomic dual-store persistence and recovery:** prove original Host snapshot
   and actual worker receipt/write admission from all paths, cross-store durable
   intent/commit decision, exact CAS, rollback/compensation preserving newer
   ordinary operations, crash injection before/after prepare/DB commit/snapshot
   replace/decision/publication/onSaved, worker/Host restart and idempotent
   recovery/terminal release. Keep production overwrite disabled until the
   whole transaction is demonstrated in an explicitly disposable synthetic scope.
   Extend to multi-chart/multi-panel/module only after all exact participants
   can independently acknowledge a real flush.
3. **Native close/exit and Dock parity:** actual unsaved/change tracking,
   prepareLeave/flush/onSaved and activity awareness via original contracts;
   explicit save/discard/cancel without accidentally closing another window
   or stopping its tasks. Native layout ownership, popout/floating/OS window
   semantics and multiple observers require explicit real lifecycle support.
4. **Exact shared Chart pin integration:** choose the then-qualified independent
   Chart commit (not an implicit moving branch), API-only integration, real
   original Host/worker compatibility and read-only scope/reconnect/revocation
   evidence. Stage 24/25 recorded-only fixture is not production Market auth.
   If narrow secure session grants to live data are not actually supported,
   document the blocker; never copy desktop tokens or forge Origins.
5. **Other module UI adapters and packaging:** keep the original dependency and
   module protocols; Market, Quant, Agent and Developer are separate module
   migrations, with no Chart or Shell core duplication. Native process
   bootstrap/updates/configuration and signed/locked macOS/Windows artifacts
   follow core lifecycle acceptance, with actual Apple Silicon CPython3.13,
   Windows and Linux GUI verification. No user computer changes or runner cost
   without explicit approval.

## Verification status and reproducible recipes

Stage 33 actual acceptance: **17/17 routine optimized Rust**, fmt/default
locked Release, **84/84 original Python safety tests**, actual native GUI
on Linux Xvfb with genuine original Host/official Chart and synthetic Market.
The operation trace is exactly `prepare 1, commit/read 2, prepare 3,
commit/read 4`. Both reads were explicitly confirmed in the genuine UI on
the same original presentation generation; ordinary reader revoked that
result; a hidden unsaved second chart was refused before any module operation.
Saved snapshot bytes, exact persisted/live Chart rows, opaque saved state and
open Host workspace were unchanged across each diagnostic. No native writer
was authorized. The two described earlier fixture changes (ordinary reader
and creating hidden unsaved fixture Chart) are deliberate disposable setup,
not native write operations.

Routine optimized gate (repository root, dependency cache already available):
```sh
cargo fmt --manifest-path crates/talyx_native_shell/Cargo.toml --check
cargo test --release --locked --offline --manifest-path crates/talyx_native_shell/Cargo.toml
cargo build --release --locked --offline --manifest-path crates/talyx_native_shell/Cargo.toml
PYTHONPATH="$PWD/sdk:$PWD" PYTHONDONTWRITEBYTECODE=1 TALYX_NO_AUTO_LAUNCH=1 \
  python -m pytest -q tests/unit/test_native_{save_fence,journal,save_manifest,transaction,chart_preview_lease,module_fence}.py
```

The following integration tests run original Host/module processes or actual
native UI; use a private disposable Linux Xvfb display, Python **fixture**
environment (Pillow/python-xlib/psutil/websockets, OCR tesseract as applicable,
and original Host/worker dependencies), and unique new output directories.
Do not run on a real user desktop/profile. The actual native default binary
is `crates/talyx_native_shell/target/release/talyx-native-shell`.

| Fixture | Verified at source acceptance | Purpose / result |
|---|---|---|
| `tests/live_native_preview_launcher.py`, `TALYX_NATIVE_DISPOSABLE_LAUNCHER=yes` | Stage 30, reran Stage 31 PASS | Real startup, occupied port, timeout, Origin/session, normal quit, Host kill, failed display; owned process/profile cleanup. |
| `tests/live_native_module_attention.py`, `TALYX_NATIVE_DISPOSABLE_ATTENTION=yes` | Stage 31, reran Stage 32 PASS | Actual original failed Chart, unreadable third-party fixture, healthy Echo PID, stale disconnect, real native attention/filter/details. |
| `tests/live_native_capabilities.py`, `TALYX_NATIVE_DISPOSABLE_CAPABILITIES=yes` | Stage 32 PASS | Actual exact original definition requests, 18 Chart/18 Echo actions, unreadable disabled, stale state hidden, no invocation. |
| `tests/live_native_ui_save_preflight.py`, `TALYX_NATIVE_DISPOSABLE_UI_PREFLIGHT=yes` | Stage 33 PASS | Actual eframe explicit confirm, same native owner, exact real original worker read lifecycle, ordinary priority, hidden unsaved refusal, raw unchanged. |
| `tests/live_native_save_lifecycle.py` | Stage 19 PASS | Actual previous Rust library-only prepare/cancel/capture/ack expiry, ordinary newer save and external observer revocation, hidden row refusal. |
| `tests/live_native_worker_receipt.py`, `live_native_durability.py`, `live_native_startup_fence.py`, `live_native_same_db_receipt.py` | Stages 12–18 isolated PASS | Actual lab durability/identity receipts, worker/Host kill/restart and quarantine, not production transaction admission. |
| `tests/live_native_recorded_dom.py`; optional `TALYX_RECORDED_DOM_PRECISION_CHECK=yes` | Stages 25, 29 PASS | Feature-gated actual isolated original Market recorded-only history, shared DOM, revocation and high-precision rail. |
| `tests/live_native_layout_link.py`, `tests/live_native_replay_recording.py` | Stages 27, 28 and 29 integration regression PASS | Feature-gated stopped actual recordings, two scenes in immutable fixture; pointer peer repaint/clear, replay coherence; no production additional observer or replay writes. |

Example actual stage 33 GUI regression:

```sh
PYTHONPATH="$PWD/sdk:$PWD" PYTHONDONTWRITEBYTECODE=1 TALYX_NO_AUTO_LAUNCH=1 \
TALYX_NATIVE_DISPOSABLE_UI_PREFLIGHT=yes \
TALYX_NATIVE_GUI_BINARY="$PWD/crates/talyx_native_shell/target/release/talyx-native-shell" \
  python crates/talyx_native_shell/tests/live_native_ui_save_preflight.py output/new-preflight-proof
```

The earlier stages' test descriptions and individual commands remain in
[README.md](README.md). The listed earlier fixture passes are historical
acceptance evidence at indicated commits, not a claim that every ignored
integration case has been rerun at stage 33. The regular tests intentionally
ignore fixture-only Rust runners unless their matching actual disposable
Host orchestrator invokes them.

**Still missing:** production live Market authorization, complete native
editor/multi-module save and crash recovery, actual original close/stop/exit
semantics, full Chart and other-module parity, supported platform packages
and cross-platform GUI/installer acceptance. No whole-application parity,
benchmark claim, published installer, real user workspace test or production
order/trade test is implied.

### Review artifacts (actual Linux native screenshots, isolated fixtures)

The corresponding proof records and screenshots were saved for the owner in
ChatGPT Library. They contain only synthetic disposable workspace/Market
fixtures, not user data.

| Stage | Actual evidence files |
|---|---|
| 30 | `TalyxShell-Stage30-DeveloperPreview.png`, `TalyxShell-Stage30-Launcher-proof.json` |
| 31 | `TalyxShell-Stage31-Home-attention.png`, `TalyxShell-Stage31-module-attention.png`, `TalyxShell-Stage31-unreadable-detail.png`, `TalyxShell-Stage31-ready-detail.png`, `TalyxShell-Stage31-stale-detail.png`, `TalyxShell-Stage31-Attention-proof.json` |
| 32 | `TalyxShell-Stage32-Chart-capabilities.png`, `TalyxShell-Stage32-Echo-capabilities.png`, `TalyxShell-Stage32-unreadable-denied.png`, `TalyxShell-Stage32-capabilities-stale.png`, `TalyxShell-Stage32-Capabilities-proof.json` |
| 33 | `TalyxShell-Stage33-confirm-read-only.png`, `TalyxShell-Stage33-verified-read-only.png`, `TalyxShell-Stage33-ordinary-revoked.png`, `TalyxShell-Stage33-hidden-unsaved-refused.png`, `TalyxShell-Stage33-SavePreflight-proof.json` |
