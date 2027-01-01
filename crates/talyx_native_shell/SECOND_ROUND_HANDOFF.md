# TALYX native Shell — second-round acceptance and developer preview

**Baseline:** independent Shell branch `feat/rust-egui-shell`, Stage 46
`60b910684e8f1cf5bcfa29bce5430435358a0717`, tree
`baea3a7f9fbc173180aa4bdc3b5a17ff2a4f6d67`, plus this Stage 47
developer-preview launcher checkpoint. Original Electron `main`
`4f0ef745dbf40682c6007dbd9a4f99c35f49404f` remains unchanged.
The shared standalone Chart implementation is pinned exactly
`693e876c82f1b8c85438c0e3f62ab059f747f140`, egui-charts
`125bae96e92a5720a72c5bd3d6ee35f0c781bd62`, eframe 0.37.0.
[First-round handoff](HANDOFF.md) is historical; [detailed evidence](README.md)
retains the incremental test and implementation boundaries.

**This is an explicitly disposable developer preview, not a production
Electron replacement.** The main native window can render all five
official business module types with original worker-backed slices, but
only the Chart+Market isolated fixture has an experimental precise edit/save/
recovery lifecycle. Quant, Agent and Developer metadata previews are not
mutable workspace participants. The four mutually exclusive demo modes are
not one simultaneous live five-plugin Dock, and ordinary non-fixture Shell
connections are not inherently read-only (explicit scratch/rename actions
can write). Do not use an actual user profile or
connect real brokers, providers, models, automation, code execution or
production workspaces to these fixtures.

## Usable Linux source preview

From this repository checkout, with its original Host Python dependencies
already installed in a **separate developer environment** (including
`psutil` for owned demo worker tracking), Rust >=1.95
(tested 1.101.0), Linux pidfd support, OpenGL and the pinned Cargo cache.
Actual acceptance used X11/Xvfb; Wayland is a source/runtime option, not
a verified graphical acceptance target:

```sh
# Safe default catalog-only native main window (no business workers started).
python scripts/native_shell_preview.py --confirm-disposable

# Four separate real synthetic demos. Start one, close it, select another:
python scripts/native_shell_preview.py --confirm-disposable --demo chart-market
python scripts/native_shell_preview.py --confirm-disposable --demo quant
python scripts/native_shell_preview.py --confirm-disposable --demo agent
python scripts/native_shell_preview.py --confirm-disposable --demo developer

# No GUI; real original Host/worker/snapshot catalog handshake and cleanup.
python scripts/native_shell_preview.py --confirm-disposable --demo developer --check-only
# Optional fresh evidence file: refuses overwrite, contains synthetic identity.
python scripts/native_shell_preview.py --confirm-disposable --demo quant --report preview-result.json
```

Each mode reserves a new kernel IPv4 loopback socket before any build,
builds the exact locked native release binary offline, creates a new
owner-private temporary profile and separate HOME/XDG paths, and launches
the original Python Host using `HostConfig`, `HostInstance`,
`HostServer(create_app(host), port, origin)` and its actual inherited
socket. The default remains catalog-only. Demo modes copy only necessary
original official worker source into the disposable profile; Chart and
Quant require the existing deterministic local Market source fixture.
The original worker-owned public actions create synthetic records during
setup. Chart setup saves the initial synthetic chart through its original
private onSaved route *inside the owned Host process*; no native editor
ticket, editor fixture routes, broker token or general action proxy is
installed/exposed. A private pipe reports actual Host instance/PID/port,
selected saved snapshot SHA and original module worker PIDs; health and
native existing Origin/session catalog handshake must agree. The frozen
binary then opens only the exact saved scope and corresponding existing
read-only flag.

| Demo | Explicit Cargo fixture feature | User-visible action |
|---|---|---|
| catalog (default) | none / `--no-default-features` | Home, catalog, Workspaces; modules stopped |
| chart-market | `fixture-native-editor` (only its read-only preview route/flag; no editor authority) | Actual saved Chart inventory, click Open to view local synthetic bars; Market sources/watchlist metadata |
| quant | `fixture-quant-preview` | Actual synthetic research objects, saved summary/version and local selection |
| agent | `fixture-agent-preview` | Actual conversation titles/pinned/archived metadata, local selection only |
| developer | `fixture-developer-preview` | Numbered saved document references and active reference, explicitly unverified project registration |

