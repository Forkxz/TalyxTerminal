# Native Chart migration — first-round handoff

## What is ready

This is the **independent, opt-in Rust native Chart front end**, not a complete
replacement of the TalyxTerminal Electron application. The existing Python
Chart/Market workers and authenticated loopback Host remain authoritative.
No main-branch merge, production account access, broker orders or changes to
the user's desktop were made by the migration/acceptance fixtures.

| Repository reference | Verified exact revision |
|---|---|
| Original TalyxTerminal 0.4.11 baseline/main | `4f0ef745dbf40682c6007dbd9a4f99c35f49404f` |
| Chart Stage 38 (this handoff's code baseline) | `22286317dd2c6fd3155a12ffbdc0a4dabcaa14d8` |
| Chart Stage 38 tree | `de5aea4de80cdcc2e6cfde0c5fd6f9667df92ccd` |
| Independent Shell Stage 33 | `afe72dc4e8ef63eeeba1cceeef9177e6bb4f13cf` |
| Shell's shared Chart crate pin at that stage | `a20ea23664d81b8cd33c745c2048c8835a435104` |
| egui-charts dependency | `125bae96e92a5720a72c5bd3d6ee35f0c781bd62` |

Branch: `feat/rust-egui-chart`. Source implementation and detailed sequential
acceptance notes are in [README.md](README.md). The exact Stage 38 release
binary on the Linux fixture environment had SHA-256
`c52919ebfc4f47258eea54de75868b87a3a70193df0986c771fc0e7e3379ddf0`.
This digest is evidence for that build, not a portable binary guarantee.

## Functional parity / boundaries

| Area | Implemented and tested | Remaining before full parity |
|---|---|---|
| Native presentation | eframe/egui-charts, canonical streamed OHLCV including forming/closed revisions and split frames, dark/light, viewport/range/latest navigation | Full original toolbar and settings, all interaction shortcuts, platform font/accessibility and desktop acceptance |
| Indicators | Shared series/pane adapter, supported Pine offset, color, OHLC, fills, annotations and text/object families, source-derived fixtures | Full Pine script/catalog/reload/retry editing, all unsupported dynamic/complex object combinations; existing Python Pine remains authoritative |
| Drawing | Local trend/H/V and supported stored shapes/anchors; scoped revision-guarded add/update/delete, explicit review, exact-document stream confirmation | Full drag/style/lock/sync, unsupported drawing types, undo/redo and multi-chart mutation semantics, workspace persistence |
| Projection | Native view of original Kagi/Point & Figure projected rows, exact provenance and no double projection | Other specialized chart types and every projection setting/edge combination |
| Volume / order flow | Original Market fixture-derived footprint delta/profile/value area, imbalance, LRU; estimated liquidation, actual tick-only liquidation profile, order-book heatmap, DOM ladder and precision formatting | Real provider coverage, authorization, live Market routing and latency stress across products, all indicator configuration families |
| Chart interactions | Layout-local shared crosshair/visible ranges and exact time navigation; original Host scoped backfill/latest/view and replay controls with split-drain gating | Full simultaneously authorized multi-chart workspace integration and exact native playback/sync workflow; production Shell is still a guarded observer |
| Alerts | Read-only current workspace alerts plus stored history; explicit single plain-price threshold edit, active/pause/resume, and creation with complete review | General editor (compound/indicator/drawing/watchlist), expiration and channel parity, bulk actions, destructive deletion and log clearing not enabled |
| Persistence / packaging | Existing Electron native preview launcher and loopback scope, Linux isolated native GUI both standalone and Shell | Actual mounted native multi-module prepareSave/onSaved/atomic rollback/recovery, native independent session and production packaging; macOS Apple Silicon and Windows acceptance |

The private Host route inventory remains in `modules/chart/backend/wire.py`.
Native controls intentionally expose only a typed subset. In particular the
original `/alerts/delete` takes `AlertTargetId` rather than a revision-guarded
CAS body; a reviewed stale deletion cannot be made atomic by frontend checks
alone. Do not expose it as if it had that guarantee. Creation likewise has
no client ID/idempotency key: lost HTTP acknowledgement is **unknown**, even
with one matching record, and same-spec repeat dispatch is blocked for the
native process. This is not cross-process exactly-once semantics. User records
were never created or altered by the development fixture.

## Evidence and rerun

- Exact Stage 38: **118 normal optimized locked Rust tests passed**; 5 ignored
  by default (real Host acceptance and benchmark opt-ins).
  Release build and format check passed.
- The original isolated Host/Chart native creation fixture verified HTTP first,
  stream first, lost HTTP acknowledgement, lost stream, and both lost. A sixth
  actual competing same-spec creation showed two independent IDs while the
  native request stayed ambiguous. All durable added alert/pins/drawings rows
  were exact; pre-existing rows/charts remained identical; zero firing.
  Actual Xvfb/eframe key entry, review and confirm resulted in a single real
  scoped Host request and confirmed new ID on the authoritative stream.
- Regression: five original threshold-update fault modes; ten pause/resume
  direction-by-fault cases; six stored-history private-route pages with exact
  original records and cursor. No real provider, notifications or user
  workspaces were touched. History cursor timestamp ties remain an original
  backend limitation, not invented native events.
- Prior milestones verified actual original replay prefix transitions
  (Stage 32 `e3c389a`), high-precision DOM UI (Stage 33 `a20ea236`),
  exact closed-append payload reuse (Stages 34/35 `b86c94b`/`b530fff`),
  real stored history (36 `c869e0a2`), and alert pause/resume (37
  `17ac8a88`). Older detailed acceptance is in README. Benchmarks were
  synthetic CPU headless paired measurements, not macOS/Windows GPU or
  Electron throughput comparisons. Do not add different isolated
  performance metrics into a single application speedup.

Run from repository root, with Rust matching Cargo.toml and original
Host/PyneCore fixture dependencies:

```sh
cargo fmt --all --check --manifest-path crates/talyx_chart_native/Cargo.toml
cargo build --release --locked --manifest-path crates/talyx_chart_native/Cargo.toml
cargo test --release --locked --manifest-path crates/talyx_chart_native/Cargo.toml
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_chart_native/tests/verify_live_alert_reconciliation.py
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_chart_native/tests/verify_live_alert_reconciliation.py --state
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_chart_native/tests/verify_live_alert_reconciliation.py --create
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_chart_native/tests/verify_live_alert_history.py
```

GUI opt-ins use the actual release binary, private authenticated Xvfb and
synthetic fixture; see the test scripts' `--capture` and `--proof` parameters.
No real credential/session is embedded. Linux verified only; platform
packaging/signed builds and Mac/Windows runs remain separate gates.

## No duplicate Shell/Chart work

Ownership is explicit: **Chart** owns canonical feed/reducer and scene,
chart rendering, Pine presentation, projections, footprints/DOM/orderflow,
crosshair and layout-local range/alert logic. **Shell** owns Home/Windows,
Dockview layout, workspace authentication/session/restore lifecycle, and
mounting exact versions of Chart's shared public APIs. The original backend
retains data, alert evaluation, and transaction authority.

At the code baselines listed above, exact GitHub comparison against main
returned 150 Chart changed paths and 72 Shell changed paths (38 and 34
commits ahead respectively, neither behind). There is **one** intersecting
path: `modules/chart/backend/wire.py`. Three-way source inspection established
that its changes are disjoint:

- Chart adds only `profileWindow` to generic indicator extras and
  `IndicatorItem`.
- Shell adds `NativeSavedChart`, `NativeSaveCheck` and the private
  `/charts/native-save-check` read-only diagnostic route.

An isolated three-way merge-file of these three exact file versions returned
no conflicts and the combined Python source compiled. This is a **textual
compatibility check**, not a repository merge or combined integration
acceptance. Both hunks must survive eventual integration; neither branch
should overwrite the other's copy. No duplicate implementation was
found in the shared file. This path check alone does not prove semantic
non-overlap; the shared-crate boundary remains the integration guard.

## Highest-value next gates

1. **Shared component integration:** design the transport-free controller /
   view boundary so Shell uses a newer pinned Chart shared crate for rendering
   and interaction, without reimplementing Chart reducers, alert controls or
   geometry. Existing Shell observer remains read-only until separately
   authorized production endpoint semantics are proven.
2. **Real workspace lifecycle:** prove authenticated mounted-module
   participant capture/flush, CAS admission, independent confirmations,
   failure rollback/recovery across stores, and ordinary Electron ownership
   precedence in original isolated Host/worker tests. The Stage 33 Shell
   diagnostic is intentionally read-only; it is not a production save.
3. **Real live data and cross-platform parity:** verify Market delivery and
   software performance on actual supported market sources
   under separately authorized scope, then Mac Apple Silicon/Windows native
   UI and packaging. Retain original frontend as default until all
   acceptance gates are met.
4. **Remaining editing functionality:** migrate broad indicator/drawing/alert
   editor features from the original contracts, one scoped action at a time;
   require backend consistency contracts before destructive/bulk actions.
   Real user data, notifications, and broker order submission are outside
   the migration acceptance harness.

The branch is suitable for continued development and a disposable opt-in
preview. Do not describe it as a completed Electron replacement, do not
merge either migration branch automatically, and do not duplicate Chart
logic in Shell.

## Persisted Chart configuration integration boundary

Consume the shared `chart_configuration::{Editor, Change, Review, Sent}`
with existing `controls::Action::CommitChartConfiguration`. Each mounted
Chart owner has its own Editor; pass actual original owner availability and
busy state to `show`, and include all competing Chart editors/operations and
`!chart_configuration::no_local_geometry(&scene.chart)` in busy admission.
Do not emit another chart type/timeframe request or maintain a local document.
Call `sent` only after the original action is admitted; route the exact
receipt to `receive` and current authoritative Feed to `observe`. Observe
while the UI is closed as well. `capture_blocked()` must participate in both
prepare and capture of the exact mounted owner; configuration drafts/reviews
and dispatched/unknown outcomes block other Chart mutations and saving.
Use `retire_owner()` only after the embedding's actual authorized revocation,
and inherit `DispatchedUnknown` into the replacement owner via
`inherit_retirement`. Do not erase unknown dispatch by a UI close, new
connection or unrelated response. Shell retains actual workspace lifecycle,
permissions and ownership; its existing participant/lifecycle gates still
apply. The shared Scene applies original scale/precision; Feed retains
ordinary same canonical rows and retires true changed series. No changes to
Shell or Market, original Host endpoints, provider, alert authority or
workspace writer are required. Integrate by an explicit tested Chart pin
in the next Shell product gate; the current Shell package pin is unchanged.
