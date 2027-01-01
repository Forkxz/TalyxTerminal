# TALYX Native Shell (Rust / egui)

This branch is the independent native **main UI** migration of TALYX 0.4.11, based on `4f0ef745`. It keeps the existing Electron execution path and installers intact, and consumes an exact pinned shared native Chart crate instead of duplicating Chart implementation.

**First-round handoff:** see [HANDOFF.md](HANDOFF.md) for the current parity/acceptance matrix, verified commit and dependency pin, recommended disposable Linux developer preview, production save/transaction and platform gaps, and prioritized next integration milestones. The stage-by-stage notes below are historical implementation/acceptance records.

## Run

For the safest connected preview on Linux, use the explicit disposable launcher
described in [HANDOFF.md](HANDOFF.md#try-the-native-shell-safely). It starts
only its own fresh original Host, no business workers or existing user profile.
The older manual connected commands below are for an explicitly **disposable**
development fixture only, not a production user data root.

Requires Rust 1.95+, and a native desktop with supported OpenGL and windowing libraries. Linux additionally needs X11 or Wayland and the system graphics stack. From the repository root:

```sh
cargo run --locked --manifest-path crates/talyx_native_shell/Cargo.toml
```

This opens the native shell offline, without made-up workspace or module data. To use the real Host workspace catalog and explicit workspace actions, start TALYX Host through the existing development workflow (see [development.md](../../docs/development.md)). A disposable test Host can instead run with its own data directory:

```sh
python -m scripts.dev_host --data-dir output/native-shell-test --port 8011 --ui-url http://127.0.0.1:5174/
cargo run --locked --manifest-path crates/talyx_native_shell/Cargo.toml -- \
  --host ws://127.0.0.1:8011/ws/bridge --origin http://127.0.0.1:5174/
```

The Origin must match the Host's configured UI origin (use the actual current Host configuration). The default origin is `http://127.0.0.1:5173/`. Native desktop rendering does not need the Vite server or Electron.

For a headless read-only connectivity and protocol test:

```sh
cargo run --locked --manifest-path crates/talyx_native_shell/Cargo.toml -- \
  --check-host --host ws://127.0.0.1:8011/ws/bridge --origin http://127.0.0.1:5174/
```

The headless client prints only catalog counts and validates the first saved layout version/panel count.

## Migrated in this milestone

* Native eframe/egui window and navigation (Home, Workspaces, Community, native workspace tabs), using the original TALYX mark.
* Home layout based on `web/src/shell/HomeWindow.tsx` and `HomeScreen.css`: local clock/date/UTC offset, six city clocks using IANA timezone/DST rules, responsive workspace and Community cards, an amber mineral-style static native mesh background.
* Dark obsidian and light alabaster palettes mapped from original TALYX UI tokens. No DOM, Chromium, React or WebGL.
* Real saved workspace records, revision metadata, summary tiles and module manifests/runtime state from the original Host. Saved layout v6 panel IDs are validated before the native preview opens; opaque module state is not rewritten.
* Workspaces search, recent card, relative save times, installed-module catalog search, native workspace tabs, add/remove module placeholders, theme switch, manifest-based native line icons.
* Explicit **Open workspace** opens the existing saved record on Host with `show=false` (an already-open workspace and its unsaved state are left alone), then opens a native read-only layout preview. Native tab closing does not close the Host workspace or stop its activities.
* Native scratch workspaces have unique UUIDs, tabbed, equal-column and equal-row arrangements, active-panel selection and local renaming. **Save new layout** creates a new Host workspace and stores its v6 layout with valid module launcher placeholders; duplicate names are rejected, prior saved records are never overwritten and repeated saves reconcile against the same UUID. A failed save may leave an open scratch record; it is never automatically deleted.
* **Rename** changes only the saved metadata through Host's revision-guarded rename capability, then re-reads the saved record. Concurrent changes are rejected rather than silently overwriting. All writes require an explicit UI action, and both save and rename show a named dialog before submission. Existing saved module state is not edited.
* A Rust WebSocket adapter uses the same window handshake protocol as `web/src/kernel/bridge.ts` and the existing `platform.workspace.list`, `platform.modules.definitions`, `platform.workspace.list_open`, and `platform.workspace.load` capabilities, plus `platform.workspace.open`, `platform.workspace.save` (only first save of native scratch) and `platform.workspace.rename` (with revision guard). The optional CLI check remains read-only. Network reads run off the UI thread and use bounded TCP I/O timeouts. Only direct loopback endpoints and local origins are accepted, and no credentials or desktop tokens are copied.

## Boundaries

This is a working shell migration milestone, **not a full terminal replacement**. The native layout supports recursive weighted Dockview-compatible groups, tab drag/stack/split and divider resize for scratch layouts, and supported saved grid previews. The first native Chart adapter provides explicit read-only backend inventory and an embedded, interactive native canvas for saved charts. All other module bodies remain labeled placeholders, and the writable Chart editor is still separate. Community discovery/download/install, remaining Dockview parity (tab reorder, floating/popouts), mounted module state flush and saved-layout resave, Host workspace close/stop, native window action registration, settings sync, tray/installer and update workflow are not ported. Existing saved layouts are preview-only except explicit revision-guarded renames. Scratch previews are session-only until explicitly saved as a new layout. The app never writes existing module data or closes a Host workspace automatically. The original Electron execution path remains the supported full terminal in the meantime.

HomeStone's original animated WebGL shader and exact Inter/JetBrains Mono fonts are not yet ported; the native mesh and default egui fonts preserve the dark/light palette and proportions without browser rendering. Additional native OS/window packaging and visual parity should be validated on macOS/Windows/Linux.

## Verification

```sh
cargo fmt --manifest-path crates/talyx_native_shell/Cargo.toml --all -- --check
cargo test --locked --manifest-path crates/talyx_native_shell/Cargo.toml
cargo build --locked --manifest-path crates/talyx_native_shell/Cargo.toml
```

The routine Rust tests cover binary Host framing, a loopback WebSocket server with a real-shaped saved record and origin, endpoint allowlisting, native workspace model validation/readonly behavior, normalized tile mapping, layout-v6 nested serialization, registry generation fencing, actual egui pointer drag/resize, and headless egui Home rendering at 1180×760 and 540×530. The optional real Host smoke script uses a temporary data directory and in-memory secrets with all module processes disabled. It seeds one disposable saved workspace and invokes the built native executable:

```sh
# Use the project's Python environment and set PYTHONPATH to the repository root and sdk/.
PYTHONPATH="$PWD:$PWD/sdk" python crates/talyx_native_shell/tests/live_host_smoke.py
# Also test real open/save/rename, stale revision and duplicate-name rejection, inside the disposable Host only:
PYTHONPATH="$PWD:$PWD/sdk" python crates/talyx_native_shell/tests/live_host_smoke.py --mutations
```

## Next migration steps

1. Integrate the independent Chart editor write controls and actual module-specific flush/persistence/session lifecycle before any existing layout save; the shared pinned read-only canvas is already integrated.
2. Finish tab reorder/outer-edge drops and floating/popout support; extend the new observer-only Host lease into an independently verified editor transaction before existing saved-layout edit/save with exact state round-trip, compare-and-swap revision and rollback invariants.
3. Restore shared settings and remaining workspace lifecycle (close/stop), community actions, status notifications, session reconnect/events and close confirmation semantics with Host contracts.
4. Replace Electron process bootstrap and add native installers only after parity testing.

The Host and existing platform contracts remain the source of truth; do not build a second competing workspace database.

### Actual offscreen screenshot capture (Linux Mesa)

When a desktop display is unavailable, capture the **same native egui Home and Workspaces paint output** with the Linux EGL surfaceless renderer. This uses Mesa software OpenGL, not browser screenshots or simulated UI drawings. The renderer consumes the actual application's tessellated egui shapes and texture updates, and reads the final RGBA framebuffer into PNG.

```sh
LIBGL_ALWAYS_SOFTWARE=1 cargo run --locked \
  --manifest-path crates/talyx_native_shell/Cargo.toml --example capture_shell -- output/native-shell-shots
```

Optional live read-only Host URL and origin can be supplied as the second and third example arguments. Output files are `talyx-native-home.png` and `talyx-native-workspaces.png`. The preview uses an actual simulated pointer click on the Workspaces navigation item between captures. The screenshots exclude any OS window frame and require a Linux Mesa EGL installation. Use a disposable Host when capturing test data; do not share private workspace names without permission.

### Native docking (stage 3)

Scratch workspaces now maintain a weighted recursive grid of tab groups. Drag a
tab onto the middle/header of another group to stack it, or to the left/right/
top/bottom edge to create a split. Drag the dividers to adjust relative widths
or heights; presets reset the arrangement. The v6 Dockview serializer validates
that every panel occurs exactly once and all groups and sizes are valid before
sending a first-save request. Reopening a compatible saved layout renders its
actual nested groups, rather than flattening the layout summary.

Existing snapshots remain read-only apart from revision-guarded rename. The
native shell does not yet implement live module mount/flush/persist lifecycle;
therefore it must not overwrite an existing saved workspace, even one with a
compatible grid. A future safe overwrite must flush every mounted module,
preserve opaque module state, reject other open/unsaved windows, compare
expected revisions and verify round-trip state (with guarded rollback on
module persistence failure). Unsupported floating/popout or malformed grids
use a clearly marked immutable summary fallback rather than silently losing
panels. This change never rewrites opaque panel state.

### Native module registry and live inspection (stage 4)

The new registry resolves saved panel types from their opaque snapshot state and
the exact official module manifest. It binds only statically compiled adapters
and fences their asynchronous results by workspace, panel, mount generation and
request generation. Closing a preview, switching tabs or refreshing the catalog
disposes those local mounts. It does **not** evaluate JavaScript frontends, claim
a Host window session, start/stop any module, or change workspace/module state.

The first adapter, `chart.main`, displays the actual current chart inventory
over the existing public `chart.read_chart` action. Select **Inspect Chart
workspace** in a saved/open Chart panel. The shell verifies the saved revision,
open workspace identity, official module declaration, non-task read-only effect,
process ID and digest before and after the call. The bridge is real user-origin,
workspace-scoped, loopback-only. It reconnects and retries at most once only for
read transport errors; a Host restart or module generation change requires
revalidation. A separate window or unsaved changes are labeled explicitly.
This is not the Chart editor or the full Chart UI port; no private route is
called and no module instance is falsely registered as a live window.

Panel state is retained as uninterpreted JSON in memory, excluded from the
shell's serialization, and compared against the requested state on first-save
verification. Existing layouts remain intentionally immutable except for
revision-guarded rename. The Chart module's own web `onSaved` adopts/restores
chart IDs and can delete unreferenced backend charts, so blindly replaying saved
panel JSON is unsafe. Before enabling overwrite, implement a real native editor
adapter with `prepareSave`, coherent state capture, module persistence,
compare-and-swap revision and guarded rollback, plus an atomic other-window
lease, and verify all against a disposable real Host.

Optional live integration test: activate a Python environment with the project
dependencies, and from the repository root run
`PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_module_smoke.py`.
The test starts actual official Chart with deterministic Market fixture and
actual Echo fixture subprocesses, uses a temporary profile and a real second
window, seeds a local synthetic chart, verifies read-only native lifecycle,
WebSocket reconnect, Echo process restart and exact unchanged saved snapshot.

For a genuine offscreen screenshot of the read-only adapter (Linux Mesa EGL, isolated fixture only): build the example with `cargo build --locked --manifest-path crates/talyx_native_shell/Cargo.toml --example capture_shell`, then append `--capture output/native-module-screenshots` to the integration test command above. The image displays synthetic fixture data, never a user workspace.


### Embedded native Chart canvas (stage 5)

The shell crate now directly depends on the separately maintained public
`talyx-chart-native` Rust library pinned at
`Forkxz/TalyxTerminal@5d215e208be869f77c9eb8cf55b8774978434e76` and the
same immutable `egui-charts@125bae96e92a5720a72c5bd3d6ee35f0c781bd62`.
Cargo.lock includes both exact git sources. No Chart branch merge, copied
renderer implementation, Electron tab or webview is needed.

Open a saved workspace with a declared `chart.main` panel, choose **Inspect
Chart workspace** and **Open native canvas** for a saved chart. The actual
private Chart WebSocket stream is authenticated by the shell's fresh, real
loopback Host bridge session, kept alive for the stream lifetime. The pinned
library decodes wire frames, reduces canonical closed/forming bars and renders
the same native candlesticks, supported backend indicator/line/fill/comparison
series and stored drawings. Pan/zoom, latest and chart-style selections are
local-only. The original Chart backend supplies all price/indicator values; no
network quote provider is invoked by the shell itself. The shell sends no
chart mutations, view-range, replay, drawing, history or persistence controls,
does not register a fake window and never places orders.

**Stage 5 historical safety boundary (superseded by stage 6 below):** the original Chart stream creates a real
backend ChartFlow and selects the most recently opened flow for runtime
commands. To avoid disrupting another window's flow, the native shell requires
a saved chart in the exact current saved/open workspace, an unchanged Host
boot identity and official Chart PID/digest, no registered other window or
unsaved presentation. It refuses the canvas when a conflicting window is
already visible, re-verifies every two seconds and closes/clears the canvas
if a competing window appears. This is a best-effort observational guard, **not
an atomic exclusive Host lease**; do not use it as a concurrency guarantee.
Closing/unmounting the native panel disposes its stream and session; transport
loss triggers at most two reconnect attempts, each with fresh Host session,
full scope/generation verification and replacement bars. Errors clear the
visible feed. No previous workspace/Chart state is rewritten. Existing layout
overwrite stays blocked until an actual editor adapter, atomic Host lease,
flush/save/persist and revision-CAS rollback are proven.

The Python test starts the existing real Host and official Chart process, but
copies a deterministic synthetic Market fixture into a temporary data directory; it seeds SMA20, RSI14 reference/fill outputs and one saved price-level drawing;
no live quote, broker, real workspace or external credential is used. It verifies
fresh session/replacement after forced bridge loss, active provider subscription
and teardown, another genuine window's appearance stopping the native canvas,
zero stale bars and exact unchanged chart/snapshot revision/state.

```sh
cargo test --locked --manifest-path crates/talyx_native_shell/Cargo.toml
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_chart_canvas_smoke.py
```

For the actual Linux Mesa EGL fixture screenshot, build the existing capture
example then append `--capture output/native-chart-shell` to the live test.
On stock Linux, the original PyneCore worker requires the patched TALYX
runner-context Python sources from the repository's hash-verified 8talyx wheel;
do not install Windows/macOS binary extensions into Linux. Use an isolated
test environment as documented by the Chart project. The synthetic OHLC native
stream test does not require external data.


### Host-enforced observer lease and distinct Chart flow (stage 6)

The native shell now requires the Host/backend **from this shell branch**.
The pinned Chart decoder/reducer and renderer are unchanged. It authenticates
with its own real loopback bridge session, then uses only the new dedicated
`/m/chart/streams/native-preview/{chartId}` WebSocket. No fallback to the
ordinary `/streams/chart/{chartId}` stream is permitted when a previous Host
does not implement the preview route.

The Host atomically admits one native observer per exact open saved workspace:
the saved revision is read under the existing workspace snapshot lock; after
that read and without another await before reservation it checks the session,
Host boot identity, exact official ready Chart endpoint/PID/digest, snapshot ID
and revision, no registered window, no unsaved pending presentation, and no
ordinary Chart stream already admitted (including a window still mounting
before `workspace.shown`). A revoked generation can never release a replacement
lease. The lease is in-memory, identity-bound, not persisted or exposed as
a fake window.

Ordinary Electron and existing Chart-stream connections still use their
original route and receive priority immediately, without waiting for or being
blocked by an observer. The native observer's lease is revoked on ordinary
Chart stream admission, genuine window registration, changed presentation,
save/rename/rollback/close/delete, bridge disconnect or Chart process identity
loss. The Host watches revocation while the upstream opens and while it streams,
rejects native client application messages, and drops the observer connection.
The backend has a separate preview-flow map: it never participates in
`ChartApp.flow()`, the latest-panel navigation/ack selection, peer chart
runtime controls, or window-scoped replay/backfill. This separation protects
the ordinary flow even during asynchronous observer teardown. The backend
additionally requires the selected chart to belong to that workspace and remain
saved throughout the observer stream; unsaved chart versions stop it. The Rust preflight/poll remains defense-in-depth; it never claims a
workspace window or retries mutations.

**Scope:** this is an atomic *read-only observer admission/revocation lease*,
not a full editor transaction, user-bridge security sandbox or exclusive
workspace write lock. Existing Electron workspace saves/rollbacks remain
unchanged; they revoke the read-only observer. Native chart edits, existing
workspace overwrite, module `prepareSave`/flush, `onSaved` persistence and
failure rollback are intentionally not enabled. A future editor must acquire
a specifically designed write lease, implement module-specific live state and
persistence, and verify actual CAS/rollback and opaque state end-to-end.

Verification with a disposable original Host and official Chart process plus
deterministic Market fixture:

```sh
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_chart_lease.py
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_chart_canvas_smoke.py
PYTHONPATH="$PWD/sdk:$PWD" python -m pytest tests/unit/test_native_chart_preview_lease.py
```

The first test races two real bridge sessions (one accepted), denies stale
snapshot/wrong workspace/boot/PID/digest/session and duplicate parameters,
proves read-only preview cannot receive original navigation, confirms ordinary
Chart stream gets successful navigation/ack before `workspace.shown`, blocks
incoming observer application messages, and checks immediate revocation at
window/rename/CAS save/rollback/bridge/module restart/workspace close, preserving
the opaque fixture workspace state. The second exercises the actual Rust
canvas with genuine stream reconnection and synthetic SMA/RSI/line/fill data.
No production data, broker, or external feed is accessed.

### Native editor save preparation (stage 7, diagnostics only)

The existing Electron prepareSave settles pending panel commits; its
onSaved hook then adopts any copied chart IDs and calls /charts/save,
which can delete saved charts absent from the captured panel revisions. A
native shell must not replay an opaque snapshot into that hook.

There is now a distinct, read-only POST /api/platform/native-save-check
Host diagnostic and a Rust Endpoint::check_native_save client, **not** a
writer lease or a native save action. It derives the entire Chart revision
manifest from the actual Host's v6 snapshot and original Electron
RegisteredPanelHost.captureState envelope (Chart main panel, inner state
version 1). Missing/extra/ambiguous revisions, unsupported or unmounted
panels, duplicate ownership, other modules, wrong dock inventory and
unsafe revision numbers are refused. Existing unknown JSON fields are not
normalized, reserialized or replaced. Copied charts requiring adoption are
refused by the complete-inventory check. The request only supplies expected
workspace/snapshot/revision/boot/PID/digest; the Host never trusts client
chart IDs or a replacement layout.

The check uses a real independent local bridge session and the existing
Host snapshot lock while reading the saved revision and querying the
exact enabled official Chart worker (bounded to three seconds). It rejects
an active ordinary window, unsaved presentation, ordinary Chart stream, or
native observer; it checks session/window/module identity again after the
worker replies. Chart's own /charts/native-save-check is a synchronous
read of the full persisted chart ID inventory and exact current **and
saved** revisions/documents, also checking any already-loaded entries.
It never adopts, deletes, writes, changes revisions or runs Electron's
onSaved. An unsaved hidden chart, missing chart, stale revision, or newer
undo revision even with equal contents is a conflict. The ordinary
Electron save and observer paths are unchanged.

The result is explicitly writeAuthorized: false, without a commit token.
The Rust client rejects unexpected identity, write authorization, duplicate
or unsorted chart entries, and any unrecognized receipt fields; it sends
its session only to the already-validated loopback Host, never through
redirects or network proxies. This check is not mounted as a save command
in the UI. It can become stale immediately; Chart mutations are served by
a separate process and may interleave with or follow the diagnostic.
No owner window is registered, no native editor mutations or existing
workspace overwrites are enabled. A genuine editor transaction will
require a separate Host and Chart writer reservation, true owner lifecycle,
live flush, verified exact CAS and compensating rollback/recovery across
both stores. The observer lease must never be repurposed for this.

```sh
cargo test --locked --manifest-path crates/talyx_native_shell/Cargo.toml
PYTHONPATH="$PWD/sdk:$PWD" python -m pytest tests/unit/test_native_save_manifest.py
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_save_check.py
```

The last test launches the original isolated Host with the actual official
Chart worker and deterministic Market fixtures, exercises the real Rust
bridge/client, verifies wrong identity/snapshot rejection, ordinary
window/stream precedence, a concurrent original rename, exact original
save/rollback and preservation of opaque state, actual stale Chart revision
and extra unsaved chart refusal without deletion. All fixtures are
disposable and no production workspace, broker or live data is used.

### Independent native writer candidate reservation (stage 8)

The new /ws/native-writer-reservation lifetime channel is a separate
candidate reservation, not the read-only Chart observer lease. The Rust
client borrows its real bridge for the lifetime of the connection and only
exposes disposal. It performs the existing exact save diagnostic first,
then supplies the expected snapshot and module generation. Under the Host
snapshot lock, the Host independently derives the complete revision
manifest, installs one native candidate per idle workspace, connects to
the actual official Chart worker's dedicated private reservation socket,
and waits for that worker's independent admission. The worker verifies
the exact persisted/live chart inventory, then installs its own in-memory,
identity-bound reservation without an intervening await. Both must agree
before confirmation. The worker-only route is blocked in the generic
user module WebSocket proxy. Both connections refuse application mutation
messages, and the receipt says writeAuthorized: false; no commit token,
edit, owner window registration, or native save command is introduced.

Ordinary Electron and backend work retains priority: Host snapshot or
presentation/window changes revoke a candidate, and any ordinary Chart
Store.write conservatively revokes worker candidates before writing.
This deliberately over-invalidates across workspaces rather than risk
a missed mutation. The two reservations are exclusive among **native
candidates**, not an exclusive write lock against existing Electron
operations. Native observers and candidate admissions conflict. Dropping
either connection, bridge disconnect, worker restart or workspace/module
invalidation releases the candidate, with stale generation cleanup
unable to remove a replacement. Candidate state is never persisted.
Recovery here means fresh admission after socket/process loss, **not**
crash recovery of a partially completed transaction: no writer operation
has occurred. Future actual mutation paths must check an independently
verified current fence, use true window ownership and module flush, and
implement journal/compensation across the workspace file and Chart
database before existing saved layout overwrite or editing is enabled.

Verification (isolated original Host, official Chart worker and deterministic
Market fixture):

```sh
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_writer_reservation.py --rust
```

The test races actual bridge sessions, independently races the actual
worker connection, rejects direct generic user proxying and stale identity,
verifies bridge death, explicit disposal, mutation refusal, worker process
kill/restart with changed PID, and ordinary original rename and chart edit
revocation, retaining exact opaque snapshot state. The Rust integration
checks candidate lifetime and competing reservation refusal without exposing
any save path. No production workspace, broker or live data is used.

### Genuine native presentation lifecycle and fenced check (stage 9)

The actual eframe App::ui callback (not headless render or screenshot
code) starts and renews a native owner connection while an active saved
Chart-containing workspace is presented. Home/other-screen navigation,
changing the active workspace, minimized viewport, disposal or loss of
UI-frame liveness releases it. The independent owner worker holds its own
authentic loopback bridge and dedicated /ws/native-window-owner socket.
An explicit --open-snapshot ID startup option opens a saved workspace
using the same native UI lifecycle; --check-host remains headless and
never claims ownership.

This is native **presentation ownership**, not a fully mounted Chart
editing/module owner. One live generation is admitted per workspace
and per native bridge, under the existing snapshot lock, with exact
workspace/snapshot/revision, Host boot, ready official Chart process PID
and digest and actual bridge identity validation. The owner is a separate
registry from both observer and writer candidate and from Electron's
workspace.shown. Existing ordinary window/stream admission wins and
revokes native ownership; existing Electron navigation and module routing
are left unchanged (native presentation alone yields ui_required for
Chart navigation). Native observers remain independently read-only; a
separate native writer candidate and native presentation owner cannot
displace one another. The new registry is never persisted.

The only owner operation is a fenced read-only scope/liveness check:
it needs the exact connection generation and next integer sequence,
rechecks snapshot and live Host/module/session/window identity under the
workspace lock, and returns writeAuthorized: false. Wrong/replayed or
skipped sequences, wrong generations, unexpected fields and any proposed
write/save operation terminate the owner. No heartbeats for eight seconds
also releases a suspended owner. Bridge disconnect, normal close, native
process death or module restart revokes the generation, and identity-based
release cannot remove a replacement. The Rust worker does not silently
reclaim a revoked owner; a fresh active presentation obtains a new epoch.

This still does **not** register a native module panel as Electron, give
live Chart editing or navigation, prove native OS process authentication
beyond the existing actual authenticated local bridge, or authorize a
write. The scope check is not a cross-process transaction fence for
mutations; future operations must implement module-specific atomic fences,
real editor flush, onSaved and journal/compensation/recovery before
existing workspace overwrite or Chart editing is enabled. No existing
saved workspace or Chart state is rewritten by the owner.

```sh
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_window_owner.py --rust
```

The optional --gui path uses a disposable X11 display with python-xlib,
the actual compiled native executable (TALYX_NATIVE_GUI_BINARY), and real
XTEST input. It verifies real eframe frame heartbeats, click navigation
to Home releasing ownership, orderly WM_DELETE_WINDOW close, new process
epoch and SIGKILL release. The integration additionally races genuine
bridge sessions, checks replay/stale/unsupported operation refusal,
ordinary original Chart stream/navigation acknowledgement and
workspace.shown precedence, official worker process restart/PID change,
original snapshot rename and unchanged opaque data. No user workspace,
broker, live data or external credentials are involved.

### Independent read-only Chart integration checkpoint (stage 10)

The embedded Chart dependency is now pinned to exact independent Chart
commit 9a36520baf45b763d77f024918cc78c1d960b41a (tree
0f4cb3b920d08c5646d379767f8c2bb462f1d703), with Shell parent
ccc8654cc0a8d7083135c764f626fdc6b6c0d70c. Cargo.lock changes only the
Chart git revision; the egui-charts revision and other dependency
versions are unchanged. No Chart or Host writer/observer/owner behavior,
native edit or overwrite permission is changed by this checkpoint.

```sh
cargo test --locked --manifest-path crates/talyx_native_shell/Cargo.toml
cargo build --locked --manifest-path crates/talyx_native_shell/Cargo.toml --example capture_shell
cargo build --release --locked --manifest-path crates/talyx_native_shell/Cargo.toml
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_chart_pin_fixture.py PATH_TO_EXACT_CHART_CHECKOUT OUTPUT_DIR
```

The integration harness requires the exact referenced Chart checkout, reads
only its checked-in fixture script literals, and pre-seeds a fresh disposable
profile's local indicator folder. This avoids the Python 3.12 test image's
unrelated authoring API reliance on ntpath.isreserved; no production Python
code is patched. The actual Shell-branch Host and official Chart worker
calculate indicators from a copied deterministic Market fixture, with 160
closed synthetic bars per family. The script verifies actual worker metadata
on the real observer socket before capturing the actual embedded Shell
canvas with Linux Mesa/EGL, and verifies exact unchanged saved snapshot
and chart state after capture. It also exercises the actual native derivative
manager through a synthetic periodic perpetual liquidation feed (stacked
and mirrored) rather than generated Chart frames. Use --metadata-only for
worker verification without rendering, or --family for a particular family.
Mac and Windows were not exercised. No live quotes/broker or user workspace
is involved; screenshots are synthetic read-only integration evidence.

The returned families are gap-aware line/step/area variants, negative and
in-window positive offsets, percent/volume and tracking, same/mixed shifted
fills with dynamic colors/NA, circle/cross/step-diamond markers, and stacked/
mirrored liquidation columns. Positive future slots outside received provider
history remain explicitly pending (visible in the screenshot), not guessed
or full session-aware future projection. This is not a claim of full original
web pixel parity, runtime control/indicator editor or writer support.

### Native Chart module ownership and operation preflight (stage 11)

This checkpoint keeps the independently verified Chart pin 9a36520. The
new module-owner connection is separate from the native presentation,
read-only observer, and Host+Chart writer candidate. It is not mounted as
an editing UI. A real current native presentation generation and its actual
bridge session are required, then the Host validates exact workspace,
snapshot/revision, captured chart ID/revision, official ready Chart worker
PID/digest/endpoint and no competing ordinary stream, observer or writer
candidate. The Host owns a separate per-workspace module reservation and
connects to a private worker-only route. Generic user module WebSocket proxy
access to that worker-only route is forbidden.

The official Chart worker installs its own independent reservation,
checks exact persisted and live saved Chart revisions/documents, creates
a real dedicated ChartFlow, and consumes the exact document and first
nonempty provider bars replacement before reporting streamReady. This flow
does not enter Electron's latest panel map or the observer registry.
It continues consuming canonical flow output solely to verify liveness
and revision, and closes the provider subscription at disposal. A native
presentation, observer or candidate alone does not convey module-operation
authorization. Existing ordinary stream admission and Chart Store.write
invalidate this module generation before ordinary work; conservative global
write revocation is intentional. Ordinary navigation/ack routing remains
unchanged. A native operation does not register an Electron workspace window.

Every operation is strictly typed and fenced independently at Host and
worker, with exact module generation, monotonic sequence, one outstanding
intent, bounded unique operation ID history, exact chart revision and
action identity. The only phases are prepare, commit and cancel, limited
to read_chart and write_chart preflight. A prepared write remains
writeAuthorized:false; the commit is rejected at both Host and worker even
if confirmed. A prepared read can execute only with explicit confirmed:true;
the worker returns the actual read-only Chart document state, and Host
and Rust validate its exact scope, revision and corresponding receipt.
The Rust client exposes a typed read/prepare/cancel API and keeps the real
presentation borrowed for the module lifetime. There is no generic RPC,
write commit, module save or workspace overwrite. A failed local Rust
operation retires its generation; no automatic retry or replay. No UI
changes are included.

Per-operation Host checks hold the existing snapshot lock for exact
revision validation before and after forwarding; worker checks actual
reservation, persisted and live revision and stream identity before
handling the operation. Revocation/close invalidates all prepared intent.
Host and worker both independently reject stale, replayed, skipped,
mismatched, unconfirmed or unsupported actions. Bridge disconnect,
presentation navigation/close, snapshot change, ordinary stream/write,
worker restart and Host shutdown release the corresponding reservations.
This is a read-only operation fence, **not** a durable cross-database
transaction, actual editing lease or writer mutation fence. Existing
native editing/overwrite remains blocked until module-specific editor
lifecycle/flush, onSaved, atomic write fencing and journal/compensation
with restart fault injection are actually implemented and verified. Host
restart recovery here is only fresh generation admission after shutdown,
not recovery of a partially committed write.

```sh
cargo test --locked --manifest-path crates/talyx_native_shell/Cargo.toml
PYTHONPATH="$PWD/sdk:$PWD" python -m pytest tests/unit/test_native_module_fence.py
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_chart_module.py --rust
```

The real integration uses a fresh disposable profile, original Host, official
Chart process, deterministic Market, actual ChartFlow subscription, and the
Rust client. It checks independent Host and worker competition, worker-only
route refusal, exact saved chart scope, replay/identity/confirmation refusal,
actual read result, write prepare/cancel and refusal on both sides, ordinary
stream/navigation and original DB mutation precedence, worker PID restart,
ordinary close/reopen rollback of a test draft, actual Host shutdown with
a live module and fresh admission on a new boot with unchanged saved opaque
snapshot. No production profile, broker, user workspace or live data.

**Separate future platform acceptance:** Linux tests and actual Xvfb/Mesa
eframe GUI are not macOS or Windows acceptance. Schedule a separate,
authorized Apple Silicon macOS runner with CPython 3.13, locked Rust and
Host dependencies, original matching official Chart worker and a temporary
synthetic profile; run both locked crate tests, Host/observer/module
regressions and actual real GUI capture/close/reconnect. Do not touch the
user's Mac or pay for a runner without authorization. CI compilation alone
is not actual GUI acceptance. This platform checkpoint is not mixed with
the current writer-preparation design.

### Stage 12: offline cross-store durability experiment (no native writes)

The original Electron window waits for mounted panel `prepareSave` (Chart
`settleCharts` flushes pending opens/commits), captures state, calls Host
`platform.workspace.save`, then runs each module's `onSaved`. Chart adopts
captured chart IDs, checks revisions, writes saved revisions and removes omitted
saved charts in one SQLite savepoint. Host persists the snapshot by atomic file
replacement and keeps rollback metadata only in memory; a module failure invokes
snapshot rollback, but successful module hooks are not undone. Chart WAL uses
`synchronous=NORMAL`. Neither mechanism is a distributed durable commit.

`host/native_journal.py` is a **pure format/decision model**, not a writer,
startup recovery hook or authorization. V1 binds a unique transaction ID, actual
workspace/snapshot scope, historical Host boot/PID/digest and presentation/module
generation (never session or route secrets), and bounded exact before/after file
bytes and complete existing Chart rows (document and saved document/revision).
It validates the Host snapshot hash, complete Chart manifest and monotonically
advanced existing revisions; unrelated/opaque snapshot fields cannot change.
The checksum detects corruption, not malicious modification. Unknown schemas,
scope, unflushed rows, deletion/adoption and unsupported panels are rejected.
Terminal receipts are not reusable permits.

The Linux-only `tests/live_native_durability.py` creates a **new temporary
profile**, starts the real Host, official Chart worker and deterministic Market,
obtains actual read-only owner/module receipts, and captures two states using
ordinary Host and Chart APIs. After stopping both processes, independent copied
profiles exercise an offline prototype (no production route or callable writes).
A file lock excludes cooperating experiment processes; `BEGIN IMMEDIATE` and
`PRAGMA synchronous=FULL` protect exact scoped SQLite row CAS; each journal/file
replacement fsyncs data then the containing directory. Durable phases:

| Durable record | Recovery decision |
| --- | --- |
| prepared (before both writes) | compensate recognized before/after images to exact before |
| database (after SQLite commit) | same; file may already have advanced |
| snapshot (after atomic snapshot replacement) | same, even if both stores show after |
| committed (after verifying both after images) | retain exact after, never roll back |
| aborted (after verifying both before images) | retain exact before |

Any unrecognized value on either side refuses **all** recovery writes, even if
the other matches; terminal mismatches also refuse. Compensation is idempotent.
The test parent SIGKILLs actual writer child processes at seven commit boundaries
including inside an uncommitted DB transaction, and four recovery boundaries;
another cooperating process is excluded while a child holds its lock. Restarted
real Host/workers read recovered snapshots and Chart revisions. A real ordinary
Host rename and Chart edit after interruption remains unchanged when recovery
refuses, including both one-store conflict cases and transaction replay. SQLite
integrity and raw bytes/rows are checked. Run using an isolated dependency
environment and original official worker:

```sh
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_durability.py
```

**What this does not prove:** the original ordinary Electron/Host/worker processes
do not honor this laboratory lock. The prototype stops Host and worker before
performing any experimental write and is deliberately confined to tests; it
does not provide atomic visibility, durable ownership, actual native
prepareSave/onSaved or a production writer. An ordinary operation that recreates
an identical image is indistinguishable from the checkpoint without a durable
transaction marker; exact bytes/revisions alone do not prove authorship.
Cross-database/filesystem power-loss guarantees, actual Host/worker kill during
a live save, module events/caches, sidecars, workspace metadata/presentation
state, non-Chart modules, unknown overlays and external writers are not covered.
Recovery must eventually run behind startup admission for both Host and Chart,
with both stores agreeing on durable transaction identity/fencing and verified
module flush, exact scope, ordinary priority policy, bounded retention and
explicit confirmation. Only then test real process kills at each live boundary
and enable actual native edits or overwrite. Current module write commits remain
forbidden. The separate Mac Apple Silicon CPython 3.13 locked Host + actual
native GUI acceptance remains future work; no user Mac, paid runner or
cross-platform GUI result is implied.

### Stage 13: actual Host and Chart startup quarantine

Native writes remain disabled. A new shared SDK reader
`talyx_sdk.native_save_fence` recognizes two independent, bounded durable
**startup fence markers**: `platform/native-save-fence.json` in the data root
and the Chart-specific `modules/chart/native-save-fence.sqlite3` ledger.
Each checksummed marker binds transaction ID, SHA-256 of the exact stage-12
intent payload, workspace and snapshot IDs, historical Host boot, worker PID
and digest, and native presentation/module generation. It does not persist
session tokens or route secrets and does not treat current matching image
bytes as proof of transaction authorship. The ledger is queried read-only in one
SQLite read transaction (including committed WAL frames, never immutable mode);
unknown, oversized, corrupt, ambiguous or orphaned ledger/sidecar state fails
closed. The marker checksum is not cryptographic authentication.

This is **quarantine**, not a commit protocol or recovery authorization:

| Marker status | Startup result |
| --- | --- |
| both absent, no orphan ledger sidecars | ordinary startup unchanged; no marker/ledger created |
| Host-only or Chart-only | refuse |
| matching pending identity | refuse |
| mismatched transaction, intent hash, scope, owner or phase | refuse |
| matching committed or aborted marker | refuse until a future verified reconciliation and release |
| malformed/corrupt/ambiguous marker | refuse |

The actual Host constructor checks before interrupted profile-swap recovery and
platform store initialization, rechecks after that existing recovery step and
before runtime services/Chart launch. Production `python -m host` has already
acquired the existing profile-specific HostInstance lock, exits nonzero on
refusal, and releases its instance lock. The original official Chart worker
checks independently in SDK process startup before `_upgrade_data` (so no
Chart format migration or ChartApp startup), checks again before route readiness,
and follows the supervisor's normal failed-start behavior if refused. Normal
profiles have no fence files and receive no new database/schema or write. The
original Electron save logic and stage-11 operation fences are unchanged.

`tests/live_native_startup_fence.py` is Linux-only and creates an actual
disposable Host process with the normal single-profile lock, official Chart
worker and deterministic Market. It captures actual ordinary states via
original APIs and historical real read-only owner/module receipts. The parent
fixture alone writes a marker using fsync + atomic file replacement or a FULL
synchronous WAL SQLite ledger transaction. It injects the Host-only marker
while the actual Host runs and sends SIGKILL to the Host, verifies its workers
exit, and attempts real production CLI restarts with one-sided, matching,
conflicting, terminal and corrupt markers. It also sends SIGKILL to the official
Chart worker while the earlier real Host still runs, verifies the restarted
worker exits with code 3 before data-format migration/readiness on Chart-only
and mismatched transaction markers. A concurrent profile-lock attempt is
refused. An actual later ordinary Host rename survives repeated startup
refusals; snapshots, complete scoped Chart rows and format file are checked
exactly. Only the disposable test resets its own markers, after stopping
Host/worker and taking the profile lock, then verifies a subsequent genuine
startup. It does not implement or demonstrate a production recovery action.

**Recovery participant/ordering remaining:** a future coordinated recovery
participant must first acquire the same canonical HostInstance profile lock,
prove all previous Chart workers have terminated (including when a killed Host
released its lock before the worker exited), validate both durable identities
against the complete journal, and reconcile using actual same-transaction
Chart mutation marker, snapshot CAS and durable terminal decision. No automatic
deletion, admission on a terminal marker, or compensation on unknown/newer data
is permitted. This stage's test ledger is a separate SQLite file, **not** a
transactional marker inside `chart.db`; it can prevent startup but cannot
prove a Chart mutation and identity committed atomically. There is no live
transaction writer, no shared lock with ordinary running Electron/Chart writes,
no startup recovery repair, and no automatic reconciliation. An already-running
old Host can still perform ordinary operations; exact newer values are preserved
because admission performs no repair. The startup checks are not a live lease
and cannot prevent a marker appearing between checks. A future writer must
install durable intent under actual participant fencing before any live
mutation, keep migration/profile replacement behind admission, integrate the
Chart row marker into the same SQLite commit, verify module flush/confirmation
and crash/restart recovery/visibility, and define safe terminal retention and
release. No actual live user operation or existing workspace overwrite is
enabled. Linux verification only; separate authorized Apple Silicon CPython
3.13 locked Host/real GUI acceptance and Windows remain untested.

```sh
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_startup_fence.py
```

### Stage 14: independent read-only Chart dependency checkpoint

This checkpoint updates **only** the embedded `talyx-chart-native` Git pin
and lock from `9a36520baf45b763d77f024918cc78c1d960b41a` to the separately
verified standalone commit
`1984ef4d4a3531afb1e93cb4925b82d807956789` (tree
`5c7ad898a283da8e4a742b4ba9e2919af56845e4`). The egui-charts pin is
unchanged. The Shell does not copy or merge the standalone Chart backend;
it runs the existing Shell branch's actual Host and official Chart worker
through its existing read-only observer admission.

The pin-fixture harness reads the exact reference checkout's checked-in
Pine script literals, installs them only in a new isolated synthetic
Market/Host profile and captures the actual embedded egui canvas via Linux
Mesa/EGL. In addition to the previous curve/offset/fill/marker/liquidation
families, it checks real 160-bar worker streams for:

- **Annotations:** shape/char/signed arrow, dynamic per-point colors,
  absolute/above/below placement, offset/show_last, data-window-only
  metadata, local and force-overlay placement on actual separate panes.
- **OHLC:** independent open/high/low/close columns and missing closes,
  independent candle body/wick/border color channels including explicit NA
  versus unspecified channel, local/forced candles, OHLC bars and
  percent/volume/data-window formats.
- **Colors:** multiple background and price-bar color streams, color-only
  worker values, explicit NA and dynamic values, offset/show_last,
  forced background, and a genuine background-only local pane.

Run from the Shell checkout with dependencies installed in an isolated
environment and the exact Chart reference checkout next to it:

```sh
cargo build --locked --manifest-path crates/talyx_native_shell/Cargo.toml --example capture_shell
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_chart_pin_fixture.py \
  ../TalyxTerminal-shell-chart-ref /tmp/talyx-pin-captures
```

Use `--family annotations --family ohlc --family colors` for only the new
fixtures. Metadata is asserted before rendering, and workspace bytes and
Chart list are checked unchanged after the disposable observer and real
embedded capture. PNGs are actual Linux synthetic UI captures, not
concept images, live market data or Electron pixel parity. The prior
native owner/module operation, startup quarantine and offline durability
paths are unchanged; no native save, authoring or writer permissions are
added. Cross-platform macOS/Windows actual GUI validation is still
separate, as is the next same-Chart-database transaction identity and
coordinated live recovery stage.

### Stage 15: same-Chart-database transaction identity (disposable lab)

Stage 13's independent SQLite ledger provides startup quarantine, but cannot
prove that the identity and Chart mutation committed in one transaction.
`host/native_transaction.py` adds a **pure decision model** for an actual
receipt in the *same* Chart database. It binds the exact validated stage-12
intent (including both raw snapshot/complete scoped Chart images) by digest,
transaction ID, scope, historical boot/PID/digest and owner/module generations.
No production route, Store method, writer grant or automatic recovery is added.

`tests/live_native_same_db_receipt.py` creates real ordinary Host and official
Chart saved states and read-only historical owner receipts in a fresh synthetic
profile; it also saves a genuine unrelated workspace/Chart. It then stops the
actual Host and Chart processes, verifies known worker/descendant death, and
makes independent disposable profile copies. The test-only storage participant
uses the real `HostInstance` exclusive profile lock, exact raw scoped rows from
the official `chart.db`, FULL synchronous WAL and `BEGIN IMMEDIATE`. It
creates an experimental singleton receipt table **inside that same chart.db**
and performs the receipt update and complete scoped row mutation in the same
SQLite transaction. No actual native live Chart worker save is invoked and the
ordinary worker's Store/prepareSave/onSaved paths are unchanged.

Ordering in the isolated storage participant:

1. Install the durable Host startup marker, full fsynced journal and independent
   Chart quarantine ledger **before** any committed row mutation. Missing,
   corrupt or mismatched participant/journal identity blocks all recovery writes.
   A crash during partial marker installation leaves the profile quarantined;
   this stage intentionally does not auto-repair one-sided admission.
2. In one SQLite transaction, verify exact before scope/inventory, insert the
   exact pending identity receipt, update existing Chart rows including both
   current and saved revision/documents, and commit. A killed transaction rolls
   back **both** row effects and receipt/table creation.
3. Persist journal database phase, CAS exact snapshot bytes via fsync + atomic
   replacement + directory fsync, then persist snapshot phase. Verify both
   exact after images **and** the matching pending same-DB receipt.
4. Fsync the journal committed decision, then finalize the same-DB receipt
   to committed in its own transaction. Recovery after a durable commit
   decision may complete this receipt transition without altering either image.
5. Before a durable commit decision, exact recognized state with matching
   pending same-DB receipt is compensated by restoring the before Chart rows
   and writing the aborted receipt **in the same SQLite transaction**. Restore
   only recognized snapshot bytes, verify both before images and the aborted
   receipt, then persist the aborted journal decision. A crash during
   compensation retries idempotently. An unapplied prepared intent with no
   receipt is only abortable when both stores are exactly before.

A matching after image **without** its same-DB receipt (or with another
transaction/intent/owner identity) is not authorship and cannot be compensated
or accepted as committed. Unknown/newer ordinary values in either store,
corruption, replay, phase inconsistencies and terminal mismatches fail closed.
No receipt or journal clearing is performed by the storage participant.

The harness sends real SIGKILL to actual storage participant subprocesses at
12 commit boundaries (including two partial admission boundaries), five
compensation boundaries, and a separate recovery-finalization boundary. It
checks actual SQLite integrity, exact raw before/after rows and snapshot,
atomic receipt rollback/commit, competing Host/profile lock refusal and
idempotence. Real production Host CLI startup is refused with unresolved
one-sided or matching pending markers. After a verified terminal decision,
**only the disposable test** removes stage-13 quarantine markers under the
exclusive profile lock, leaving the exact terminal same-DB receipt and journal,
then genuinely restarts Host and the official Chart worker to read recovered
saved data. A later ordinary Chart edit/Host save via original APIs is retained
byte-for-byte when stale journal recovery is retried. To model an older or
non-cooperating process, a separate test clone deliberately removes its own
pending quarantine guards (this is NOT an authorized recovery transition),
performs a genuine newer ordinary edit/save, and restores those old guards:
pending-receipt compensation refuses the newer values. Either one-store
conflict alone also refuses all writes. A separate actual unrelated
workspace's raw Chart rows and opaque snapshot are checked across all trials.
No user profile or broker is accessed.

```sh
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_same_db_receipt.py
```

**Remaining boundary:** this is an actual SQLite transaction and storage
participant process crash experiment, but **offline**, not actual live native
worker mutation or distributed atomic visibility. The experimental receipt
table is deliberately test-only; current production Host/Chart startup
consult stage-13 quarantine markers, not this table. Fixture-only marker
removal after a terminal proof is not a durable production release protocol;
it does not recover a crash during release. A real implementation still needs
the worker to own the transactional receipt in its actual mutation/flush path,
coordinated Host/worker recovery admission and lock ordering including prior
worker termination, journal+receipt durable retention/release, fenced real
module `prepareSave`/`onSaved`, snapshot/presentation/cache consistency,
explicit user confirmation, and genuine kill/restart testing at live
transaction/compensation/release boundaries. No production native editor or
existing workspace overwrite is enabled. Filesystem power-loss and macOS
Apple Silicon CPython 3.13 / Windows actual GUI acceptance remain separate.
The exact stage-14 Chart pin is unchanged.

### Stage 16: actual live Chart worker-owned receipt checkpoint (disposable only)

Production changes are limited to two **read-only** capabilities: internal
worker module owner identity metadata (exact presentation/module generation,
chart ID/revision, same revocable reservation, removed on connection disposal)
and startup quarantine of the reserved
`native_save_transaction_receipt` table in actual `modules/chart/chart.db`.
Neither production module-owner operation fences nor Host/Chart public/private
routes allow a write. Ordinary startup creates no receipt table. The shared
reader inspects the actual SQLite database read-only, including committed WAL
frames, never immutable mode. A healthy ordinary Chart DB without that table is
clear if the two earlier independent markers are absent. An orphan receipt
(`chart-db-only`), any mismatch including phase, incomplete participant markers,
matching pending or terminal identities, or corrupt/ambiguous receipt fail
closed. An unreadable existing Chart DB cannot establish receipt absence and is
conservatively quarantined; this may also block an unrelated corrupt Chart DB.
There is no silent repair, schema creation, automatic marker deletion or
production recovery command. Startup checks remain before Host migrations and
Chart data upgrade/readiness.

`tests/live_native_worker_receipt.py` starts the genuine original Host and
official Chart to capture actual before/candidate saved chart rows plus a
separate unrelated workspace. Only inside newly created disposable profile
copies it installs a copied official module catalog with the extra
`live_native_worker_fixture_entry.py` as its backend entry. That entry imports
and starts the original Chart module, original ChartApp, original Store,
ordinary capabilities, routes and live ChartFlow. Its extra local file
controller exists **only in the temporary copied fixture**, requires an exact
test-profile identity/token, registers no HTTP, WS, action or production
mutation hook, and cannot be selected by the shipped Chart manifest. No
production user input or real workspace can initiate this protocol.

The fixture uses the actual Host presentation/module-owner stream, verifies
live Host boot/worker PID/digest and exact saved snapshot under the real Host
snapshot lock, and binds a new transaction to actual worker PID, module/
presentation generations and complete validated before/after journal intent.
Worker preparation is read-only: strict complete saved revisions, actual
live Chart document and exact raw rows/file bytes, no pending workspace open,
ordinary flow or competing reservation, and exactly one independent hline
addition in a real ordinary-worker-validated candidate document. Prepare
produces a one-shot fixture identity with `writeAuthorized:false`; a subsequent
explicit confirmed test command must match it. The actual worker independently reads its current official PID/digest via the
original SDK Host connection before both fixture phases. Wrong PID/digest/
owner/module generation, lack of confirmation, replay, and ordinary revocation after prepare refuse. This is a
narrow **fixture** flush/preflight, not actual native panel prepareSave/onSaved.

After Host fixture fsyncs exact journal and both independent quarantine markers,
the **live official worker's actual Store SQLite connection** sets FULL
synchronous and begins IMMEDIATE under the final exact owner/row check.
The worker event loop executes without await from verification through
commit. The reserved same-DB receipt insertion and one scoped Chart
current/saved revision/document CAS are in the same transaction. Ordinary
reservation revocation occurs before the mutation. The fixture exits or is
killed after commit: it is not allowed to serve stale in-memory Chart caches
or subsequent ordinary actions after a partial save. The Host snapshot has
not been written and no distributed commit or successful editor save is
claimed.

The test parent sends SIGKILL to the actual live Chart worker at before-begin,
receipt-uncommitted, rows-uncommitted and database-committed boundaries;
another trial deliberately deletes only its fixture-owned independent guards
at the committed worker checkpoint to verify the **same-DB receipt alone**
quarantines actual replacement worker startup. It also kills the actual Host
at the live worker uncommitted boundary and proves that old worker's death
before offline inspection (a stopped synchronous worker can outlive the
killed Host). Exact test PIDs/creation times are checked before kill. The disposable
reopen barrier also waits for known worker/descendants and explicitly terminates
a lingering known fixture descendant under profile lock if necessary, rather
than assuming normal shutdown reaps every process. Actual
replacement workers fail before migration/readiness; real production Host
CLI starts refuse unresolved/terminal/mismatched/orphan markers.

The same-DB receipt and exact scoped row effects roll back together before
SQLite commit; after it, the receipt and after Chart rows exist together
while raw Host snapshot stays before. Two narrowly scoped **offline fixture**
compensations restore exact before rows and aborted receipt atomically after
actual kill, check journal/receipt, then explicitly clean up only these proved
test-owned terminal markers/receipt under profile lock and reopen the actual
original Host and Chart worker. The production startup path never performs
that release. A real earlier ordinary edit/save revokes the actual worker
owner after prepare; confirmed fixture commit is refused and its newer raw
rows and snapshot remain unchanged, without writing markers. Unrelated raw
Chart rows and opaque saved snapshot remain unchanged in all trials.

```sh
PYTHONPATH="$PWD/sdk:$PWD" PYTHONDONTWRITEBYTECODE=1 \
  python crates/talyx_native_shell/tests/live_native_worker_receipt.py
```

**Remaining:** actual worker-local SQLite commit is evidenced, but the fixture
deliberately stops before full Host snapshot commit, cache publication,
production module flush/onSaved, terminal decision/release, and actual
coordinated cancellation/rollback/live recovery. The fixture-only control
path is not a native editor and must not be installed for any user. Future
production work must provide scoped durable lock/admission across Host and
worker, real module lifecycle/flush, user confirmation, atomic visibility or
compensation and actual kill/restart at the complete two-store live boundaries,
including terminal release; no native production mutation or existing
workspace overwrite enabled. Chart pin unchanged; no UI changes.
Linux process experiment only, macOS/Windows actual GUI and filesystem
power-loss guarantees are separate.

### Stage 17: isolated live dual-store checkpoint

The preceding test now also has a **fixture-only** continuation through a
genuine live Host snapshot replacement and durable terminal Chart receipt.
No production module, Host route, RPC contract, Rust UI, or dependency changes
are part of this checkpoint. The same strict startup gate remains in force.
The temporary worker controller is not part of the installed module manifest.

The exact candidate still describes one hline in one complete, previously
saved Chart inventory, not arbitrary edits. A read-only preparation is
single-use, cancellable, expires after five seconds, and does not grant
write authorization. Wrong identity, cancellation, expiry, replay, and
earlier ordinary edits cannot install a transaction. In the explicit test
commit, the real Host instance and workspace lock are held across the
worker transaction and snapshot CAS. The worker commits its scoped rows
and pending receipt using its original Store connection and remains
synchronously blocked, so its stale cached Chart entry cannot accept
another event on that worker. The Host verifies the exact before snapshot
and pending after rows, fsyncs the database-phase journal, then invokes the
original Host **private** snapshot-writing helper under the real lock.
It verifies the exact candidate bytes and fsyncs the replaced file and parent
directory before persisting the snapshot and committed journal phases.
Only the exact transaction acknowledgment plus the durable committed
journal, exact snapshot and pending participant markers allows the worker
to CAS its receipt to committed in a second FULL SQLite transaction.
The worker exits without reusing its stale caches. Startup quarantine is
deliberately not released online.

The parent SIGKILLs the actual Host before replacement, after replacement
and fsync but before snapshot phase, and after durable commit decision
before worker acknowledgement; it also kills the real worker at terminal
receipt and runs an uninterrupted disposable two-store checkpoint. Actual
process identity and death barriers, raw file/row/receipt/journal assertions,
unrelated workspace preservation and genuine replacement/CLI quarantine
are required. The after-replace/before-decision state remains quarantined:
an after-image match alone is not proof of snapshot authorship and this
fixture does not automatically compensate it. Pending receipt + committed
decision is distinguished from a terminal receipt. Neither terminal receipt
nor matching independent terminal markers authorize startup release.

This is a bounded storage protocol experiment, not a working native editor.
It is not the public Host save API, real frontend `prepareSave`/settleCharts
or `onSaved`, nor a general cross-module transaction. Current admission
does not block reads of the Host snapshot between stores, or prove atomic
publication to all live clients; the worker is intentionally stopped and
exited rather than publishing/reloading its cache. Worker/Host crash and
file fsync evidence are Linux process tests, not simulated power-loss or
macOS/Windows qualification. Complete live cache/stream visibility,
production-safe module flush/onSaved, operation fencing across ordinary
writers, durable recovery ownership and terminal release remain separate
required stages. Native edit and existing workspace overwrite-save are
still disabled; never install the fixture in a user's profile.

A deliberately mismatched decision acknowledgment after the durable Host
decision is also tested: the actual worker exits fail-closed without serving
stale state or finalizing its pending receipt. Three **offline fixture-only**
reconciliations (Host killed after decision, rejected acknowledgment, and
uninterrupted commit) use the exact durable decision/receipt under the actual
profile lock, verify terminal quarantine, discard only their own proved
fixture markers/receipt, and genuinely reopen the original Host and official
Chart with the exact after snapshot and persisted revision. This is not live
production reconciliation or release; the ambiguous pre-decision replacement
remains quarantined.

### Stage 18: isolated post-decision cache and actual Chart save-event/flow handoff

This extends only the disposable copied official Chart fixture. It does not
modify production Host, Chart, Rust, startup admission or the pinned Chart
dependency. No user profile, production fixture route, native owner grant
or live terminal release is involved.

After the exact durable Host committed decision and acknowledgment, the actual
same-DB terminal receipt, exact scoped raw rows, exact saved snapshot and
historical revoked owner/module identity must all agree before the fixture
touches the existing live Chart Entry. The original worker stays synchronous
from the last pre-SQL identity check until it installs the canonical current
and saved Chart revisions/documents into that very Entry. The narrow one-hline
fixture preserves the previous document in the ordinary undo stack with the
ordinary history bound, clears redo, and runs the complete saved-revision
preflight. It derives the exact one-chart manifest from the **after** snapshot,
not a supplied list; no other Chart is adopted/deleted.

The actual original `ChartApp.save` → `Charts.save` backend handler (the
target of Electron's `onSaved`) is invoked with that complete manifest after
the storage decision. Its real workspace stream subscription must receive the
saved Chart event at the exact after revision, with raw terminal receipt and
all scoped rows unchanged. This is the actual backend save hook, **not**
execution of Electron's frontend `prepareSave/settleCharts/onSaved` callback
or a native panel's equivalent. No unflushed client edits are admitted.

Before any yielding read observation, a deliberately fixture-only Store
write barrier refuses ordinary persistence while the terminal fixture remains
unreleased. Old native generation revocation is verified; its original
dedicated ChartFlow listener and worker owner must disappear, and the actual
Host module socket must close. The original document/drawing notifier runs
after old listener removal. A new actual local ChartFlow through the original
worker private stream method (preview mode) must produce the exact canonical
after document, correct current/wanted/feed revision and real nonempty replace
bars from deterministic Market fixture data. The parent verifies a full
document hash and drawing data, historical transaction/PID/owner generations
and event/stream order. This local flow does **not** represent a newly
authorized Host observer, browser/native panel or a general stream epoch
protocol. The fixture closes the new flow and exits instead of restoring the
ordinary write barrier or releasing quarantine.

Live original Host actions at the publication barrier read the exact after
revision; a stale ordinary write is rejected by revision, and a current
ordinary write is rejected by the explicit **fixture-only** write barrier.
A genuinely earlier ordinary edit already wins through the previous-stage
preparation/revocation test. After an explicitly offline fixture-only terminal
reconciliation/release and genuine original Host/worker reopen, the original
ordinary edit+save can advance the revision again; the retired journal without
its receipt is classified conflict against the newer state. There is no
production online mutation arbitration or automatic recovery.

Actual SIGKILL trials stop the worker before cache installation, before the
backend save event, after the save event, and after the fresh flow document
and bars. The actual Host is killed at the worker's after-save event checkpoint
with exact old-worker death barrier. A wrong durable decision acknowledgment
exits the actual worker without cache/save/stream publication. An uninterrupted
case exercises the real backend event and fresh flow, then the ordinary
reopen/advance above. Each trial checks raw scoped/other-workspace state and
actual production startup quarantine. Three of the new terminal cases also
demonstrate **offline fixture-only** reconciliation/release and genuine
original Host/Chart reopen; unresolved pre-decision snapshot replacement
remains quarantined as previously.

Run the full receipt/dual-store/publication suite (optional
`--publication-only` narrows the run during diagnostics):

```sh
PYTHONPATH="$PWD/sdk:$PWD" PYTHONDONTWRITEBYTECODE=1 \
  python crates/talyx_native_shell/tests/live_native_worker_receipt.py
```

Still required: real native client flush/prepareSave/captureState/onSaved
acknowledgment with exact module/session/epoch/operation identity, production
cross-Host/worker admission of *all* ordinary writers and readers, atomic
publication to live clients, durable recovery ownership, idempotent terminal
retention/release, confirmed scope and real multi-panel/module behavior.
No production editing or overwrite-save is enabled. Linux actual processes
only; CPython 3.13 and true macOS/Windows GUI/power-loss qualification remain
separate.

### Stage 19: native Rust read-only save lifecycle and external revision handoff

The actual native Rust client now has a bounded `NativeSaveLifecycle` on
the existing authenticated presentation/Chart module-owner connection. It
contains no persistence method, write action, save token, new Host route,
startup bypass, automatic terminal release or user-workspace mutation.
The egui application's current existing-workspace overwrite restriction
is unchanged. This client library checkpoint is not yet wired into a
native editor's save button.

The supported scope is exactly **one Chart panel / one complete saved Chart
revision**. The actual Host load is captured as the original semantic JSON
value, not the lossy `LoadedWorkspace` serialization (which intentionally
does not serialize opaque module state). Validate the strict v6 panel,
dock, versioned Chart envelope, identifiers/revisions and exact owner
snapshot scope. The real Host `native-save-check` also checks complete
persisted Chart inventory and live saved cache using the original official
worker. A hidden unsaved Chart, unsupported panel/inventory or changed
snapshot cannot be silently omitted or adopted.

The sequence is a read-only counterpart to the save lifecycle, not actual
frontend `prepareSave/settleCharts/captureState/onSaved` or a persistence
callback: prepare one real scoped read operation; cancel or explicitly
confirm only that read; retain the actual exact Host JSON and real worker
document/revision; acknowledge with a *second* real read on the same
connection and revalidate exact captured snapshot/document. The in-memory
ticket binds actual Host boot/session, presentation/module generations,
worker PID/digest, workspace/snapshot/chart revisions and exact wire
operation ID/sequence. One-shot preparation and acknowledgment, expiry,
cancel/replay and exact response echo are enforced. A failed in-flight
remote operation retires the connection; there is no automatic write
reconnect. The original module-owner read/writer-denial protocol is
unchanged. Unit tests exercise malformed response echo (including
generation, sequence, action, op identity, data scope, unauthorized write,
missing/extra fields) through the exact receipt validator used on the wire.

`live_native_save_lifecycle.py` creates a real isolated original Host and
official Chart with deterministic Market data, runs the actual Rust test
on its authenticated Host-origin sockets, exercises cancellation/unconfirmed
and wrong ticket, valid read capture/ack, replay, expiry, and explicitly
claims a new generation. An actual ordinary Chart edit/save at outstanding
preparation invalidates the old generation and snapshot. The actual Rust
client then uses a newly claimed generation at the new revision and
checks opaque state retention. A fresh **external** Host-origin read-only
CanvasWorker observer (not a private worker route/secret) must receive an
actual document with new revision/drawings and replacement bars; a real
ordinary reader wins and the native observer is refused. A separate hidden
unsaved Chart validates complete-inventory refusal. Exact raw stored
snapshot and rows are checked in the Python fixture; the client's capture
itself is semantic JSON, not on-disk bytes. No mutation by the lifecycle.

The existing stage-18 actual live worker/Host fixture suite additionally
accepts `--rust-client`. After successful isolated two-store checkpoint,
original backend save event and local flow, exact **offline fixture-only**
terminal reconciliation/release and genuine normal original Host/worker
reopen, it invokes the actual Rust client on a fresh Host session/module
generation and verifies the exact after revision in an externally visible
Host-origin observer stream. The production startup gate is never bypassed.
The earlier ambiguous after-replace/pre-decision state still quarantines;
ordinary newer state after release is preserved.

```sh
# Build the locked Rust test first.
cargo test --locked --manifest-path crates/talyx_native_shell/Cargo.toml
PYTHONPATH="$PWD/sdk:$PWD" PYTHONDONTWRITEBYTECODE=1 \
  python crates/talyx_native_shell/tests/live_native_save_lifecycle.py
PYTHONPATH="$PWD/sdk:$PWD" PYTHONDONTWRITEBYTECODE=1 \
  python crates/talyx_native_shell/tests/live_native_worker_receipt.py --rust-client
```

This is actual native Rust *read-only* client preparation/capture and
acknowledgment, not a native editor save or frontend onSaved callback.
No local pending edits exist to flush, no client write acknowledgment
or transactional native save is implemented, and observer handoff is
after an explicitly offline fixture-only release, not a production
online terminal publication/recovery protocol. Still required: actual
native panel local edit/settle lifecycle, complete multi-panel/module
manifest, real write authorization with scope/operation/confirmation,
durable coordinated ordinary reader/writer admission, atomic visibility,
online terminal recovery/release and full target-platform qualification.
No production editing, overwrite-save or startup release is enabled.

### Stage 20: exact independent Chart pin and native Shell integration

The embedded Shell explicitly pins standalone Chart commit
`d2329c15dbcb82a8f69f0c2c2d8d087aa716ca95` (tree
`d15ac9f277fd1f5dbf55b7ba8f12cc5a77623684`). The lock adds only the
shared crate's lyon tessellation dependency family. No standalone Chart
branch, production backend, protocol, drawing reducer/painter, projection
algorithm or indicator implementation is copied or changed by Shell.

The embedded canvas delegates all Pine script drawing families (line, box,
linefill, polyline, label and table) to the shared `ExternalView` and its
existing script object primitives; their count is shown separately from
stored editable drawings. Kagi and point-and-figure delegate main row
presentation to the shared `projection_view::main_bar` and shared
`ProjectionView::sync`. The main widget retains the backend's canonical
display rows and transparent special-geometry host; local style switching
rebuilds those same rows and never runs a second projection. On reconnect
or disposal all shared views reset. The forming-bar shortcut yields to
shared dynamic color and script-object synchronization, rather than
accumulating stale rendering objects. No new alert, drawing or other
editing operation is exposed.

`live_native_chart_embed_pin.py` is an integration-only harness: read the
exact independent Chart's fixture SOURCE literals and synthetic pivot
prices as input, install them in a fresh isolated original Shell backend
and Market profile, and exercise the **actual** Rust embedded Canvas on
the scoped Host-origin observer route. Validate that the shared object
attachments or ProjectionView are active, widget main rows equal the
shared canonical adapter's rows (including payload and special transparency),
real egui painting occurs, and saved snapshot/Chart raw rows remain unchanged.
With `--gui`, open the actual native eframe workspace with genuine Host
ownership, click its real inspect/open-canvas controls via XTEST, and
capture actual window pixels from private authenticated Linux Xvfb.
This is native Shell integration evidence, not a repeated test of the
standalone Chart drawing/projection algorithms. Fixture prices are
synthetic, not live financial data. Standard saved preview and ordinary
Host priority/lease/transaction tests remain in place.

```sh
cargo test --locked --manifest-path crates/talyx_native_shell/Cargo.toml
# With a private authenticated X display and TALYX_NATIVE_GUI_BINARY
# pointing to the just-built native shell binary:
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_chart_embed_pin.py \
  /path/to/exact-chart-checkout /path/to/capture-output --gui
```

Stage 19 read-only save lifecycle stays intact. Production editing,
existing-workspace overwrite, automatic terminal recovery/release,
native alert editing and any new Footprint behaviour remain disabled or
delegated to independently developed Chart features; no user profile is
used by the harness. Future Chart visual/features should be implemented
once in the independent shared Chart crate, then pinned and integrated
by Shell. Real macOS/Windows acceptance remains separate.

### Stage 21: single shared ChartScene integration

Shell pins independent Chart `2fc50bf977758318adece745e18ee2520929001f`
(tree `db6f715634ac7d6ce7a47acfbf63f72303f5e265`). The only resolved
`egui-charts` package identity is the existing `125bae96` revision shared
by both consumers. Shell's duplicated frame classifications, dirty/fast
path, timeframe and formatter selection, canonical rebuild, and overlay
synchronizers have been deleted: `Canvas` delegates all to `FeedBatch`
and `ChartScene`. For transport resets it retires the old scene/feed and
marks the same batch reset before applying replacement data in that drain;
scene rejection and transport failure clear the session fail closed.
The Shell still owns authenticated Host scope, preview lease, worker,
outer navigation and local style controls; it never supplies unvalidated
Market footprint or workspace alert state. No fallback renderer, new
write route, user data, or authority change.

`live_chart_canvas_smoke.py` intentionally pauses client drains while the
real Host closes an authenticated session, issues a new observer preview,
and queues fresh worker data. One drain must accept that replacement at
the same numeric chart revision with a fresh last close and exact prior
overlay/actual widget series counts (no duplicate retired overlays).
The real ordinary window then revokes the observer; no stale rows or
overlays survive, provider teardown completes, and raw saved snapshot
bytes and scoped Chart SQLite rows match the original. This tests the
Shell integration boundary, not shared Chart algorithms. An optional
single native fixture capture uses the existing integration harness
with exact pinned input, not a separate implementation of Chart features.

### Stage 22: scoped multi-panel saved workspace preview

The original Host still admits exactly one native Chart observer per workspace.
It does not provide a multiple-observer lease, and the native single-module
save diagnostic is not a multi-panel flush grant. Shell therefore does not
simulate simultaneous live charts or change Host ownership. It renders the
real saved Dockview split, automatically inspects each supported Chart pane
against its own version-1 Electron PanelState (captured IDs, active ID and
revisions), and retains only its exact inventory. Unknown/duplicate/malformed
multi-panel manifests are refused; missing or mismatched saved chart rows
are explicitly unavailable. Old single-panel state without a version can
still inspect legacy workspace inventory, clearly labelled unbound; that
fallback is never used in a multi-Chart workspace.

One live canvas can be opened at a time. Other panes remain visible and
explain which pane has the live preview instead of sending another observer
request; close the active preview before opening another. Each opening uses
a new authenticated worker/scene, exact captured revision and actual Host
lease, with original ordinary Electron precedence. Divider resizing and
tab selection in a saved layout are local preview-only changes; no saved
workspace replacement or module persistence is allowed. Chart's shared
scene pin remains unchanged. Existing non-native module bodies still
explicitly report unavailable/Pending Rust port.

`live_native_multi_panel.py OUTPUT --gui` builds a fresh isolated real
Host and official Chart worker, two saved Chart panels with distinct chart
IDs, ordinary preview priority and synthetic Market bars. It verifies exact
independent pane inventory, rejection of cross-pane chart IDs, one actual
observer at a time, fresh authenticated handoff, ordinary-stream revocation,
local-only divider resize, and exact unchanged scoped SQLite rows/snapshot
bytes. Optional Xvfb GUI drives actual visible pane buttons/focus/divider
and closes the real native window; not an Electron or Chart core algorithm
parity claim.

### Stage 23: saved workspace freshness and actual native catalog lifecycle

The native tab is linked to the actual Host boot, saved snapshot identity
and revision, and an open record pointing to that same snapshot. A visible
native window reads the original public catalog every three seconds (one
request in flight, no background write); unchanged identity retains the
existing live observer/adapter, while stale, missing, ambiguous or
unavailable snapshots hide the old module UI and retire its presentation
lease. The Workspaces list distinguishes a local focus, reload and reopen
from a new preview; a closed Host record is not reopened automatically.
An explicit saved-catalog action checks the selected identity before
opening and verifies the open record and saved revision again afterwards.
It never retargets an already open record at another snapshot or calls
ordinary Electron focus/registration. This is an observed read boundary,
not an atomic lock or a write grant. Closing a local tab leaves the Host
record alone. Existing saved-layout overwrite and recovery remain disabled.

`live_native_catalog_lifecycle.py OUTPUT --gui` validates on an isolated
original Host/official Chart worker: exact old revision rejection, actual
Home/Workspaces click to open, unchanged live preview across automatic
catalog refresh, public fixture rename invalidation/reload, public fixture
Host close and explicit reopen, manager focus, local-only tab close and
unchanged Chart DB rows/snapshot opaque layout. Only the intentional
disposable fixture rename changes snapshot metadata. Real Linux eframe
window screenshot, synthetic prices, no user workspace.

#### Source-only desktop/Market transport feasibility (not enabled)

`host/__main__.py` creates a fresh per-instance `desktopToken` and puts it
in owner-private `host/instance.json` via `host/instance.py`. Original
Electron main `desktop/src/backend.ts` probes that live Host identity;
`desktop/src/bridge.ts` explicitly connects to `/ws/bridge` with
Authorization Bearer and **no Origin**, then receives the welcome/boot
and desktop-control handshake. `host/server.py` admits either exactly
the configured web UI Origin or that desktop-token/no-Origin handshake.
The existing Rust preview's configured browser-origin connection is not
a verified native desktop credential and is not expanded to Market.
`platform.workspace.register_shell` is a write-side top-level window
registration, not a read-only Market prerequisite; it must not be
simulated. The existing private Chart observer is independently scoped
by real Host preview checks.

The original public Market declarations include read-effect
`market.read_footprint`, `market.footprint_session` stream and
`market.read_series` for order_book; original frontend code supplies
series/instrument, timeframe, source/session and bounded window parameters.
A subsequent transport-only milestone could use the original owned desktop
launch/credential handoff in an explicitly authorized disposable Host,
fail closed on Host boot/session/snapshot/Market PID/digest changes, permit
only the exact declared read/subscription capabilities and scopes, and
retire subscriptions on scope change/close. The desktop token currently
grants the broader desktop bridge rather than a narrowly read-only lease;
an explicit authorized credential handoff or narrower Host admission
would be required before connecting a native Market client. No credential
was loaded/copied, no Origin policy changed, no Market call/subscribe sent,
and no Chart parsing, reducers or rendering duplicated in this stage.

### Stage 24: actual disposable narrow Market transport lab (not enabled)

The original native Chart observer lease now retains its actual admitted
socket path's chart ID as metadata only; the existing admission checks,
ordinary-window priority, writer restrictions, and release semantics are
unchanged. This is **not** a Market grant. The real desktop Bearer token
authorizes the broader desktop bridge, and the preview's web UI Origin
is not a native Market credential. The original `read_footprint` action
can backfill trades/sub-bars, and Market subscriptions can start live
sources; the lab intentionally excludes both as well as recording/trading.

`tests/live_native_market_history.py` explicitly constructs a fresh
disposable Host app and injects a test-only HTTP POST route into that app
object. Neither original Host's `create_app` nor the native executable
registers the route. A fresh, one-use, 90-second test capability is issued
only by the harness after the original official Chart preview returns a
real saved Document. The native Rust test-only client uses a loopback
exact path, no proxy/redirect or Origin, and the explicit ephemeral
fixture capability (not a desktop token). The fixture endpoint denies
every Origin header, arbitrary operation, extra field, wrong token,
workspace/snapshot/revision/boot/bridge/owner, chart/instrument/series,
Market/Chart PID/digest, range, limit and fill mismatch. It checks an
exact saved single-chart manifest and original public Chart read,
derives the actual calling identity from the live admitted Host bridge,
checks Chart's Market dependency and original Host authorize/resolve
contract, then calls the original router with **only** a fixed
`market.read_series` request: recorded 1m order_book, exact instrument
and series, fixed closed two-minute range, limit 2, `fill:none`. No
generic forwarding, source credentials, desktop control hello, ordinary
window registration, trade/recording calls, or production feature flag.

The original Market worker uses its real declarations, storage writer,
read_series and public result schema, with a copied synthetic mock
source fixture; no external source/paid fetch/live order-book provider
or Chart DTO/reducer/render duplication. Validate actual bounded
result identity, no forming row, actual fill response `{state:skipped,problem:null}`, and withhold publication after revocation. A controlled
fixture-only hold **after** the second real provider result proves actual
ordinary Chart stream priority before delivery; it is not evidence of
atomic cross-process transaction/cancellation in production. A fresh
unused grant after revocation must be refused without dispatch. Original
saved snapshot bytes, scoped Chart rows, and original recorded Market book pointer/Parquet file hashes must remain exact.

Run only on a fresh disposable Linux fixture, with original Market
runtime dependencies in addition to Shell's existing Host/Chart
dependencies:

```sh
TALYX_NATIVE_DISPOSABLE_MARKET=yes PYTHONPATH="$PWD/sdk:$PWD" \
 python crates/talyx_native_shell/tests/live_native_market_history.py
```

Production Market transport remains unavailable. The lab capability
issuer is not a deployed credential service; a production path would
need separately reviewed scoped admission/credential issuance, actual
Market permissions/source cost policy, scope/window/replay validation,
real cancellation and reconnect protocol. No live Market access or
production writer/overwrite/recovery is enabled; the shared Chart pin
and UI are unchanged.

### Stage 25: actual recorded-only shared DOM integration (disposable fixture)

Independent Chart is pinned exactly to `5a7365632054bbf7c62bab5f75d7417e4c9526bd`
(tree `73999d985992de39c65f6e17bfc87d0027ff8842`), including shared RecordedOnly DOM.
No independent Chart algorithm tests are repeated by Shell.

The default native executable has no Market transport or new CLI option.
Explicit non-default feature `fixture-recorded-market` only supports the
separate `recorded_market_fixture` eframe example and the disposable test
harness. The harness uses Stage 24's route **only injected in its fresh
isolated Host app**, and waits for the real native Canvas observer lease.
It reads the exact saved Chart document through the original Host-scoped
Chart read route with that actual session, then issues the one-use
recorded order-book grant into an owner-private temporary file. No user
desktop token, credential issuer endpoint, generic Market call, forged
Origin, recording, provider fetch or live Market session is introduced.

The CanvasWorker's existing authenticated Chart stream owns the attempt
and generation. The fixture read checks its exact snapshot, Chart
revision/identity, boot, session, PID/digest, instrument, chart series,
recorded order-book series, explicit bounded range and fill-none intent;
uses a separate loopback-only fixed request without Origin, redirects or
proxy; checks the identical receipt scope and current Host/Market/Chart
identity. Retirement drops the old result receiver and cancels that
attempt. Canvas applies a matching generation only after the original
Chart Feed loads, passes the **unaltered original Market page** into
shared `orderbook_view::Envelope` reset/history and `Cache::apply`,
and installs only the shared `ChartScene` cache. No second Market parser,
ladder, math or painter. The actual shared DOM uses the explicit
`Context::RecordedOnly`, never a fabricated live/replay frame or quote.
Its latest observation requires a complete historical minute inside
the real closed Chart window, says recorded/not current/live, and ordinary
live DOM behavior remains unchanged. Revocation, transport failure,
scope reset, disposal or rejected result never restores retired pages.

Actual fixture test: Linux Xvfb eframe example, original Host and original
Chart and Market workers on synthetic local data; actual recorded page
visible in shared DOM with canonical Chart bars, wrong token refused with
zero Market dispatch/no cache, actual provider result withheld during
ordinary Chart observer revocation and old cache retired (no late
publication). Exact raw saved snapshot, Chart SQLite rows and Market book
pointer/Parquet hashes unchanged. No real user workspace or production
live/footprint/writer permission. Diagnostic fixture reports contain only
scope-generation/render availability counts, never raw book or token.
Compile and drive the explicit fixture only:

```sh
cargo build --locked --features fixture-recorded-market \
  --manifest-path crates/talyx_native_shell/Cargo.toml --example recorded_market_fixture
# With private authenticated Xvfb, actual original Market dependencies:
TALYX_NATIVE_DISPOSABLE_MARKET=yes TALYX_NO_AUTO_LAUNCH=1 \
 TALYX_RECORDED_FIXTURE_GUI="$PWD/crates/talyx_native_shell/target/debug/examples/recorded_market_fixture" \
 PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_recorded_dom.py OUTPUT
```

No production credential issuer, Market transport or Mac/Windows GUI
acceptance is established by this lab. No chart/Market implementation and
no independent chart test algorithm is copied; Shell owns fixture
transport/observer lifecycle, shared Chart owns data reduction and DOM.

### Stage 26: pin-only realized tick liquidation profile compatibility

Shared Chart is pinned to the verified `76b210a2190f4f523dc48aed73775dcc338093e4`
revision (cumulative Stage 28 profile and Stage 29 alert reconciliation).
There is no duplicate Shell reducer, profile renderer, viewport math, estimated
heatmap, alert write path, or production backend edit.

The existing Shell backend emits actual realized tick `profileRows` but not
`profileWindow`; the newer shared Chart scene **intentionally withholds**
that untagged payload. The independent Chart backend at the pin emits the
authoritative window, but cannot replace the Shell backend wholesale: it
lacks Shell's protected native-preview route (actual Host WebSocket 4403).
The positive **disposable source-composition compatibility fixture** extracts
the official Shell Chart module from exact parent
`5afbafaefb43be9a9b6b5a7d32a2cfa8ce72d368`, places the exact shared Chart
profile implementation into that temporary module only, and uses a real
three-way merge of wire metadata against the common main
`4f0ef745dbf40682c6007dbd9a4f99c35f49404f`. Original Shell preview and
native-save checks remain present. This is not a production backend merge or
a claim that the full independent worker is a drop-in replacement.

The actual original Host and worker receive a disposable platform Market
contract test fixture with synthetic perpetual instrument, closed OHLC and
real-schema tick-level liquidation input only. No fabricated profile frames,
aggregated liquidation bars, estimated liquidation heatmap, source fetch,
credentials, user workspace or live exchange data. Actual worker outputs
are 60 canonical bars and 32 price bins. Only the compatible worker emits
the exact last-50-closed-bar calculation interval and no replay cutoff;
the older untagged worker must stay pending. The actual native eframe
window fixture checks presence of both distinctive synthetic profile colors
in the received-data right dock and their retirement when an ordinary
Chart socket revokes the preview; older untagged input must not paint them.
Chart SQLite rows and exact saved snapshot bytes remain unchanged; original
Market warm OHLC retention is distinct from the derivative subscription,
which must retire. Provenance records worker source SHA-256 hashes and exact
revisions. No alert writing, user state persistence, native editor, live
Market permission or Mac/Windows acceptance follows from this test.

Reproduce using the exact Git objects (fetch the parent/common base and
Chart pin if working from shallow clones) and an explicitly disposable
profile under private Xvfb:

```sh
cargo build --release --locked --manifest-path crates/talyx_native_shell/Cargo.toml
TALYX_NATIVE_DISPOSABLE_HOST=yes TALYX_NO_AUTO_LAUNCH=1 \
 TALYX_NATIVE_GUI_BINARY="$PWD/crates/talyx_native_shell/target/release/talyx-native-shell" \
 PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_realized_profile.py CHART_REFERENCE OUTPUT
```

The fixture supports `--metadata-only` to verify original worker transports
and exact calculation-window contract without a native display. It does not
rerun independent Chart algorithms. The production Shell branch stays on its
original backend, so this is safe read-only integration/pin compatibility,
not release of realized profile display for an untagged deployed worker.

### Stage 27: stopped recorded-layout shared link dispatcher fixture

Pin shared Chart exactly to `a4991249b6628ad3d67c57a57487770af3a1c8eb`
(tree `5eeb4b58190fad7e0dab82ef632cfaf3e9d1e857`), including shared
crosshair and date/time navigation. The production Registry still admits
**one** Chart observer per workspace; no second real production stream,
permission, Market source, write, alert operation or Host route is enabled.

The explicit `fixture-layout-link` example consumes only an owner-private,
bounded immutable recording in a fresh disposable directory. The actual
original isolated Host/Chart worker and synthetic platform Market fixture
create two distinct saved Chart documents in one saved v6 Dock layout.
Each is recorded through its exact ordinary-priority native-preview lease
in sequence, never concurrently; both leases and actual Host/worker
processes stop before launching the independent native UI. Exact saved
snapshot/Chart rows are checked before/after, and the actual frame payload
stays unchanged. This is an offline two-scene Shell compatibility lab,
not simultaneous live production panels or linked unrelated placeholders.

The native eframe example uses Shell's real NativeWorkspace/Dock parsing,
explicit visible saved group membership, two shared ChartScenes fed by
the unmodified actual recorded Document/bars frames, and the shared
LayoutCrosshair and LayoutNavigation only. All synchronization identity,
placement, date/time range mapping, replay/gap handling and painter logic
remain shared Chart policy. For each real event-loop frame, apply previously
dispatched peer state, capture one navigation baseline, accumulate widget
events across discarded egui passes, and publish final accepted physical
responses only. Request **one** follow-up repaint on changed membership or
physical dispatch/one-shot navigation, without an app timer or ongoing
Market/Host stream. Report only fixture event/paint counters and geometry
for XTEST verification. The test sends a single physical pointer motion and
then one departure, waits without extra input/data, checks actual peer
price-pane pixels and frame/counter transitions. X11 can first deliver the
known pre-launch outside position followed by duplicate notifications of the
single intended in-window coordinate; the fixture records every raw position
and asserts no other motion. It separately exercises a single real wheel
date-range gesture. It does not duplicate standalone
Chart algorithm tests.

```sh
cargo build --release --locked --manifest-path crates/talyx_native_shell/Cargo.toml \
  --features fixture-layout-link --example layout_link_fixture
TALYX_NATIVE_DISPOSABLE_LAYOUT=yes TALYX_NO_AUTO_LAUNCH=1 \
 TALYX_LAYOUT_FIXTURE_GUI="$PWD/crates/talyx_native_shell/target/release/examples/layout_link_fixture" \
 PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_layout_link.py OUTPUT
```

Use a private Xvfb screen at least 1380×870. `--recording-only` checks actual
sequential authorization/worker teardown without a display. Synthetic
recorded only; no user workspace or live exchange, and no macOS/Windows
native GUI acceptance. Shell's existing read-only and durable write fences
are unchanged.

### Stage 28: shared replay presentation guard at the actual Shell boundary

Shared Chart pin: `e3c389afab071fbc8b6ead094e3120f0df37883a` (verified
Stage 32). Native preview **cannot own or restore replay**: the original
official worker creates an independent `preview_flows` ChartFlow, while
`flow()` and replay operations target only ordinary `flows`. Replay
clock is ephemeral Flow state, not persisted ChartDocument state. The
Host's native-preview WebSocket accepts no application messages and an
ordinary stream revokes its lease. No new command/route/owner is enabled.

Actual disposable Host/Chart worker proof: an ordinary stream revoked an
existing authorized native preview, its active replay prevented admission
of another native preview, and closing the ordinary flow while still in
replay allowed a fresh native preview with full 160-bar live window and
replay false. Exact saved snapshot and Chart SQLite rows unchanged.
The authentic ordinary *test* session recorded original worker frames
for ordinary initial, replay start and stop. Actual boundaries:
initial Document/replay/bars/status/indicator; start bars replacement
before replay clock/indicator; stop replay false before live bars/indicator
replacement. No hand-authored replay or price frames. Original fixture
synthetic data yielded 160 closed live bars and 61 closed replay bars.

The explicit `fixture-replay-recording` eframe example accepts only a
private bounded stopped recording; it uses the **actual Canvas drain and
UI** through its offline channel, not a network worker or fake verified live
lease. It never emits a Verified event, acquires a Host session, sends a replay
command, or simulates a real user window. The fixture-local button advances a
recorded frame group after all Host/worker processes have stopped. Chart
owns the reducer, replay state/clock and all withholding/painting logic.
Shell consults the shared scene pending/current state to withhold old
toolbar/count/last-close diagnostics (and local view controls), while the
shared scene hides every old price/overlay/drawing until matching state.
Coherent replay/live groups can restore the appropriate received scene.
Actual native rendering tests check both split pending states, replay and
live coherence, and raw saved/recorded bytes. No ordinary replay command
is added to the production native Shell, no second observer or live Market
data, no user workspace, no Mac/Windows acceptance.

```sh
cargo build --release --locked --manifest-path crates/talyx_native_shell/Cargo.toml \
  --features fixture-replay-recording --example replay_recording_fixture
TALYX_NATIVE_DISPOSABLE_REPLAY_RECORDING=yes TALYX_NO_AUTO_LAUNCH=1 \
 TALYX_REPLAY_FIXTURE_GUI="$PWD/crates/talyx_native_shell/target/release/examples/replay_recording_fixture" \
 PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_replay_recording.py OUTPUT
```

Use private authenticated Xvfb. `--recording-only` verifies genuine worker
frame order, observer ownership and actual teardown without a display.
No independent Chart algorithm suite is copied or rerun by this fixture.

### Stage 29: shared high-precision DOM packing at the embedded boundary

Pin exact independently verified Chart Stage 33
`a20ea23664d81b8cd33c745c2048c8835a435104`. Stage 25's real Shell
recorded DOM originally exhibited overlapping Mid/Spread text at its
naturally long precision. The shared Chart crate now owns independent
clip/hit cells, adaptive stacked midpoint labels and full formatted hover
tooltips. Shell does not reproduce that layout algorithm or change underlying
order-book levels, formatting, provider schema or production source access.

The existing isolated original Chart/Market workers, saved chart scope,
one-use recorded read-only grant and exact original `read_series fill:none`
response are unchanged. Optional `TALYX_RECORDED_DOM_PRECISION_CHECK=yes`
adds actual native default rail and physical separator drag to narrow rail,
plus pointer hover; real window screenshots and OCR of rendered pixels
check the separate Mid and Spread labels, explicit Historical-only context,
record timestamp and full precision price tooltip. Same actual observer
lease, one grant dispatch and two recorded buckets throughout; ordinary
priority (visible and late result revocation) and wrong-token refusal still
clear all cached state. Exact raw saved snapshot / Chart rows and original
Market book pointer/Parquet bytes remain unchanged. OCR is test-only Linux
pixel evidence, not copied geometry or production logic.

```sh
cargo build --release --locked --manifest-path crates/talyx_native_shell/Cargo.toml \
  --features fixture-recorded-market --example recorded_market_fixture
TALYX_NATIVE_DISPOSABLE_MARKET=yes TALYX_RECORDED_DOM_PRECISION_CHECK=yes TALYX_NO_AUTO_LAUNCH=1 \
 TALYX_RECORDED_FIXTURE_GUI="$PWD/crates/talyx_native_shell/target/release/examples/recorded_market_fixture" \
 PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_recorded_dom.py OUTPUT
```

Requires private authenticated Linux Xvfb and Tesseract for this optional
pixel/OCR check. No broker, order write, live book, second production observer,
new Host route, user profile, or macOS/Windows acceptance.

#### Remaining concrete release acceptance (source audit only)

The native executable is still an explicit `--host`/offline preview.
`desktop/src/backend.ts` handles the full Electron process bootstrap,
Host-instance/PID and auth probe, ports, child lifetime, install mutex and
desktop updates; `.github/workflows/release-installers.yml` builds the
existing Electron shell with npm and Windows/macOS installer scripts.
There is no native Cargo artifact in that release workflow. A safe next
packaging milestone is a separate optional Linux developer-preview
artifact/launcher with locked dependencies and explicit disposable Host
startup readiness, failed-boot/lifetime/teardown checks, without reading
user desktop credentials or changing the existing release installer. Real
macOS Apple Silicon/locked CPython3.13 and Windows GUI acceptance, native
module parity, existing-workspace save/flush/recovery and shared settings/
community actions remain separate prerequisites; no packaged replacement
is implied by this isolated fixture.

### Linux developer preview launcher (Stage 30, optional, source-only)

Existing Electron installers, Host production entry point and module data paths remain unchanged.
For a developer with the repository's ordinary **Host Python dependencies already installed** and
Cargo/Rust (crate minimum 1.95; verified 1.101), warm dependency caches, X11/Wayland and OpenGL:

```sh
# From the repo root, using the chosen developer Python environment:
python scripts/native_shell_preview.py --confirm-disposable
# Headless read-only existing bridge/catalog verification and teardown:
python scripts/native_shell_preview.py --confirm-disposable --check-only
# Optional new evidence file (will not overwrite):
python scripts/native_shell_preview.py --confirm-disposable --report preview-result.json
```

This always builds the **default native binary** using Cargo's checked-in lock, release,
offline, no default/fixture features. It does not download/install anything or use a previous
unverified binary. The upstream Python uv lock only declares Windows AMD64/Apple Silicon
CPython 3.13; the Linux Python 3.12 Host verification used a separate pre-existing developer
environment. The optional evidence records actual Python package versions plus the binary,
Cargo.lock and uv.lock hashes, not a claim that Linux Python matches a supported locked
distribution. No released installer or portable bundled Python distribution is produced.

The launcher creates a new owner-private disposable directory, including separate HOME/XDG
configuration/cache/data and an in-memory secret store. It never reads an existing TALYX data
root or desktop token, launches with desktop updates disabled, signal listener disabled and
no auto-started business modules; genuine installed-module manifest/catalog entries are visible
but workers remain stopped. It passes only a small OS/display environment allowlist (including
the selected X11/Wayland display access) instead of inheriting API keys/proxy settings. This
does not provide a general OS network sandbox, nor support live Market/provider access.
The original HostServer and bridge remain in use; a kernel-reserved IPv4 loopback socket is
inherited by the child directly (no free-port race or connection to an existing Host). A private
pipe identifies the actual Host process and instance; the launcher waits for exact matching
health, then executes the native binary's real existing Origin/session catalog handshake before
launching the window. No new route, no fake registration, no broad desktop bearer, and no
production write or recovery activation. An explicit scratch workspace action affects only the
throwaway profile.

Close the native window to stop the launcher. Host and UI are owned child processes; startup
deadline, invalid display, unexpected child exit, Ctrl-C/SIGTERM trigger bounded shutdown
(owned process groups only, terminate/kill fallback), then the temporary profile is removed.
An EOF watcher stops the Host if the launcher pipe disappears. A hard SIGKILL or machine loss
of the launcher itself cannot guarantee GUI teardown or temp-directory deletion; this is not
installation-grade crash recovery. No existing external Host is contacted or stopped, including
when an explicit `--port` is already occupied.

Actual isolated Linux/Xvfb acceptance:
`TALYX_NATIVE_DISPOSABLE_LAUNCHER=yes python crates/talyx_native_shell/tests/live_native_preview_launcher.py NEW_OUTPUT_DIR`
requires the developer Python environment plus Xlib, psutil, Pillow and websockets, and
a dedicated mapped X11/Xvfb display (not the user's normal desktop). Tests covered actual
occupied listener refusal without any connection; startup timeout cleanup; genuine headless
catalog; absent/wrong Origin 403 plus exact allowed Origin Host-issued session; actual
1180x760 native Home window WM_DELETE normal shutdown; real Host SIGKILL while UI is running
and owned UI teardown; invalid display failure and Host teardown; all owned PIDs, bound
ports and disposable profiles retired. The native catalog reported 0 saved workspaces,
6 modules (including platform), 0 open and 0 unreadable; all five official business module
workers remained stopped. No Chart code is duplicated, no pin changes, no user profile,
live account, market source or production installer is accessed. Actual macOS/Windows
packaging and GUI, native production editing/transaction recovery, business module migration
and real licensed Market connections remain separate work.

### Installed module attention and diagnostics (Stage 31)

The native Home now includes the original Electron startup/manifest failure attention
path. The existing bridge reads original `platform.modules.definitions` for readable
definitions and supplements them with only the original `platform.modules.list`
unreadable `source:folder` failure records in a separate collection. This does not
create a definition, launcher, module ownership or contract from a failed manifest.
A verified Host failure count opens the Installed attention filter; each row opens
its exact ID detail with original source, version, current runtime state, diagnostic and
PID when verified. All installed/search/back remain local navigation. Failure and
unverified catalog state disallow new module preview launch (including scratch Add
module). Original Host refresh remains read-only, and failed refresh removes the
verified attention count and current PID; last catalog is explicitly unverified.
This is a status/details slice, not module enable/disable/reload/log/update/install
or full Community discovery parity.

Run the isolated original Host actual Linux UI acceptance using a private Xvfb display:
`TALYX_NATIVE_DISPOSABLE_ATTENTION=yes TALYX_NATIVE_GUI_BINARY=/path/to/default/release/talyx-native-shell python crates/talyx_native_shell/tests/live_native_module_attention.py NEW_OUTPUT_DIR`.
The fixture uses the actual original official Chart manifest with its required Market absent
(genuine Host dependency failure, no provider calls), one existing Echo test worker with
a disposable launcher manifest, and one malformed installed manifest; real Host catalog
entries differ from the definitions, native exact attention and detail are inspectable,
failed launch is disabled, ready PID is actual, and Host shutdown retires current status.
The test only reads actual Host workspace lists before/after. No user profile,
unverified authorization, native module management writes or Chart logic changes.

### Panels and declared capabilities (Stage 32)

The original Electron Installed detail's Panels & capabilities tab now has a native
read-only counterpart. Explicit selection queries only the existing
`platform.modules.definitions {module: exact-id}` over the normal loopback Origin
and Host-assigned user session. The verified catalog's Host boot, module ID, source,
version and digest must match the response and the still-selected detail. Async
stale replies, changed identity and lost catalog verification retire the view; an
unreadable manifest cannot query metadata. Static panels and action names,
descriptions, declared effects/callers/task flags are projected with bounded labels;
input/output schemas, examples, runtime payloads and logs are not retained or shown.
These are declarations, not authorization, invocation controls or a claim that a
failed worker can run them. Logs are intentionally deferred: original Host redacts
known secrets but arbitrary module output can still include sensitive user content.

Actual isolated Linux/Xvfb acceptance:
`TALYX_NATIVE_DISPOSABLE_CAPABILITIES=yes TALYX_NATIVE_GUI_BINARY=/path/to/default/release/talyx-native-shell python crates/talyx_native_shell/tests/live_native_capabilities.py NEW_OUTPUT_DIR`.
Original Host and Chart definition (missing Market dependency, no worker/provider),
an actual ready Echo fixture and unreadable installed manifest; real native UI and
original router ingress observe exact selected-definition requests only, no module
actions called, no saved/open workspace mutations. Actual Host shutdown clears
the diagnostic view. This is a native metadata inspection slice, not module
management, raw log access or actual trading/data-provider permissions.

### Saved-state diagnostic in the actual native window (Stage 33)

Original Electron Save runs mounted panel `prepareSave`/settle, captures live
state, saves a snapshot with expected revision, calls module-owned `onSaved`
and rolls back the prior snapshot on persistence failure. Close/exit includes
separate unsaved/deletion/activity confirmation, live-frame flush and teardown.
Native does not yet have those mounted editor/persistence participants or
production cross-store compare-and-swap/commit/recovery admission. It must
never treat a read or existing snapshot as a successful save.

The saved-workspace toolbar now provides **Verify saved state**, explicitly
a read-only diagnostic (one saved Chart panel). Entering it pauses/disposes
only this UI's local Chart observer; original Host refuses a still-active
observer or ordinary window/stream rather than bypassing it. The user
explicitly confirms a read-only check. On the **same actual native
presentation** established by the eframe window, a worker verifies the
Host-derived complete saved Chart inventory, claims its existing separate
read-only module owner and uses Stage 19's real prepare/capture/acknowledge
lifecycle. The two confirmed reads are independently sequenced; no document,
snapshot, token or raw module state is displayed or exported. The result is
point-in-time, never a save, write grant, flush or `onSaved` callback. Scope,
navigation, process/ordinary priority and owner loss retire the result; no
automatic retry, no re-mount and no Host workspace close. Return to the saved
preview to explicitly inspect/mount the Chart again. No new Host route,
writer or module-manager path is introduced.

Test the actual isolated original Host/Chart and deterministic synthetic
Market in private Linux Xvfb:
`TALYX_NATIVE_DISPOSABLE_UI_PREFLIGHT=yes TALYX_NATIVE_GUI_BINARY=/path/to/default/release/talyx-native-shell python crates/talyx_native_shell/tests/live_native_ui_save_preflight.py NEW_OUTPUT_DIR`.
The actual UI starts a Chart observer, pauses it, explicitly confirms, and
uses the same presentation generation for the original Host/worker's two
prepared/confirmed read operations. Actual ordinary Chart stream revocation
retires the result; extra hidden unsaved Chart inventory refuses before
any module operation; snapshot and Chart raw rows unchanged across each
diagnostic. Existing native overwrite, production editing/recovery and
multi-module flush remain off, as do user/workspace, live providers and
macOS/Windows qualification.

### Second-round Stage 34: exact shared Chart pin integration

The Shell dependency and lock now pin
`d104544737c6b0d60ad75fe92e825b7ce8775579` (Chart first-round handoff,
tree `41b1793cdbcba7c1f6415f684b93282764b51e16`, implementation
`22286317dd2c6fd3155a12ffbdc0a4dabcaa14d8`). From the former
`a20ea236` pin the public `ChartScene`/`FeedBatch` contract used by
Shell is unchanged; shared canonical-row conversion reuse is internal to
Chart. No duplicate reducer, painter, benchmark, standalone alert controls
or action implementation is added to Shell. The original Shell Host
and Chart worker, including the native save diagnostic route and ordinary
observer precedence, remain unchanged; no source merge or worker replacement.
One egui-charts package identity remains pinned.

Actual native integration recipe:
`TALYX_NATIVE_DISPOSABLE_LATEST_PIN=yes TALYX_NATIVE_GUI_BINARY=/path/to/default/release/talyx-native-shell python crates/talyx_native_shell/tests/live_native_latest_pin.py NEW_OUTPUT_DIR`
with an isolated original Host/Chart, deterministic copied Market fixture
and private Linux Xvfb. It checks genuine plain-candle stream closed append,
new authenticated observer after real disconnect, ordinary Chart priority,
actual embedded paint and unchanged snapshot/Chart rows. Existing actual
Shell observer reconnect/overlay and Stage 33 read-only save diagnostic
remain the other boundary regressions; independent Chart standalone
algorithm tests are not duplicated.

Next shared API requirement: a Chart-owned **transport-free editor
participant** bound to exact workspace/Chart identity/revision/generation,
pending/dirty typed intents, real settle/prepareSave and complete
PanelState v1 capture, explicit confirmation and exact onSaved/cancel/rollback
acknowledgment. It must not invoke the standalone network action layer from
Shell's read-only observer. Shell owns actual Host authentication, writer
admission, transport, workspace coordination and durable transaction/recovery.
Production write/overwrite remains blocked; no user profile, provider or
macOS/Windows access.

### Second-round Stage 35: shared participant inventory and read-only barrier

Pin exact independently verified Chart
`c15cf376e7a98d58f3ff3433af0e78ba8af507a3`
(tree `019fab326313c0853699563830aefb629fde2168`). Shell now delegates
the inner Chart PanelState v1 parsing, including exact revisions and opaque
state, to Chart's public `PanelState::parse` in registry, existing single
Chart read-only lifecycle, and new outer workspace participant inventory.
Shell owns the module envelope and narrower native route ID constraints;
there is no second Chart parser, action queue or mutation tracker.

The saved-workspace **Review save participants** UI identifies every saved
panel. Missing/non-Chart native participant, unsupported layout/state,
duplicate global Chart identity, incomplete/excess inventory or unverified
worker blocks the entire check. All saved participants are explicitly **not
mounted/settled native editors**. For a valid Chart-only inventory the
user can confirm the read-only original Host complete saved Chart inventory
check, using the same genuine native presentation and after disposing
only that UI's local observer. The original Host derives its own complete
manifest and asks the real worker to verify all saved rows; its exact
receipt must equal the locally parsed globally disjoint inventory.
No module owner/action, flush, adoption, save, onSaved, write lease or
production transaction is invoked. Ordinary stream priority/owner loss
expires the result; multi-module or live editor readiness remains blocked.

Actual isolated Linux/Xvfb test:
`TALYX_NATIVE_DISPOSABLE_PARTICIPANTS=yes TALYX_NATIVE_GUI_BINARY=/path/to/default/release/talyx-native-shell python crates/talyx_native_shell/tests/live_native_participant_inventory.py NEW_OUTPUT_DIR`.
Two real Chart panels/two saved charts, duplicate cross-panel ownership,
mixed Chart+synth Market panel, actual hidden third Chart row and real
ordinary stream. The harness traces only original Host private worker
check result and exact chart revision body (never route secrets); mixed and
duplicate prevents any worker request, hidden row fails actual worker
inventory, exact saved snapshot/Chart rows remain unchanged, and no writer.

**Next API requirement:** actual Host snapshot revision is a 64-hex SHA256
string, not a numeric Chart revision. The Stage 41 ChartPanelParticipant
still uses numeric workspace revision; the forthcoming exact typed opaque
Host revision API must be consumed before constructing real mounted
participants. Per-chart stream epochs differ from stable worker and
presentation identity. No sequential read-only observation can be treated
as simultaneously mounted, settled editable panels. Other module frontend
state/flush hooks are absent, so mixed workspaces are not a safe no-op.
The production multi-store save/rollback/recovery and writer admission
remain disabled.

### Mounted read-only module scope (second-round checkpoint)
The inventory diagnostic can explicitly inspect one saved Chart scope once all
persisted participants are verified. It pauses our observer and uses the same
real eframe presentation and existing `/ws/native-chart-module` authorization.
A single confirmed `read_chart` verifies the exact document identity/revision.
The live diagnostic retains that real module stream and probes its operation
fence using prepare/cancel only (not another committed read), for at most two
minutes per explicit inspection. Freshness expires
and the presentation/module scope is retired on dismiss/navigation, ordinary
window activity, worker or Host loss. Each selected scope has a separate local
mount epoch in its actual presentation; it cannot lend authority to another
mount. The shared pinned Chart `WorkspaceRevision` validates the full saved
Host SHA-256, not a converted numeric revision. It still has **zero** mounted
editor participants; no Chart mutation queue, editor flush, native write token,
or existing workspace save is exposed. Sequential module claims are not
simultaneously mounted editors. The original Host and worker are unchanged.

The opt-in isolated `tests/live_native_mounted_read_scope.py` checks the real
native UI, original Host/Chart/fixture Market, separate scoped module generations,
ordinary priority, worker restart and unchanged stored state. Linux/Xvfb only;
no actual user workspace or external Market provider.

### Actual disposable native editor (second-round, fixture only)

The separate `native_editor_fixture` example is behind the
`fixture-native-editor` Cargo feature. It is **not** part of the default Shell UI
and does not introduce a production writer or a workspace-save endpoint. The
normal Host never installs the fixture editor route. The explicit Python test
harness constructs its own fresh disposable profile, copies the official
Chart worker source with only a private fixture transport, and sends an
ephemeral one-time ticket over the actual native process's inherited stdin
pipe (never argv or a general desktop token). The generic Host module proxy
refuses the private worker editor stream. The Host claim binds an actual
presented window, allowed-origin bridge session, boot, snapshot SHA-256,
official worker PID/digest, exact panel/Chart/drawing/revision and a unique
writer and module generation. Neither the existing observer nor read-only
native module lease is a writer grant.

The feature example uses the pinned Chart Stage43 shared `ChartScene`,
`FeedBatch`, `ChartPanelParticipant`, `DrawingEditorUi` and its borrowed review
view. It forwards actual SDK frames, confirms exactly one reviewed existing
unlocked, unsynced drawing anchor update, and requires both the exact response
and authoritative live document. No generic RPC or retry. The hook into
the original `Charts.commit_resolved`/command reducer and `set` path passes a
typed owner permit; all ordinary writes retain `Store.before_write`. A final
synchronous scoped SQLite CAS and operation identity receipt commit in the
same Chart database transaction. Only the current Chart revision/document
changes; saved fields and Host snapshot bytes remain untouched. Ordinary
admission before dispatch revokes the claim. An already dispatched operation
linearizes at its guarded worker CAS, and loss of the response is unknown
rather than success or permission to retry. Captured identity is not a future
authorization. This is a fixed-inventory, single-Chart experiment, **not** a
general editor, multi-module save, rollback or production recovery mechanism.
The next save coordinator must distinguish the live dirty pre-save image from
the old saved image and retain unresolved outcomes across owner retirement.

Run the protocol/fault oracle (Linux developer fixture; no user data):
```bash
TALYX_NATIVE_DISPOSABLE_EDITOR=yes TALYX_NO_AUTO_LAUNCH=1 \
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_editor_fixture.py
```
The actual native UI gate requires the exact locked feature example binary
and a private Xvfb display:
```bash
cargo build --locked --release --manifest-path crates/talyx_native_shell/Cargo.toml \
  --features fixture-native-editor --example native_editor_fixture
TALYX_NATIVE_DISPOSABLE_EDITOR=yes TALYX_NO_AUTO_LAUNCH=1 \
TALYX_NATIVE_EDITOR_BINARY="$PWD/crates/talyx_native_shell/target/release/examples/native_editor_fixture" \
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_editor_gui.py /tmp/talyx-editor-captures
```
Production native overwrite/save, mixed-module participation, automatic
recovery and Mac/Windows packaging remain disabled/unverified.

### Simultaneously mounted editor slots (disposable fixture checkpoint)
The same opt-in authenticated editor fixture accepts exactly one saved Chart
panel containing **two** distinct existing Charts. The Host validates the full
ordered inventory against its saved snapshot and original Chart manifest;
a single real owner/module/writer generation mounts two independent private
original ChartFlows simultaneously. Each raw SDK frame is wrapped by a bounded
`TEX1` module-generation/slot-index/epoch header, verified by Host and Rust
before decoding the unchanged payload with the shared Chart crate. Unknown
slot, wrong generation/epoch or foreign Chart document retires the entire
fixture; ordinary admission on either peer revokes both. The Rust client
has a bounded 128-event queue and fail-closed retirement.

The actual native fixture renders both independent shared ChartScene instances
and one shared ChartPanelParticipant; both real slots must be current to
review, and the previously constrained one existing anchor update may target
only the approved first Chart. The peer stays immutable. A genuine confirmed
edit permits the shared participant to prepare/capture the complete ordered
panel state, exact current revisions and opaque fields, then cancel locally
while remaining dirty. The fixture does not call Host save, worker save,
onSaved or authorize a workspace write. Worker loss retires both slots and
leaves capture blocked; no reassignment or automatic retry.
The separate durable coordinator remains a future checkpoint.

Run the actual two-slot protocol oracle with the same explicit disposable
environment as above and `tests/live_native_multi_editor_fixture.py`.
For the actual native dual-scene/pointer/capture gate, append `--multi` after the
output directory to `tests/live_native_editor_gui.py`; the same exact feature
example retains single-slot mode when the extra argument is absent.

### Actual native dirty-current save (disposable protocol checkpoint)

The same separate feature example additionally accepts the explicit
`save-fixture` launch mode, enabled only by the in-process disposable Host
ticket. The normal application still exposes no native save handler, and the
ordinary Host never installs this route. A complete two-slot shared
`PreparedPanel` is prepared from actual live editor observations, then the
user must separately click Confirm workspace save. A prepared capture alone
does not mutate any storage.

This protocol distinguishes the live dirty current rows from their previous
saved revision/document and the old exact Host snapshot. The immutable
checksum journal `host/native_dirty_save.py` verifies the prior actual edit
receipt, exact captured ordered revisions/opaque state, full raw before/after
rows and old/new SHA-256 snapshot. The worker performs one actual synchronous
saved-column-only SQLite CAS plus the same-DB save receipt in one transaction.
The real worker event loop remains quiescent for a bounded decision interval,
not merely a Host-side lock; an ordinary peer admission before Host snapshot
replacement revokes the owner and aborts. The Host holds its real workspace
lock, verifies exact old snapshot bytes before the fsynced atomic replacement,
and durably records its decision. Abort restores only the original saved
columns, keeping the live dirty current drawing. The worker terminal receipt,
independent ledger and current/saved raw image are verified; successful
publication shares the original Chart saved-cache and Host saved-metadata
methods. The actual Host re-queries the live worker's saved cache and reloads
the snapshot before returning a scoped terminal result.

The actual native client validates that receipt against its exact prepared
operation, capture sequence, panel digest, captured state and new full saved
hash. Only a committed persisted receipt invokes the shared Chart
`on_verified_saved`; abort invokes local cancel and retains dirty current.
A lost receipt is explicitly unknown and never retries or grants another
write. This is **not** cross-store atomic crash recovery: pending, conflicting
and even terminal startup markers remain quarantined. A killed worker during
the pending saved-column transaction cannot restart automatically into an
unresolved profile. Recovery/reconciliation and terminal release must be
verified separately before any production activation.

Actual disposable protocol oracle:
```bash
TALYX_NATIVE_DISPOSABLE_EDITOR=yes TALYX_NO_AUTO_LAUNCH=1 \
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_dirty_save_fixture.py
```
Actual native save GUI (same locked feature example and private Xvfb):
```bash
TALYX_NATIVE_DISPOSABLE_EDITOR=yes TALYX_NO_AUTO_LAUNCH=1 \
TALYX_NATIVE_EDITOR_BINARY="$PWD/crates/talyx_native_shell/target/release/examples/native_editor_fixture" \
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_dirty_save_gui.py /tmp/native-dirty-save-ui
```

### Explicit dirty-save recovery (disposable Linux checkpoint)

The live coordinator fsyncs replacement data **and the destination parent
directory** for its snapshot, immutable journal and decision markers. This
specialized path requires an existing directory; ordinary unrelated writes
are unchanged. The test observes actual regular-file then directory fsync;
process SIGKILL evidence is not proof of power-loss recovery or Mac/Windows
directory durability.

The new conservative classifier requires the exact historical intent,
independent Host and worker markers, same-Chart-DB receipt, old/new full
snapshot bytes, current/saved raw rows and distinct prior actual edit
receipt. It never infers authorship merely from matching images. The
offline fixture is not an installed recovery route: a fresh mode-0700
synthetic /tmp profile, a separate consumed-once authority bound to its
exact transaction, historical Host/worker PID and creation times, and the
original Host's exclusive OS profile lock are required. Old editor
credentials are not accepted as recovery authority.

* Prepared with old snapshot and absence of a save receipt: no-effect
  abort, preserving dirty current and original saved columns.
* Pending same-DB saved receipt with exact old snapshot: compensate only
  the saved columns in a SQLite transaction, preserving current and
  prior edit receipt; finish exact aborted receipt/markers.
* Snapshot replaced but no durable commit decision (including a recorded
  snapshot phase): **quarantine**, no recovery storage changes.
* Durable committed journal, exact new snapshot and pending saved receipt:
  finalize the same transaction receipt, without repeating the edit or
  replacing the snapshot. Exact terminal retry is idempotent.
* Conflicting raw image, scope, receipt or decision: quarantine without
  altering the snapshot or chart rows.

All terminal states remain fenced. The actual production Host CLI
continues to refuse unresolved **and terminal** profiles. Explicit
crash-safe terminal release, successful ordinary reopening of a reconciled
profile, mixed-module writes and production native saves remain future
checkpoints. No user profile, generic Host routes, automatic recovery
or saved workspace authorization is enabled. A synthetic changed raw
snapshot after stopped processes is a conflict test, not proof of ordinary
admission while quarantined.

Run the actual original Host/official worker process-boundary oracle
(separate child Host, actual OS profile lock, genuine SIGKILL, no GUI changes):
```bash
TALYX_NATIVE_DISPOSABLE_EDITOR=yes TALYX_NO_AUTO_LAUNCH=1 \
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_dirty_recovery_fixture.py
```

### Explicit terminal release and ordinary reopen (disposable checkpoint)

Terminal recovery and release are separate operations. The independent
fixture-only release authority does not reuse the recovery/editor token;
it is consumed once under the same actual HostInstance OS profile lock.
Release requires the exact stopped historical participants, full terminal
journal and decision, same-DB receipt and independent matching markers,
and matching complete raw current/saved state.

The immutable checksum history archive includes the original dirty/save
journal (both full images), exact terminal receipt and decision, full
snapshot/row hashes and separate prior edit receipt hash. It is fsynced
with its parent directory before any active guard is removed. Removal
proceeds in a strict monotonic order: exact terminal SQLite receipt in a
transaction; independent ledger with no sidecars and directory sync;
last Host marker with directory sync. Recovery of a release recognizes
only those prefixes and revalidates the exact archived identity and raw
images. Any ambiguous phase or mismatched data remains fenced. Once all
three guards are absent and the exact archive survives, repeat release
merely identifies the prior completed release and never rewrites a newer
ordinary document or snapshot.

The actual Linux oracle kills the release participant at each of those
four boundaries. Original Host startup remains blocked until the last
guard is removed. It then reopens a released synthetic profile using the
unmodified original Chart module, not the copied private editor route,
checks both Charts and the saved snapshot, and verifies a new ordinary
edit/save through the original complete-inventory callback. In the aborted
case it verifies retained dirty-current versus old-saved state on ordinary
reopen. No production recovery, auto-release route or default native
writer is authorized; this remains a disposable explicit proof, not
power-loss or cross-platform acceptance.

```bash
TALYX_NATIVE_DISPOSABLE_EDITOR=yes TALYX_NO_AUTO_LAUNCH=1 \
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_dirty_release_fixture.py
```

### Actual mixed Chart + Market navigation checkpoint (disposable)

The feature-only mixed editor now mounts two original official Chart flows
and a separate real official Market module with its original declarations,
handlers, storage, and main-panel descriptor. The Market fixture uses only
the deterministic local MockBook/ReplayEgress source, and seeds one
synthetic watchlist via the original API before the save test. The actual
Host authorizes only the fixed bounded original `market.read_source`
list and `market.read_watchlist` list with quotes off for the exact live
presentation, boot, workspace, saved snapshot and separate Market worker
PID/digest. No generic Market RPC, provider call, source settings change,
live quotes, or watchlist mutation is exposed by the native adapter.

The native Market Sources and Watchlists views display those actual read
results. The original Market frontend `module.tsx` exposes local
`captureState`, not a `prepareSave` or `onSaved` callback; this bounded
native adapter preserves the exact original Board state shape and permits
only its local area navigation between data/sources and watchlists. Other
routes, selected IDs, screener/editor state and unrecognized versions are
not claimed or silently accepted. Both local navigation and the complete
shared Chart prepared capture freeze before explicit workspace save
confirmation.

The separate fixture capture validates the entire ordered two-panel
Chart+Market manifest and digest, the independent actual Market read
inventory digest, the exact Market generation throughout admission and
save, and both original Chart current/saved rows. Market navigation is
persisted only in the Host snapshot; the worker handles the same scoped
Chart saved-column transaction and verified receipt. Market logical
SQLite rows and persisted file bytes remain unchanged in the save oracle.
The normal Chart-only preflight remains strict (unknown/other modules
still block), and there is no production native writer or broader
multi-module authorization.

The actual original Host/Chart/Market process-boundary fixture separately
reconciles and releases a committed mixed transaction and reopens both
workers twice with the exact saved navigation, both Chart revisions,
original source/watchlist records and unchanged Market storage, without
re-seeding. The native Xvfb fixture drives physical navigation, anchor
review/confirmation, complete capture and separate workspace save.
This is one bounded module state adapter, not general Market business UI
parity or a claim of Quant/Agent/Developer save hooks.

```bash
TALYX_NATIVE_DISPOSABLE_EDITOR=yes TALYX_NO_AUTO_LAUNCH=1 TALYX_RECORDED_DOM_FIXTURE=yes \
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_mixed_save_fixture.py
TALYX_NATIVE_DISPOSABLE_EDITOR=yes TALYX_NO_AUTO_LAUNCH=1 TALYX_RECORDED_DOM_FIXTURE=yes \
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_mixed_reopen_fixture.py
# Same exact locked native_editor_fixture feature example and private Xvfb:
TALYX_NATIVE_DISPOSABLE_EDITOR=yes TALYX_NO_AUTO_LAUNCH=1 TALYX_RECORDED_DOM_FIXTURE=yes \
TALYX_NATIVE_EDITOR_BINARY="$PWD/crates/talyx_native_shell/target/release/examples/native_editor_fixture" \
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_mixed_save_gui.py /tmp/native-mixed-save-ui
```

### Main native Shell Dock mixed editor and restored preview (explicit fixtures)

The same verified disposable editor controller and Market/Chart presenters
are now shared between the original feature example and the actual native
Shell window. The main Shell opens the real saved v6 workspace through
the original Host, uses the ordinary native Dock grid plus dividers, and
mounts the two module panes at their actual saved geometry. The explicit
editor scope replaces (never competes with) the normal Shell observer and
native owner in that one window. Both Chart slots use the shared Chart
crate; the Market pane uses the exact original read-only list and navigation
capture from the preceding stage.

The feature-only main executable accepts the explicit
`--disposable-mixed-editor DRAWING_ID` only with
`TALYX_NATIVE_DISPOSABLE_EDITOR=yes`, a Host URL, saved snapshot ID, and
the separate fixture's privately piped single-use ticket. The default
binary has no such flag. The Host fixture still owns authority; an actual
ordinary Host will reject the private route. Existing saved scope, actual
visible ordered Chart/Market panels, catalog boot, snapshot revision and
ordinary-window priority are required; leaving/closing the Dock or losing
that scope retires the one-shot controller without remount/retry. The
actual eframe callback, not headless render, starts/presents the actor.
In-flight outcomes without exact receipt remain unknown, and the actual
Host/worker recovery restrictions remain as before.

A newly reopened original Host session instead uses the separate
feature-only `--disposable-mixed-preview` with the same explicit disposable
environment, **no editor ticket**. It restores the exact saved Market
navigation and lists using the existing scoped public non-task read-only
bridge requests to the original Market worker, double-checking snapshot,
boot, PID/digest, ordinary-session state and complete bounded result. It
does not mount an editor, dispatch a write, fetch a provider, or use a stale
saved receipt as authorization. The Chart pane uses the existing original
read-only inventory/one-observer mechanism. The read-only restored Market
pane cannot alter the persisted navigation. No default/main branch writer,
production release, general Market UI parity, or other business-module
save adapter is enabled.

Build the exact feature-only main executable and standalone regression
harness:
```bash
cargo build --locked --release --manifest-path crates/talyx_native_shell/Cargo.toml \
  --features fixture-native-editor --bin talyx-native-shell --example native_editor_fixture
# Actual Host + Xvfb fixture creates saved v6 two-pane layout/private ticket:
TALYX_NATIVE_DISPOSABLE_EDITOR=yes TALYX_NO_AUTO_LAUNCH=1 TALYX_RECORDED_DOM_FIXTURE=yes \
TALYX_NATIVE_SHELL_BINARY="$PWD/crates/talyx_native_shell/target/release/talyx-native-shell" \
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_mixed_save_gui.py /tmp/main-mixed-dock --main-dock
TALYX_NATIVE_DISPOSABLE_EDITOR=yes TALYX_NO_AUTO_LAUNCH=1 TALYX_RECORDED_DOM_FIXTURE=yes \
TALYX_NATIVE_SHELL_BINARY="$PWD/crates/talyx_native_shell/target/release/talyx-native-shell" \
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_mixed_reopen_fixture.py /tmp/main-mixed-reopen
```

The long-lived owner receipt reader now accepts only exact JSON text
receipts, skipping a bounded number of real WebSocket Ping/Pong control
frames and flushing the automatic Pong without advancing owner/module
sequence or retrying an operation. The main Dock oracle exercises actual
Uvicorn-generated Pings every five seconds (fixture-only; production
interval unchanged). A bound/timeout/foreign receipt still retires scope.
A fresh original Market boot can create/rebuild its derived exchange
calendar schedule cache; the reopen oracle identifies and validates only
those original calendar-cache arrays separately, while demanding exact
unchanged Market business files and SQLite rows (including actual
watchlist/source/series data).
The restored Chart observer also uses the original local synthetic history
path, which may update the exact target series pointer's fetched
coverage metadata. The reopen oracle compares the actual before/after
pointer, permits only bounded monotonic expansion of successful fetched
coverage (original `have` denotes a fetched interval, not necessarily data
rows), keeps the exact series revision and immutable Parquet parts/hash/row
counts, and rejects
any other data, source, watchlist or SQLite mutation. This is distinct from
the mixed save itself, which retains the strict original Market storage
comparison; no external source or provider is used.

### Stage 44: original Quant, read-only main Dock

The separate feature `fixture-quant-preview` restores one actual visible
saved `quant.workspace` Dock pane using the existing original Host bridge
and official Quant worker. It requires the explicit loopback Host,
`--open-snapshot`, `--disposable-quant-preview` and
`TALYX_NATIVE_DISPOSABLE_QUANT=yes`. No editor ticket, native window
ownership or Chart observer is created. Default build does not accept
this flag.

Original Quant owns all research computation and persisted objects/runs.
The native pane displays complete bounded workspace-only object inventory
(up to 40 rows). For an existing selected object it requires that exact
ID in the workspace inventory **before** invoking the original
`read_object` summary: that original action resolves by ID, so a foreign
saved reference may not become authority to read or adopt. It checks the
row version, original persisted project digest and complete bounded run
list, then rechecks the same summary. Local list selection is explicitly
not persisted. Unsupported saved run/code/library routes, missing or
foreign objects, incomplete lists, worker/scope changes and ordinary
window precedence fail closed. This is a read-only point-in-time view, not
a mutable Quant workbench, live research kernel or new adoption protocol.

The acceptance fixture uses the original Quant create/update actions only
during explicit disposable setup, then observes the real original Host
router receives during the native view. It expects workspace list,
selected summary, scoped run list, summary recheck, and no extra Quant
calls. Foreign saved references may only list their own workspace;
unsupported route makes no Quant calls. Fresh original Host+Quant reopen
must restore the same saved selection without reseeding or adoption; all
Quant SQLite logical rows, project files and saved snapshot bytes are
compared. There are no provider calls, research runs or user files.

```bash
cargo build --locked --release --manifest-path crates/talyx_native_shell/Cargo.toml \
  --features fixture-quant-preview --bin talyx-native-shell
# Explicit disposable original Host + worker and real X11 native window:
TALYX_NATIVE_DISPOSABLE_QUANT=yes TALYX_NO_AUTO_LAUNCH=1 \
TALYX_NATIVE_SHELL_BINARY="$PWD/crates/talyx_native_shell/target/release/talyx-native-shell" \
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_quant_preview.py /tmp/native-quant
```

Quant's original frontend also uses adoption and kernel/leave lifecycle;
no write/save adapter is registered here. Agent's dynamic action branches
need exact original effect-branch authorization (not the broad action's
union of effects); Developer's document/project reads require separate
scope/privacy handling, and its original prepare-save flush/checkpoint
must not be fabricated. Both remain intentionally unmounted and cannot
be counted as coherent mutable save participants.

### Stage 45: original Agent, metadata-only main Dock

Explicit opt-in `fixture-agent-preview` + `TALYX_NATIVE_DISPOSABLE_AGENT=yes`
+ `--disposable-agent-preview` + loopback Host and exact saved snapshot.
Only one visible saved `agent.chat` pane and Chats route (with optional exact
saved conversation ID) is supported; bots, legacy/foreign copied selections,
message targets and incomplete inventories are refused. Local selection
displays only metadata and never changes persisted panel state. Default
binary does not expose this mode; mixed-editor and Quant fixture flags are
mutually exclusive.

The existing original public Agent `chat.list` returns full conversation
context/active-turn state and may publish a result file. It remains
unchanged. A new narrower `chat.operation.op=list_metadata` branch uses
the same official workspace/chat filtering and 25-row pagination but SQL
projects **only** id, workspaceId, title, kind, pinned, archived, updatedAt.
No card/turn/context/model/settings read or result-file publication occurs.
The operation returns bounded inline data directly. The official generated
contract/TypeScript type declares the exact read effect branch. The native
bridge does not expose a generic dynamic action proxy: it hard-codes
`agent.chat` with exact `list_metadata` and offset zero, verifies the
original deployed effect branch `operation.op` / `{"effects":["read"]}`,
non-task/user caller, original official module generation and exact
saved snapshot/boot before and after. Ordinary window activity is refused
before the Agent call. The decoder rejects file refs, any extra payload
(including active-turn data), duplicate/foreign rows and partial pages.
The shared one-shot metadata scope used by Quant and Agent retires on
module generation, Host, layout or ordinary scope loss, without remount.

The disposable oracle copies exact original official Agent source, uses
original public create/update only during synthetic setup, then reads
actual records without invoking a provider, model, bot, task or message.
A fresh synthetic exchange-rate cache avoids background rate download;
a fixture-only Python audit hook, proven loaded by each actual Agent
worker PID, refuses and records any non-loopback DNS/socket attempt.
The test asserts zero blocked attempts, genuine original router receives
of only `list_metadata`, foreign/unsupported/truncated route refusal,
fresh original Host and worker reopening without reseed, exact unchanged
Agent logical SQLite records, business files and original saved snapshot
bytes. A separate original-store test seeds a synthetic active turn and
private context, then allows SQL reads only of the conversations table
and denies writes: exact metadata only is returned, not the old list's
full active turn/context. No conversation content transport, edit,
automation, provider access, cross-module save or production default
activation is claimed.

```bash
cargo build --locked --release --manifest-path crates/talyx_native_shell/Cargo.toml \
  --features fixture-agent-preview --bin talyx-native-shell
TALYX_NATIVE_DISPOSABLE_AGENT=yes TALYX_NO_AUTO_LAUNCH=1 \
TALYX_NATIVE_SHELL_BINARY="$PWD/crates/talyx_native_shell/target/release/talyx-native-shell" \
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_agent_preview.py /tmp/native-agent
# Original contract generation (uses existing locked web generator):
PYTHONPATH="$PWD/sdk:$PWD" python scripts/contracts/generate.py --check agent
```

### Stage 46: original Developer, saved-reference metadata only

The original Developer project registry is global: `projects.list` enumerates
every registered project, returns root URI/identity/name, and probes roots;
`projects.open` does not bind a project to its calling workspace. A saved
activeProjectId is therefore **not** authority to look up a project name,
registration, availability or path. Even the original `workspace.folder`
read may materialize a missing folder. None of those operations is used
during this native metadata view.

The new original static read-only, user-only
`developer.projects.saved_metadata` takes only exact saved snapshot ID,
full SHA-256 revision and panel ID. It checks the original Host's exact idle
open workspace before loading the snapshot, validates the saved v6 single
visible active Developer panel, strict editor reference state, and a bounded
inventory of structurally matching saved file references. It reloads and
rechecks the same revision and idle scope. It projects only saved project
reference ID, count, active document reference index and explicit
`referenceOnly: true` with exact scope identifiers. It never looks up the
Developer project registry, tests registration/availability or returns file
paths, names, URIs, source, checkpoint or editor buffers. Registered and
unknown IDs have the same response shape and semantics, differing only by
the reference already present in the authorized snapshot. Original project,
document, debug and save actions are unchanged.

The feature-only native `fixture-developer-preview`, explicit loopback Host,
`--open-snapshot`, `--disposable-developer-preview` and
`TALYX_NATIVE_DISPOSABLE_DEVELOPER=yes` reuse the shared single-module
metadata presentation scope and fixed static read. Exact response scope,
project reference, count/index and reference-only shape are checked
against the authorized saved state; extra metadata or scope mismatch is
refused. The native pane shows saved numbered document references and
saved selected reference, not actual live/open document buffers, and
labels registration and availability unverified. No editable project,
file opening, document content, code execution, language/debug service
or save participant is mounted. The default binary does not expose this
flag, and all other disposable fixture modes are mutually exclusive.

The actual disposable oracle registers an empty synthetic project through
original `projects.open` during setup only; actual saved v6 file references
are persisted through the original Host (no opened document buffer).
Original copied/unknown registered-reference cases return reference-only
metadata, wrong workspace/revision/panel/injected projectId/checkpoint
are refused. A fixture-only Python audit hook proves each actual worker
loaded the guard and records/blocks any project-file open or non-loopback
network attempt. The oracle expects zero such attempts, only the fixed
original Developer metadata request per native view, exact unchanged
Developer stored rows/files, synthetic project files and all snapshot
bytes, and fresh original Host/worker reopen without reseed. Pure source
tests verify exact scope before load and changed revision refusal.
This does not make Developer a coherent save participant: original
`prepareSave` must actually save shown documents and checkpoint workbench,
and original `onSaved`/leave lifecycle remain to be integrated.

```bash
cargo build --locked --release --manifest-path crates/talyx_native_shell/Cargo.toml \
  --features fixture-developer-preview --bin talyx-native-shell
TALYX_NATIVE_DISPOSABLE_DEVELOPER=yes TALYX_NO_AUTO_LAUNCH=1 \
TALYX_NATIVE_SHELL_BINARY="$PWD/crates/talyx_native_shell/target/release/talyx-native-shell" \
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_native_shell/tests/live_native_developer_preview.py /tmp/native-developer
PYTHONPATH="$PWD/sdk:$PWD" python scripts/contracts/generate.py --check developer
```

### Stage 47: one-command disposable module demos and second-round handoff

See [second-round acceptance matrix and source-preview recipes](SECOND_ROUND_HANDOFF.md).
The original catalog-only Linux launcher remains the default. Explicit
`--demo chart-market|quant|agent|developer` selects one original-worker
synthetic read-only view in a fresh private profile, never an actual user
workspace or native editor ticket. The launcher builds a locked offline
release executable and uses the original Host with exact reserved loopback
socket, private Host/worker/snapshot identity and normal Origin/session.
Linux owned-worker pidfd cleanup, Python local-only audit and the exact
per-mode scopes are verified by the actual launcher acceptance oracle:
`TALYX_NATIVE_DISPOSABLE_LAUNCHER=yes python crates/talyx_native_shell/tests/live_native_preview_demo_launcher.py NEW_OUTPUT_DIR`
inside a dedicated Linux X11/Xvfb display. The historical
`live_native_preview_launcher.py` tests the default catalog path.
No production package or macOS/Windows GUI acceptance is implied.

### Stage 48 — voluntary native workspace departure barrier (disposable editor)

The authenticated mixed-workspace main Dock now gates voluntary WM close,
header navigation and native workspace-tab close using the actual shared
Chart participant view and exact terminal save receipt. This is Shell
lifecycle policy, not a second edit ledger or Market implementation.
A live dispatched edit/save blocks departure while awaiting the result;
an exact aborted or dirty capture requires an explicit leave-without-save
decision. Unknown/retired scope requires a different explicit acknowledgement.
Stay returns to the current workspace without replaying, saving, discarding,
releasing a journal or changing provider state. A complete verified save
or unstarted editor can close cleanly. Deliberate departure retires the
one-time editor authority; it cannot remount by navigating back. Ordinary
Host priority and real revocation still win; the local dialog cannot
hold an ordinary owner or revive a revoked lease. No Market worker/source,
data provider, Chart algorithm, default production writer or original
Electron save semantics are changed.

Leaving dirty current data is **not** rollback: an original worker may
already contain an edit whose saved columns/snapshot have not advanced.
Leaving after unknown save is **not** safe recovery: existing durable
quarantine markers and saved/current bytes remain authoritative. A forced
process kill, loss of transport, minimize, external ordinary owner, machine
crash or unsupported installed platform is not solved by a voluntary GUI
confirmation. This checkpoint keeps the default writer disabled.

Restored original-worker protocol also exposed a fixture timing race that
the existing reopen test already accounts for: the actual Chart history
read can extend original Market's synthetic source pointer `spans`
(fetched coverage, not additional records) after the initial bars arrive.
The mixed-save test now retains the exact before/after pointer JSON and
checks only that one scope-derived OHLC pointer's bounded, monotonic
`have` coverage expansion. It requires identical revision, Part names
and hashes, row count, bytes, data identity, and every other persisted
file/SQLite row. The actual commit/abort fixtures demonstrated expanded
coverage with the same eight immutable bars; no filtering of database or
part changes and no Market implementation change.

Actual Linux/Xvfb main entry acceptance (not a standalone renderer):
ten separate disposable original-Host/worker windows passed: clean WM
close; three prepared-dirty WM/Home/tab departure requests (Stay kept
the same prepared capture, explicit Leave retained exact dirty current
rows and old snapshot, no save); pending real Chart saved-column receipt
with held Host replacement (second WM close and actual disabled Leave
click could not leave; Stay and resume produced an exact verified commit);
normal commit; exact abort retained dirty current and required explicit
departure; actual Chart worker SIGKILL during saved-only transaction
left the pending fence, no false verified receipt, and explicit unknown
departure; ordinary owner revocation while the dirty departure dialog was
visible; and native navigation retirement followed by ordinary stream.
The editor's one-time authority did not survive departure. The prior
actual crash-recovery/terminal-release fixture was also reopened twice
through original Host/workers, including a fresh read-only Rust main
Dock (restored both saved Chart rows, actual eight synthetic bars and
original saved Market Watchlists navigation; no old editor ticket).
The original local Chart history coverage and startup calendar-cache
changes are separately checked; no business DB/immutable data changes.

The product Rust code and test sources above were built and tested with
the exact pinned Chart 693e876c, Rust 1.101.0, Linux/CPython 3.12 and native
X11/Xvfb. No Mac/Windows GUI, real provider, existing user workspace,
automatic recovery, production writer or installed package was used.

Additional gates completed: 18/18 default and 24/24 combined-fixture
locked optimized Rust tests (11 integration cases ignored in each
configuration); warning-free feature and default Release; 168 original
Python safety/contract tests; actual original mixed protocol 4/4
(commit, abort, stale Market identity, foreign navigation state).
Actual default developer launcher six-case regression also passed:
occupied port untouched, identity deadline cleanup, headless catalog,
normal WM close, actual Host SIGKILL cleanup, and invalid display cleanup.
Its default catalog still starts no business worker. This does not
change the original Electron or production native authority.

### Stage 49 — real Rust recovery decision protocol

See [talyx_workspace_recovery](../talyx_workspace_recovery/README.md).
The actual explicitly disposable recovery/release executor now takes its
recovery decision from the standalone Rust v1 codec/classifier, with the
original Python lock, authorized raw comparisons, CAS, fsync, executor,
startup gate, and ordinary/default Python mode unchanged. No Chart or
Market implementation change and no new production authority. This is
the first replacement of a concrete common workspace recovery protocol
decision, separate from native rendering.

### Stage 50 — actual Rust recovery metadata persistence

See [the Rust persistence boundary](../talyx_workspace_recovery/README.md).
The opt-in original stopped-profile recovery/release executor now invokes
the Rust atomic writer for five authorized metadata file kinds, retains
exact original HostInstance flock ownership even across Python-owner death,
and verifies exact old/new bytes and file + parent-directory fsync. Original
Python continues to own SQLite recovery transactions, snapshot validation,
release deletion prefixes and production/default behavior. This is a real
execution boundary, not merely a parallel diagnostic. No Market, Chart or
production authority change.