For all modes close the native window to stop owned children and remove
the private data directory. No arbitrary profile, Host URL or existing
saved user workspace can be supplied to the launcher; no broad desktop
bearer and no provider/API credentials inherited into the child. Python
socket/DNS audit guard refuses non-loopback connection attempts in demo
Host/workers and refuses project-file open in Developer demo; this is
**not an OS sandbox** or a guarantee for arbitrary native extensions.
On Linux the launcher observes only descendants of its actual Host child
and uses Linux pidfd identity handles for exact worker-exit cleanup.
Original SDK workers normally exit on Host connection EOF. Startup timeout,
occupied port, invalid display, Host kill and normal close are explicitly
tested; SIGKILL of the launcher itself or machine power loss cannot
guarantee GUI/profile deletion. No durable production release activation.

## Current native acceptance matrix versus Electron

| Original surface | Exact native verified slice | Remaining work / explicit limit |
|---|---|---|
| Home / Workspaces / Community | True eframe main, saved v6 catalog, clocks/theme, nested Dock layouts, resize/tab preview, module metadata and attention/refusal. Stage30 developer launcher with original Host. | Full Electron window/tray/update/notification/accessibility/font/animated WebGL parity, complete multi-window/save/close lifecycle and catalog/install operations. |
| Host and window/session | Original FastAPI/Uvicorn Host retained; exact boot/snapshot/worker session and observer generation, ordinary owner priority, no broad desktop credential. Shared one-shot saved metadata scope for Quant/Agent/Developer. | Production native desktop ownership and authenticated full module lifecycle, durable cross-window state, all browser/desktop trust scopes; no native Host rewrite in this branch. |
| Chart 0.3 | Shared pinned ChartScene/FeedBatch and Chart participant/review, original Chart worker. In isolated Main Dock actual native drawing edit and dual mounted slots, exact ack/authoritative feed and confirmed save. Prior specialized projections, plots and read-only recorded orderflow integrations. | Native default write remains off; full indicator/editor/alert action/replay/provider/live orderflow and multi-window parity not implied by standalone Chart features. No automatic alert execution or production editor grant. |
| Market 2.1 | Actual original worker with deterministic synthetic source, source/watchlist reads and local navigation capture; mixed Chart+Market scoped save/reopen fixture, no live data providers. | Full quotes/screeners/calendar/live provider auth/orderflow/recording/actions and production trading integration. Trade is not an implemented official sixth module. |
| Quant 1.1 | Stage44 `9f0ebb29`: exact workspace object list before any ID-only summary read, version/projectDigest, bounded original run inventory, true local selection and fresh Host restore. | No adoption, research computation, backtesting/factors/Plotly editor execution, kernel, run/code/library or write/save participant. |
| Agent 2.0 | Stage45 `85849d0`: new original narrow `chat.list_metadata` branch, exact read effect, SQL projection only titles/IDs/pinned/archived/updatedAt, real native selection and reopen. No active-turn/context/card/provider access, no result-file side effect. | No actual chat messages/send/model/provider/tools/tasks/automation/bots/routines/settings/memory/editor or mutable save participant. |
| Developer 2.0 | Stage46 `60b9106`: original scoped `projects.saved_metadata` only from exact saved single active panel, reference ID, bounded count/active index; no global registry/name/availability/path/file access, unknown and copied references explicitly unverified. | No actual source tree, file paths/editor/Monaco buffers, language/debug engine, project/module execution or prepareSave/saveShown/checkpoint/onSaved participant. Global registry is not workspace ownership. |
| Multi-module edit/save/recovery | Stage37 `d2d85b5` original scoped edit; Stage38 `e348cba` dual Chart; Stage39 `d9881385` explicit save/abort; Stage40 `63ac60d` actual Host/worker kill recovery; Stage41 `cbd71d1` exact fixture terminal release and ordinary reopen; Stage42 `c94a2b0` Chart+Market capture; Stage43 `185ce5c` real native main Dock. | All **lab only**, disposable explicitly authenticated scope, no automatic production writer, no unknown commit replay. Cross-store ambiguity quarantines, Linux SIGKILL is process recovery not power-loss signoff. No generalized Quant/Agent/Developer prepare/settle/capture/onSaved, no all-module workspace overwrite. |
| Distribution/install | Stage30 and Stage47 Linux developer source preview, locked Rust build and real GUI. | No production Linux package/locked Python runtime, macOS Apple Silicon / Windows native GUI acceptance or installer signing/update/rollback. Original Electron installers unchanged. |

Chart algorithms, widgets, data reduction, drawing/replay/alert logic remain
owned once by the standalone shared Rust Chart crate. Shell owns Dock,
outer lifecycle, Host integration, exact scope and packaging. Original
Python Host and module workers remain the authority. Do not copy Chart
algorithms or substitute mock data for actual business behavior. The
synthetic fixture's data is labeled, local and deterministic.

## Reproducible build and platform boundaries

Use the repository's normal [development instructions](../../docs/development.md)
and exact `Cargo.lock` / `uv.lock`. The Linux verified environment used
CPython 3.12 plus provisioned developer dependencies; `uv.lock` targets
CPython 3.13 on Apple Silicon macOS and Windows AMD64. Linux is not claimed
to be the upstream officially locked Python distribution. The original
Market/Chart worker test on Linux requires the repository's portable
patched PyneCore source compatibility; the original pinned Windows/macOS
native wheel is **not** a Linux binary wheel. Do not install mismatched
native wheels on a user's computer. This repository source launcher
installs nothing automatically and uses Cargo offline; prefetch exact
public dependencies separately in an authorized developer environment.

The original Host production entry remains `python -m host` with
`--data-dir`, `--user-dir`, `--port`, `--ui-url`, optional `--web-dist`
and actual desktop arguments as in `host/__main__.py`. Do **not** run its
ordinary defaults to test these fixtures, because they may start real
business modules/read an existing profile. Use the private Linux source
launcher commands above. It passes explicit private data and user directories
(`HostConfig(data_dir=..., user_dir=...)`), exact own loopback Origin and an
explicit checkout SDK/source Python import path rather than inherited user
PYTHONPATH. It supplies a new profile, MemorySecrets, no
desktop token, disabled desktop update/signal listener, explicit selected
module set and exact loopback Origin.

Offline native binary only (no Host or fixture authorization):
```sh
cargo build --release --locked --offline --no-default-features \
  --manifest-path crates/talyx_native_shell/Cargo.toml --bin talyx-native-shell
```

This checkpoint verifies a Linux source checkout, not a separately clean
extraction/bundled installer or self-contained portable runtime. Clone the
exact committed branch and provision its dependencies before reproducing
the launcher.

On macOS (arm64) or Windows (x86_64), this Cargo command is a **source build
recipe, not a verified preview package**. Provision the normal upstream
OS SDK/compiler and official CPython 3.13 runtime/wheels, not the Linux
compatibility environment. Windows executable is `talyx-native-shell.exe`;
macOS executable is not a signed .app. The Linux fixture launcher uses
pidfds/loopback fd inheritance and intentionally refuses other platforms.
Future packaging must implement platform-specific process/credential/data
ownership, actual signed GUI startup/teardown, old Electron integration
and update rollback before distribution. No new paid CI, user Mac changes,
cross-platform claim or installer rollout.

## Next-round acceptance gates

1. Actual macOS/Windows disposable source build and GUI, exact official
   Python environment; only authorized existing free runners/dev devices.
2. Production-native authenticated window/module lifecycle security
   design with no private fixture-route leak. Gate production save by
   explicit user authority and true module participants; keep ambiguity
   quarantined, verify recovery under independent ordinary changes.
3. Functional Market/Quant/Agent/Developer parity incrementally, with
   module owners defining genuine prepare/settle/capture/commit/cancel/
   onSaved and data contracts; no fabricated metadata completeness or
   write/automation execution. Shared Chart pin upgrades separately.
4. Only then packaging/install/update plus original Host/Kernel/SDK
   replacement decisions. Native UI is not evidence that original Host
   or business computation has been rewritten in Rust.

## Stage 47 actual acceptance evidence

The user-facing launcher itself, not a separate fixture-only window harness,
was executed in Linux/Xvfb from the exact source checkout. The actual
Developer `--check-only` mode passed; actual Chart+Market, Quant, Agent and
Developer demo windows each passed normal launch, original Host health and
session verification, real pane rendering, and normal quit. Real Chart
inventory Open triggered the existing read-only original Chart stream and
120 synthetic closed bars alongside the original Market watchlist. Quant
and Agent physical local selection kept the saved selection unchanged;
Developer displayed only the authorized reference count/index and
unverified registration. Each allowed session used the actual Host Origin;
wrong/absent Origin received 403. All four modes' own Host/worker descendants
exited and temporary profiles were removed, with no blocked network or
project-open audit events (no attempted egress/project access in these
synthetic demos).

Failure gates passed on actual launcher workflow: occupied port was never
contacted; a 1ms Host identity deadline expired and the started owned worker
was cleaned; the actual Agent Host was SIGKILLed during the native preview
and the exact owned worker handle exited; invalid X11 display failed the
native window and cleaned the private Host and worker. Existing default
catalog-only launcher six-case regression also passed (foreign occupied
port, 1ms deadline, headless catalog, genuine normal window quit,
actual Host crash, invalid display), with no business worker PID in the
default. Linux source only, CPython 3.12, actual X11 native window; no Mac/
Windows or independently packaged clean-extraction claim. The detailed
actual JSON reports contain exact binary/lock hashes, original identity
and cleanup/audit records. No chart algorithm suite is duplicated.
