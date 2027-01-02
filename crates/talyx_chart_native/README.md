# Talyx native Chart — first-round milestones 1–38

Start with the [first-round handoff and parity matrix](HANDOFF.md).

This is the opt-in native Chart front end for the existing Talyx module. It is
implemented in Rust (eframe/egui + egui-charts), not in a browser/webview.
It intentionally coexists with the existing Chart while feature parity is
established. The baseline is TalyxTerminal 0.4.11, `4f0ef745`, and the chart
library is pinned to `userFRM/egui-charts@125bae96e92a5720a72c5bd3d6ee35f0c781bd62`
(0.3.0-alpha.2). The existing Python Chart/Market backend stays authoritative.

## Run it

Rust 1.95 or later, a desktop with an OpenGL-capable window system:

```sh
cargo build --release --locked --manifest-path crates/talyx_chart_native/Cargo.toml
cargo run --locked --manifest-path crates/talyx_chart_native/Cargo.toml -- \
  --fixture crates/talyx_chart_native/tests/fixtures/demo.ndjson
```

The fixture is deterministic **synthetic** market data, clearly identified
as offline. To exercise the same widget without a display server:

```sh
cargo run --locked --manifest-path crates/talyx_chart_native/Cargo.toml -- \
  --headless-fixture crates/talyx_chart_native/tests/fixtures/demo.ndjson
cargo test --locked --manifest-path crates/talyx_chart_native/Cargo.toml
```

After building the release binary, rebuild the existing Electron desktop and
web frontend normally. Open an existing Chart panel, then use **Native Chart
preview** on its toolbar. This opens a separate native window with the same
chart ID and live data source. The original Chart continues to work. The
preview can also be started by a developer with an already-authorized
window's session supplied as the `TALYX_WINDOW_SESSION` environment variable:

```text
talyx-chart-native --live http://127.0.0.1:<host-port> <workspace-id> <chart-id>
```

Never put a session in the command line, fixtures, logs or source code.
The launcher resolves one fixed release executable from the local checkout,
validates the IDs, and uses the existing trusted desktop IPC and loopback
Host. No arbitrary executable or remote host is accepted. Auth remains
enforced by Host's existing private route. The preview is read-only by default; users may explicitly enable shared chart history/replay controls, which modify only that open chart's runtime feed. It never submits broker orders. A separate, disabled-by-default opt-in allows a completed local drawing to be appended to the current Chart document. The user reviews and confirms the exact add at the active document revision; a stale revision or changed drawing/group blocks sending. Workspace save remains separate. Stored drawings are canvas-read-only by default; explicit anchor edits and removal have a separate opt-in and review. No automatic retry follows a conflict or uncertain response.
Release packaging and independent native workspace/session creation are
future milestones.

To add a local drawing in a live native preview, create a Trend, H-line or
V-line, enable **Allow explicit new drawing additions**, pick the local
drawing, click **Review add**, then **Confirm add to Chart**. Only one
`drawing.add` is posted with the exact `baseRevision` and no peer-chart IDs.
Review is invalidated if the document revision, drawing group or local
geometry/style changes. The local preview is removed only when the stream
shows the added unique drawing ID and the local drawing has not changed.
On conflict/transport failure it remains visible; never automatically
repeat the same request. This updates the open Chart document, not the
saved workspace snapshot. The original web Chart can still save it normally.

For an existing supported stored price-pane drawing, enable **Allow explicit
stored drawing edits**, select the record, and edit its UTC epoch-millisecond
anchors and prices (the current UTC date/time is displayed). **Review anchor
update** sends only `drawing.update` with `patch.points` after confirmation;
**Review removal** sends only `drawing.delete` after confirmation. Locked,
hidden, synced, unsupported, other-pane and out-of-timeframe records cannot
be edited here. The selection and review bind to the exact chart, group,
record and revision; reconnect invalidates unsent reviews even if the next
document has the same revision. The server's response alone does not confirm
success; the stream must show a newer exact document state. No other record
or field is rewritten; no peer IDs, workspace save, bulk replace or retry.
The original canvas remains read-only for these controls; pointer-drag editing,
full style/visibility/lock controls and sync parity remain future work.
Removal may affect drawing-based alerts under the original backend rules.

Optional reproducible image capture on Linux Mesa/EGL (actual app paint,
no desktop display or mock image):

```sh
LIBGL_ALWAYS_SOFTWARE=1 cargo run --locked --features headless-capture \
  --manifest-path crates/talyx_chart_native/Cargo.toml -- \
  --capture-fixture crates/talyx_chart_native/tests/fixtures/demo.ndjson chart.png
```

Append `light` for a light screenshot, or `stored-editor` to capture the real stored drawing editor with synthetic data and Host actions disabled. This is a Linux-only opt-in feature;
the default app and cross-platform builds do not load EGL manually.

## Architecture

```
Talyx Market / Chart Python backend
    └── Host private /m/chart/streams/chart/{chartId}
         ├── Existing Electron Chart (unchanged default)
         └── Native Rust WebSocket worker (read-only, bounded queue)
              └── typed Chart wire messages (UTC ms)
                   └── Talyx Feed reducer (canonical closed + forming bars)
                        └── egui-charts renderer adapter
                             └── native egui toolbar, chart and local tools
```

| Capability | Current status |
|---|---|
| Existing Chart document, live binary/text stream, explicit end, retry | Native transport + typed reducer, transient server restarts reconnect from a new replace |
| History replace/split/append/splice; corrected last bar; delayed close; separate forming update | Implemented and tested |
| 50,000 closed bar bound and one forming bar; UTC millisecond timestamps | Implemented and tested |
| Candles, OHLC, hollow, line, area, HLC, step and other standard document styles | Native renderer |
| Pan/zoom/crosshair, latest view, dark/light, price precision | Native widget and controls |
| SMA20, EMA50, RSI14, BB20 and basic trend/horizontal/vertical/Fibonacci editing tools | Local preview; explicit version-guarded append for supported local price-pane line/rectangle drawings; Fibonacci stays local |
| Committed drawings | Canvas preview of trend/ray/extended line, horizontal/vertical/cross line and rectangle, exact UTC anchors/basic styles/visibility; explicit revision-guarded anchor update and single removal on unlocked, unsynced visible supported price-pane records |
| Heikin-Ashi/brick/Kagi/P&F/range | 36 golden replace/splice cases from the original six Python projections preserve display rows exactly; native Kagi and P&F geometry; other types use backend candle rows |
| Backend replay/status/delay | Read/display state; explicit native replay start/step/stop + incoming navigation events; ignore racing live forming ticks during replay |
| History backfill/return to live and visible range | Explicit opt-in fixed Host routes, debounce visible time range, older/newer 500 bars, no redirects/proxies or retries; exact date backfill/edge margin not yet migrated |
| Multi-chart layout and synchronized crosshairs | Pending (existing web continues to provide these) |
| Backend Python/PyneCore numeric outputs; comparison prices; basic panes | Native line, step, area and their broken variants via native custom-data geometry, native histogram/columns and point/step markers; dynamic colors, exact UTC logical gaps, indicator errors, visibility, scale side/mode and pane separation |
| Pine hline and fill | Real native price lines (no axis tag), plot-to-plot/level bands with aligned in-window offsets and target show-last, dynamic colors including per-row na/gradient top color, explicit whitespace and fillgaps, crossing-safe polygons below plots, pane lifecycle and real patched PyneCore golden |
| Pine line/step/area families | Continuous variants bridge missing numeric values; linebr/steplinebr/areabr break at absent values or nonadjacent logical rows; isolated broken points, destination colors, explicit na, dynamic gradient areas and clipped areabr histbase; real worker golden for all six modes |
| Pine circles, cross and stepline_diamond | Source-faithful circle point markers (both circles and cross), step plus round points, per-row colors and NA, zero-width marker suppression and real worker golden |
| Pine logical offsets, show-last and trackprice | Native source-window curves/columns, clipped negative offset and in-window positive offset, explicit pending future slots, terminal price tracking, native raw percent and signed compact volume readouts |
| Stacked / mirrored indicators | Original native liquidation flow fixture; raw peer same source row, add then invert, hidden peer unstack, stacked tag suppression, draw order and inverted absolute compact volume |
| Pine plotshape, plotchar, plotarrow | Native main/force-overlay and first local histogram/columns or OHLC host annotations; actual worker dynamic colors, source show-last and offsets, text, direction and absolute prices; unsupported local anchors pending |
| Pine plotcandle and plotbar | Native candle/OHLC series from four actual worker columns; source show-last, offsets, dynamic/static body/ wick/ border colors, NA whitespace and price-pane layering |
| Pine bgcolor and barcolor | Native pane-owned layered backgrounds and price-bar paint in candle/bars/hollow modes; actual source color calls, logical offsets and later-provider order; no canonical price mutation |
| Pine script line and box objects | Actual worker snapshots + ordered id deltas, bar-index shift/trim, in-window time anchors, native read-only primitives on main/force-overlay and known local series |
| Remaining rich Pine plots (future offset session projection, labels, polylines, linefills, tables), profile/heatmap | Pending and counted; not silently recast as ordinary lines |
| Order flow/DOM/footprint/heatmap, alerts, workspace save, Agent action parity | Pending; existing web remains the production path |

Null volume remains null in the Talyx domain data and in the render-bar
payload. The upstream widget requires finite positive/zero volume, so a
missing value uses zero **only as a rendering placeholder**, never a
measured volume; volume-dependent studies are not presented as valid.
There is no double transformation of already-projected Talyx bars.
At every new subscription/reconnect, the renderer waits for a fresh
`replace`; stale data are not merged into a new stream. Malformed frames
are rejected atomically. Existing live WebSocket traffic is read from a
bounded queue, coalesced per UI frame, and same-time provisional updates
can merge one renderer bar rather than copying the whole history.

## Validation

In the cloud Linux workspace, Rust 1.101 installed locally:

- `cargo check --locked` and 27 Rust regression tests passed, including a local
  authenticated-route-shaped WebSocket server test, null-volume projected
  rows, headless egui rendering, revisions, reconnect, 50k retention, backend-computed series alignment, separate native panes and null gaps, authenticated-route-shaped HTTP controls, redirect refusal, original Python projection golden frames, replay race, drawing UTC anchors, reconnect after a transient server end, revision/group/geometry guard, exactly one HTTP drawing.add under 409 conflict, and colored histogram/step/area/na gap mapping. The actual Python ChartCommit and apply contract (append, anchor update, single removal) are independently verified with `PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/verify_drawing_contract.py` from repo root; unrelated records/non-anchor fields remain exact and duplicate IDs are rejected. The actual isolated ChartApp private HTTP routes and WebSocket stream were also validated with `PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/verify_stored_chart_runtime.py` using the repo FakeMarket and temporary storage: add, exact patch, stale revision HTTP 409, removal and unchanged peer. This is not production Host auth or live market data.
- `--headless-fixture`: 220 bars, 1032 paint shapes on the first full frame; the synthetic fixture exercises SMA, RSI and synthetic MACD (including dynamic histogram, step signal) in separate panes, comparison on the left scale and two saved drawing previews. A 1440×900 PNG was generated by Mesa llvmpipe using real egui_glow painting.
- Existing web and desktop TypeScript checks passed.
- Desktop suite: 24 pass/1 skip/1 fail (26 total), including both new native
  launcher tests passing. The exact existing Windows installer test also
  fails on an independent unmodified baseline checkout (22 pass/1 skip/
  1 fail, 24 total). That unrelated failure is not hidden or modified.

The additional `tests/fixtures/pine_rich_golden.ndjson` is generated by the
original Talyx worker from the repo-patched PyneCore 6.10.7-8talyx and synthetic
bars, not hand-written expected values. It includes the original RSI with
70/50/30 horizontal lines and 70–30 fill, plus a small conditional colored band
with missing values and crossings. Linux used the hash-verified bundled
Windows wheel's pure-Python modules (without any foreign native binaries);
the public unpatched package lacks Talyx's runner_context and cannot replace
that worker. Reproduce with the platform's patched dependencies:
```sh
PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_pine_rich_golden.py
cargo run --locked --features headless-capture --manifest-path crates/talyx_chart_native/Cargo.toml -- \
  --capture-fixture crates/talyx_chart_native/tests/fixtures/pine_rich_golden.ndjson rich.png
```
The geometry and reducer tests exercise exact input bounds, destination-row
color, crossing splits, no-fill na, gap bridging, no extra axis tags and removal
on visibility changes. The added custom fill series contributes its actual two
bounds to autoscale. Hlines use real native PriceLine handles; a subpane anchor
series supplies that pane's range and has no last-value tag. Native legend
presentation for those auxiliary series is still a parity detail. Future offset slots and special no-scale placement remain pending, not silently approximated.

The additional `tests/fixtures/pine_curve_golden.ndjson` contains four actual
patched-PyneCore synthetic indicator streams with all six curve modes, real
NA rows and dynamic color rows, using the same isolated pure-Python fallback.
The native custom-data renderer uses finite price values/UTC logical keys
only, exact discontinuities and crossing-safe histbase fill. Ordinary lines,
steps and dynamic area gradients bridge missing numeric rows; explicit
color=na remains numeric but draws clear. The broken variants use the original
destination-row colors, true horizontal-then-vertical steps, isolated dots,
and clipped base, with dash geometry clipped before tessellation for long
gaps. Tests cover update and style-override guards, and projected sub-minute
display timestamps remain distinct. The native gradient raster and legend
layout are not yet pixel-identical to Lightweight Charts.
```sh
PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_pine_curve_golden.py
cargo run --locked --features headless-capture --manifest-path crates/talyx_chart_native/Cargo.toml -- \
  --capture-fixture crates/talyx_chart_native/tests/fixtures/pine_curve_golden.ndjson curves.png
```

The next worker golden, `tests/fixtures/pine_offset_golden.ndjson`, covers
negative and positive offsets, show-last, trackprice, percent and volume
formats for curves and initially unstacked noninverted columns. The source cutoff follows
the original frontend's `barCount - show_last`, *before* displacement. Each
source value and dynamic color travels to the exact received destination
logical-bar timestamp; no candle or session timestamp is invented. Negative
indices are clipped; positive offsets render only within the received window
and increment pending outputs if future slots remain. The terminal tracking
line is suppressed for clipped future values and for missing/clear terminals;
for curves the custom primitive draws it across the pane at the actual
shifted terminal, not the final main bar. Tests cover forming-bar window
movement, reveal of known offset values, nonuniform/projected times, and
raw percent units (5 means 5%, not 500%). Column and curve volume use native
signed K/M/B units, not the web client's range-dependent precision; offset
axis tag/legend pixel parity and session-aware future slots remain pending.
```sh
PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_pine_offset_golden.py
cargo run --locked --features headless-capture --manifest-path crates/talyx_chart_native/Cargo.toml -- \
  --capture-fixture crates/talyx_chart_native/tests/fixtures/pine_offset_golden.ndjson offsets.png
```

The actual patched worker fixture `tests/fixtures/pine_fill_offset_golden.ndjson`
covers equal positive offsets, unequal positive/negative offsets, dynamic NA,
negative-offset gradient top colors, and target-window show-last. Unlike the
boundary plots, the fill begins at `barCount - show_last` on the **target**
logical index, reading each raw boundary at `logical - its_offset` and its
color at `logical - common_offset` (or unshifted logical if offsets differ).
Boundary plot visibility windows do not truncate fill data. The current
received window is the only timestamp source; a forming-bar update reveals
known shifted values with its actual timestamp. Clipped boundaries and
explicit NA remain gaps, hline prices remain constant, and extreme offsets
cannot overflow the source index. Unavailable future slots remain pending.
```sh
PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_pine_fill_offset_golden.py
cargo run --locked --features headless-capture --manifest-path crates/talyx_chart_native/Cargo.toml -- \
  --capture-fixture crates/talyx_chart_native/tests/fixtures/pine_fill_offset_golden.ndjson fill-offset.png
```

The original web frontend maps both `circles` and `cross` to
Lightweight Charts 5.3.0 LineSeries with lineVisible=false and
pointMarkersRadius=rawWidth+1 when rawWidth>0; it does not draw literal crosses.
The original `stepline_diamond` is a continuous step line with round point
markers (default radius=rawWidth/2+2 in the pinned dependency). Native marker
geometry follows those semantics, retaining numeric values for autoscale and
tracking, suppressing script NA colors and numeric whitespace, and painting
visible markers newest-to-oldest. An explicit zero or negative width disables
point-only markers. Extremely large radii are bounded at 64 native points;
the web renderer's bitmap pixel correction and overlapping-alpha rasterization
are not asserted pixel-identical. The actual patched worker fixture
`tests/fixtures/pine_marker_golden.ndjson` covers all three modes,
zero width, dynamic colors, gaps, actual offsets, and percent tracking.
```sh
PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_pine_marker_golden.py
cargo run --locked --features headless-capture --manifest-path crates/talyx_chart_native/Cargo.toml -- \
  --capture-fixture crates/talyx_chart_native/tests/fixtures/pine_marker_golden.ndjson markers.png
```

The actual native derivatives backend fixture
`tests/fixtures/liquidation_golden.ndjson` is emitted by the original
`LiquidationFlowInstance` via `NativeDerivativesManager` with synthetic periodic
Market events. It is not a Pyne worker fixture. The native stacked/mirrored
columns and curves read the raw sibling at the same source timestamp if its
style is not explicitly hidden, add once (missing sibling adds nothing), then
invert, preserving numeric whitespace and dynamic source color. The sum's
right-axis terminal tag is suppressed, and its legend is explicitly labeled
(stacked total) because the original React legend reads raw data, not rendered
prices. A remounted stacked sum stays
behind the raw peer. Mirrored volume keeps negative geometry but uses the
native compact absolute value formatter on the inverted series/study.
The original dynamic range-dependent volume precision, shared-axis per-series
format selection and legend presentation are not pixel-identical.
```sh
PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_liquidation_golden.py
cargo run --locked --features headless-capture --manifest-path crates/talyx_chart_native/Cargo.toml -- \
  --capture-fixture crates/talyx_chart_native/tests/fixtures/liquidation_golden.ndjson liquidation.png
```

The actual patched-worker `tests/fixtures/pine_annotation_golden.ndjson`
covers plotshape, plotchar and plotarrow with a main-overlay indicator and
a local histogram host with a force-overlay output. The original TypeScript
markerOutput source determines mappings: diamond/flag/cross become squares,
triangle/label variants become arrows, char uses a circle with merged text,
top/bottom means above/below bar, and plotarrow uses direction (not magnitude).
Source show-last and NA/color channels are resolved before the logical offset;
absolute markers carry the raw price. Markers from multiple outputs share the
native target without overwriting other marker owners, and hide/replace/reset
clears only adapter-owned records. Missing/future host coordinates and
unsupported local custom series or fallback anchors remain pending. Native
marker sizing, text placement/color, same-bar collision layout and layering
are not claimed pixel-identical to Lightweight Charts.
```sh
PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_pine_annotation_golden.py
cargo run --locked --features headless-capture --manifest-path crates/talyx_chart_native/Cargo.toml -- \
  --capture-fixture crates/talyx_chart_native/tests/fixtures/pine_annotation_golden.ndjson annotations.png
```

The original patched Pyne worker `tests/fixtures/pine_ohlc_golden.ndjson`
produces four real OHLC columns for each plotted candle or OHLC bar, dynamic
colors as separate body/wick/border channels, static and dynamic NA, wick-only
and unnamed-body candles, force-overlay candles, local signals and a data-window
only bar. Native series keep each in-window logical time, not computed or
normalized OHLC; missing values, all-NA paint and malformed high/low ranges
become whitespace (malformed range is counted pending). Pine plotcandle/plotbar
currently expose no offset argument in the patched worker; the wire-level
offset/window behavior is tested separately with synthetic frames. On a local
OHLC first host, relative markers require a received valued row. Native colors
keep each channel independent, with explicit NA winning over user color,
including static and dynamic wick-only/border-visible cases. Native geometry
uses a one-point border, independent from the web pixel stroke. Price/percent/
compact volume readout and main-series behind/front ordering are supported;
range-sensitive precision, shared-axis label collision/visible-range terminal
rules, exact relative z-order with primitives, and independent no-scale
price-pane output remain incomplete. No volume is inferred from an OHLC plot;
the widget's required zero volume is only a rendering placeholder.
```sh
PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_pine_ohlc_golden.py
cargo run --locked --features headless-capture --manifest-path crates/talyx_chart_native/Cargo.toml -- \
  --capture-fixture crates/talyx_chart_native/tests/fixtures/pine_ohlc_golden.ndjson ohlc.png
```

The patched worker `tests/fixtures/pine_color_golden.ndjson` provides two
indicator owners with overlapping bgcolor and barcolor calls, source NA,
positive/negative logical offsets, and forced main-pane background. The web
colorOf walks calls in reverse, ignores show_last for these two output kinds,
and leaves earlier paint intact where a later color is missing or NA; the
native adapter follows that behavior. Across providers, registration is kept
stable for value-only updates and appended for new/replaced/reconfigured
providers; changed same-pane indicator order rebuilds registrations. Each
background provider has its own alpha-composited layer, drawn with a clipped
pane primitive spanning the actual bar's logical cell, even in a background-
only pane. The price pane's native visual bars alone receive body/wick/border
paint, preserving raw OHLC, payload and domain state; hollow rising bars keep
their clear body. On hide/remove/reconnect/unsupported modes restore only
the components still matching the adapter's previous paint, preserving other
color fields and distinct newer changes. Identical external color updates
cannot be attributed without an explicit upstream color-ownership API.
This checkpoint supports ordinary Candles, OHLC Bars, Hollow Candles; other
chart styles/projections and footprint barcolor remain pending. Exact web
primitive-vs-grid ordering, bitmap spacing, and all web rebuild triggers
(including indicator drawings and special renderers) are not asserted
pixel-identical.
```sh
PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_pine_color_golden.py
cargo run --locked --features headless-capture --manifest-path crates/talyx_chart_native/Cargo.toml -- \
  --capture-fixture crates/talyx_chart_native/tests/fixtures/pine_color_golden.ndjson colors.png
```

The patched original worker `tests/fixtures/pine_drawing_golden.ndjson`
captures a 160-row snapshot and a real 161st-row drawingChanges delta,
with a local price-histogram host, dashed and vertical extended lines,
main-overlay time-coordinate arrow and extended dotted line, and filled
boxes. A distinct bounded read-only object reducer preserves per-family
id and order, updates in place, appends newly created ids and applies
drops, returns pending if a delta lacks a snapshot, and rejects malformed
or over-limit object frames before mutating numeric rows. Source bar-index
alignment uses the first actual matched time and the worker offset;
left-retention trimming adds the removed count and a price-window replace
clears old script drawings until their own replace. Script objects are
never registered with the user's editable drawing manager or save route.
The native primitive uses a real existing series/scale, actual in-window
logical anchors or milliseconds between received times, directed extension,
clipped solid/dash/dot/arrow and box fill/stroke, and local autoscale prices.
Unresolved/future/out-of-window anchors and unsupported local fallback
hosts remain pending; no fabricated time, dummy price or user drawing.
Labels and tables are supported as described below.
Native individual-line dash phase at clipping, box text/font, layering
and time-map projection behavior are not asserted pixel-identical.
```sh
PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_pine_drawing_golden.py
cargo run --locked --features headless-capture --manifest-path crates/talyx_chart_native/Cargo.toml -- \
  --capture-fixture crates/talyx_chart_native/tests/fixtures/pine_drawing_golden.ndjson script-drawings.png
```

The real patched worker `tests/fixtures/pine_polygon_golden.ndjson` captures
160 bars and a subsequent live-style closed-bar append: two linefills
(including a crossing bow-tie main overlay and an extended local pair),
an open dashed main polyline with implicit fill closure and a closed
concave dotted local polyline. The actual delta updates the embedded boundary
state in linefill 6 and drops polyline 8/adds 9. Linefill trusts only matching
embedded line ids, coordinates and extension, including either boundary's
force-overlay flag; it paints before boxes and lines, with polylines after.
Lyon's locked non-zero winding indexed tessellation supports concave and
crossing paths without blending overlapping interior triangles twice.
Polylines intentionally use the original web's straight segments even if
the source has curved=true; closure for stroke is independent of fill, and
dash phase follows the path across clipped segments. Both main and known
local pane price/scale hosts are supported; no future anchors are invented.
The fill point cap is 128, stroke-only cap 4096; malformed, oversized and
unresolved coordinates stay pending. Extreme or untessellatable screen
geometry is omitted, not rendered as a convex approximation. Mesh edge
antialiasing, stroke joins, text and all pixel-level parity are not asserted.
This is still a read-only script view, not a user-drawing or workspace writer.
```sh
PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_pine_polygon_golden.py
cargo run --locked --features headless-capture --manifest-path crates/talyx_chart_native/Cargo.toml -- \
  --capture-fixture crates/talyx_chart_native/tests/fixtures/pine_polygon_golden.ndjson script-polygons.png
```

The real patched worker `tests/fixtures/pine_text_golden.ndjson` contains
main and local labels (price, abovebar/belowbar, bar_index/bar_time) and
a merged, sparse main table plus an independent local table. The 161st
bar changes table 4's cell value from 159.0 to 160.0 and drops label 6/adds
7. A relative label rounds the logical coordinate to the nearest actual
received bar (ties to the right), then resolves the displayed host's
exact high/low or scalar value, including the adapter's native custom curve
values; no value is invented for missing/whitespace hosts. Numeric price
labels retain exact timestamps, including between bars. Native rounded
background, multiline text, basic web positions, pointer geometry,
text sizes/alignment and contrast ink are supported; a passive clipped
tooltip on pointer hover does not claim the chart's pointer or register an
editable drawing. Collision arbitration across multiple indicators and
font/pixel parity remain unverified.

Tables use a distinct real pane-owned primitive (above series/drawings),
so a table-only expanded pane survives without creating a fake numeric
series. Nine positions, sparse cells, measured column/row sizing, merged
spans with covered cell suppression, distributed excess size, per-cell
background/alignment, border and frame are supported. Invalid/overlapping
merge identities, missing anchors, dimensions above 64 or 1024 cells,
font sizes above 64, and strings above 4096 bytes or 64 lines stay pending.
The original web adapter ignores explicit cell percentage widths/heights,
font-family/formatting and table tooltips; these are not claimed as
implemented. Pane clipping, screen typography and overlap/layering
remain native approximations rather than web pixel identity.
```sh
PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_pine_text_golden.py
cargo run --locked --features headless-capture --manifest-path crates/talyx_chart_native/Cargo.toml -- \
  --capture-fixture crates/talyx_chart_native/tests/fixtures/pine_text_golden.ndjson script-text.png
```

## Workspace alerts and explicit single-threshold updates

In live mode the native Chart connects independently to the original private
`/m/chart/streams/workspace` route using the same validated loopback Host,
window session and workspace as its chart stream. No credential is logged,
no external URL or wrong workspace route is accepted, and no workspace panel
command is executed. A bounded snapshot is required before deltas; reconnect,
malformed/oversized or out-of-sequence frames and terminal errors clear old
alert state. Snapshot order and upsert order are retained; equal revision
updates are permitted because the backend publishes firing and delivery
metadata without always incrementing revision. A lower revision is rejected.
Health, defaults, alert state, removal, and received firing/delivery/clear
events are represented; the latter are scoped to this connection, not the
historical log. Unknown/unhandled workspace families are ignored, not
executed. No alert is evaluated, fired, sounded or deleted by this adapter.
The explicit review controls described below change an existing threshold,
pause/resume or create a single eligible close-price alert through the original backend.

The native level plan follows the original `engine/alertLines.ts`: active
series targets only, exact instrument ID, price left operand excluding volume,
value right and right2, numeric sort and price deduplication (prefer a
later single-value alert over a multi-value alert as the web does). Level
geometry uses native main-series price lines and an axis tag, including
document alertLine colour/width/style; unspecified values use native theme
accent, 1 point, dashed. The title and tag are native approximations of the
web's custom axis labels, no settings button or price drag. The explicit
threshold editor is in the alert side panel. Replay hides live alert lines. Only this
adapter's own PriceLineId handles are removed or restyled; other native
price lines and the editable drawing manager are not touched. Unavailable
or ended chart/workspace streams do not show stale price levels.

The actual disposable ChartApp private workspace route generated
`tests/fixtures/workspace_alerts_golden.ndjson` and the distinct
`workspace_alerts_reconnect.ndjson`: a seven-record scoped snapshot, actual
revision-2 full-spec price edit, removal, new alert and pause delta; the actual
HTTP update rejects a stale revision (409) and a foreign workspace (404).
An independent workspace has a separate record and cannot mutate the first workspace,
and a true fresh connection returns the final state. Fixture notifications
are disabled and no user workspace is accessed. The Rust transport tests
a loopback Host-shaped WebSocket path/query, disconnection, missing-snapshot
delta refusal and reconnect using these actual backend messages; this is
not production Host authentication. The supplementary firing/replay/size
cases in Rust are synthetic wire cases, not local alert evaluation.
`alert_chart_fixture.ndjson` uses previously verified actual worker
synthetic candles, a simplified document, and an explicitly chosen
orange dotted style. The screenshot is an offline chart/alert fixture.
```sh
PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_workspace_alert_golden.py
cargo run --locked --features headless-capture --manifest-path crates/talyx_chart_native/Cargo.toml -- \
  --capture-fixture crates/talyx_chart_native/tests/fixtures/alert_chart_fixture.ndjson alerts.png alerts crates/talyx_chart_native/tests/fixtures/workspace_alerts_golden.ndjson
```

The existing backend `Alerts.update` checks the revision before its async
validation and again before committing the new revision in the original
Store transaction, scoped to the current workspace. Native edits are off
by default. With an active chart and healthy current workspace snapshot,
the user may enable explicit threshold editing, select an eligible alert,
enter a finite new threshold, review, and separately confirm. The eligible
subset is intentionally narrower than the web drag: a single active
plain price comparison (greater/less/crossing/up/down), exact instrument
and series, compatible originating chart ID, no volume, indicator,
drawing, compound, channel, expired, outdated or failed-source condition.
The complete original AlertSpec retains target, conditions, frequency,
expiration, message, name and all notification channels, changing only
the selected right-hand numeric value. The backend restarts watching
and resets its fired-bar deduplication on update; existing notification
settings continue to apply. The view never synthesizes a firing.

The review binds the complete original alert record, exact chart/series,
revision and current workspace snapshot generation. Every reset/snapshot,
observed record change (including same-revision firing metadata), chart
connection change, replay, unavailable or unhealthy state invalidates
unsent reviews. A typed fixed-route HTTP action sends only
`/m/chart/alerts/update`, with the same private loopback scope, no
redirect and no automatic retry. An in-flight request cannot be
retracted after confirmation; the original backend revision check
protects against concurrent spec/state revisions. Same-revision
repeating firing metadata may still change in the backend while a
request is in flight (backend update preserves that metadata).
A successful HTTP response alone is insufficient: the native panel
requires exact ID, next revision and full spec in the response and
observed current stream in the same epoch. If disconnected, superseded,
rejected or ambiguous, show unconfirmed/error and never optimistically
change the line or retry. A fresh user selection is required for a new
revision. No generic alert creation, deletion, dragging, bulk state change,
log clearing, user workspace automation or notification transmission is
added. The capture below is actual native GUI paint of a disposable
fixture with a review open and confirmation disabled.
```sh
cargo run --locked --features headless-capture --manifest-path crates/talyx_chart_native/Cargo.toml -- \
  --capture-fixture crates/talyx_chart_native/tests/fixtures/alert_chart_fixture.ndjson alert-editor.png alert-editor crates/talyx_chart_native/tests/fixtures/workspace_alerts_golden.ndjson
```

## Native Kagi and Point & Figure

The original web adapters `engine/kagi.ts` and
`engine/pointFigure.ts` display Chart's already-projected wire rows,
not raw OHLC to be projected again. Rust keeps the original received
main-series display bars, UTC display and source times, O/H/L/C, null
volume and readout payload. The ordinary native candle host has only
its rendering colours made transparent in the document-style Kagi/P&F
modes; a series-owned read-only primitive paints the specialized
geometry on the same ordinal mapping and price scale. Native
`ChartType::Kagi` or `PointAndFigure` is deliberately never invoked on
this backend data. Switching to a local visual override restores the
original candle/line bar rendering and detaches only the specialized
primitive. No stored drawing, user chart document or backend projection
settings are changed.

Kagi walks every preceding received retained column to reproduce the
web yang/yin state: initially based on the first column direction,
horizontal shoulders and waists join columns at each current open,
and the vertical changes color/thickness at the previous bar's open
on the matching crossing. Thick yang is 3 points, thin yin 1 point;
document appearance up/down colors override the native theme. The
visible range includes the preceding edge segment; a prior history
outside the retained backend window is not fabricated. P&F reads the
actual **resolved wire boxSize on a replacement** (not just the
document's optional requested box). A rising column draws X marks,
a falling or equal column O marks; one mark for each integral box
from open through close including both ends. Each mark is centered at
its actual level with a gap, 0.4 slot half-width and web-like width by
zoom. The primitive contributes half a box above/below valid visible
column extrema to autoscaling. Missing/invalid box sizes show a
pending message rather than inventing a size or silently draw a
reprojection. Invalid grid/over-limit columns are omitted with an
explicit notice, bounded to 4097 marks per column and 50000 per visible
frame. Drawing/pointer selection, main legend typography and exact
pixel identity with Lightweight Charts remain unverified.

The two new goldens are derived from 156 deterministic synthetic raw
seed bars using the original Python CausalBarProjector,
ChartDocument validation and the actual `flow_replay.bars_item` wire
serializer on a disposable feed facade. This is not a live Host/Market
session. The actual projector emits five forming/revised/closed splice
updates (31–33 columns), a 16-column replay prefix from the same
backend, and a fresh 33-column live replacement per chart type. The
Rust suite checks exact prices/times/box preservation, Kagi historical
turn and edge segments, P&F counts/half-box autoscale bounds/invalid
inputs, actual native UI paint primitives, and detachment/restoration
on local style override. The existing original six projection goldens
remain unchanged. Headless capture of these same original produced
rows uses the egui widget's real painting path.
```sh
PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_special_projection_golden.py
cargo run --locked --features headless-capture --manifest-path crates/talyx_chart_native/Cargo.toml -- \
  --capture-fixture crates/talyx_chart_native/tests/fixtures/kagi_projected_fixture.ndjson kagi.png
cargo run --locked --features headless-capture --manifest-path crates/talyx_chart_native/Cargo.toml -- \
  --capture-fixture crates/talyx_chart_native/tests/fixtures/point_figure_projected_fixture.ndjson point-figure.png
```

## Volume Footprint (read-only Market fixture)

Volume Footprint is not a Chart private-stream event. The web controller
subscribes to `market.footprint_session` and calls
`market.read_footprint` on the public Host bridge. Chart's manifest
requires Market, but the standalone native client currently receives only
a window session for scoped private Chart HTTP/WS routes. The
`/ws/bridge` handshake is governed by the original Host origin or desktop
token policy; this adapter **does not** establish a new privileged bridge,
forge a web origin, take a desktop credential or claim live Market access.
It uses explicit offline fixture inputs until the Shell provides a verified
shared read-only Market bridge. The `footprint_view` crate module is the
single footprint reducer and painter for future Shell embedding.

The fixture records are original Market public `FootprintResult` and
`FootprintSessionItem` schemas inside explicitly adapter-owned
subscription envelopes, with exact chart/instrument/series ID,
timeframe, session scope, mode, requested step, imbalance ratio/minimum
run and generation. Cluster mode is a presentation choice, not a
Market request identity; changing the real imbalance settings retires
the previous cache and requires newly scoped data.
The actual `microstructure_calc.build_footprint_bars` receives synthetic
timestamped aggressor-side trades; the one **inferred** bar is generated
by the original `build_footprint_bars_from_ohlcv` from five synthetic
lower-timeframe bars with measured fixture volume, explicitly marked
inferred. No Rust computation infers bid/ask from a candle and no
synthetic fixture is described as real market trades. The generator
validates real Market public result/stream models and actual ChartDocument.
The chart fixture carries 14 canonical five-minute bars: older range
(9 records including one partial and one inferred), one missing bar,
four session snapshot records and a real aggregate forming→closed update;
a late older range result is tested not to overwrite the current stream
bar. `reset` and scope/generation are adapter metadata, not additional
Market API fields.

The strict typed cache validates exact nanosecond bucket boundaries
and integer UTC ms mapping, finite positive resolved price step,
nonnegative and consistent totals/Delta, unique sorted price levels,
POC level, actual side and imbalance flags/runs. Bounds: 8MB fixture,
2048 records, 600 bars, 2048 levels per bar and 100000 total levels.
Wrong scope, malformed/incompatible step, duplicate bars, stale
generation, pre-snapshot bar or closed→forming rollback fail without
partial mutation. Historical range does not overwrite a newer stream
row; new generation is required after closed/reconnecting status.
Trades-only rejects inferred data rather than treating it as exchange.
Alignment requires exact canonical bar start and close boundary (or
one-ms exclusive/inclusive difference); replay conservatively hides any
cluster whose exclusive close is beyond known cutoff.

The native series-owned primitive paints sell volume left, buy right,
actual POC outline, per-side imbalance rails/stacked ranges, Delta and
volume footer, and a narrow canonical OHLC spine. Inferred rows have
a visible `~` marker. Manual-step cells use the **resolved Market step**;
auto mode may group received levels for display only (never reconstructs
transactions). When space permits
numbers are drawn, otherwise heat cells, and spacing below 18
falls back to canonical candles. Original web closed-historical
partial rule (<35% price range and <30% reported candle volume)
and missing data also use a real canonical candle skeleton.
A complete-range price scale includes the actual price bin upper
edges and footer margin. Document appearance and `showCandle/poc/stacked` settings are
honored (outer stacked rails only in detailed bid/ask mode).

Four native cluster modes consume **the exact same received Market
levels**: bid/ask (separate sell and buy cells), delta (signed
net-side heat cells and numbers), volume profile (left-aligned
proportional sell, buy and neutral width), delta profile (signed
width around the spine). A display-only mode switch retains the scoped
Market dataset, replaces just the owned primitive, and keeps canonical
OHLC, timestamp, payload and received base-level data. The original web
70% Value Area expands from its nearest POC bucket toward the larger
neighbor, upward on ties. Retain the received Market POC at base step, use actual volumes and
Value Area for opacity, and distinguish
inferred rows even when the selected profile has no numbered cells.
The original TypeScript `computeValueArea` directly generates 20
reference cases from actual Market fixture records and tie/zero/null
POC/single/empty edge cases. The Rust tests check exact VA bounds,
profile width/domain, real native paint of all four modes, and the
cache boundary between display-only changes and changed Market
request settings. Original Market JSON payloads stay byte-for-byte
equivalent as parsed values; the added explicit scope parameters and
three chart documents vary presentation only.

Auto step chooses the original frontend clean base-step multiple for
7-pixel profile/compact rows or 15-pixel detailed rows, using the actual
native viewport price span and column width. The on-chart status names
the effective display step and received base step. Manual step continues
to use the request's exact resolved Market step. The cache accepts only
one resolved base step per scope; viewport changes do not resubscribe or
rewrite received data. The shared primitive bins received price levels
with the original frontend floor/decimal rule, preserves buy/sell/total
(including neutral) and recomputes signed delta, midpoint/lower-tied
POC, 70% VA, diagonal imbalance flags and contiguous runs. Base-step
rows borrow their original arrays. Guard invalid/ambiguous integer
indices, overflow and unbounded step multiples; fall back to canonical
candles instead of inventing data. Base-level autoscale remains stable
and viewport clipping applies to display buckets. This is display
aggregation of already-received levels, not new exchange trade history.
The original TS aggregateFootprintBar and computeAutoFootprintStep
directly generate 79 aggregation and 96 step cases. Auto fixture changes
only request metadata, not Market payloads; replay/reset and actual
native paint are independently tested. Ongoing Market paging,
real session subscription and exact pixel parity remain pending.
Local visual override detaches only the owned primitive and restores
canonical candles. Existing live Chart mode with no scoped Market
data displays honest candle fallback and no live connection claim.

```sh
PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_footprint_golden.py
node --experimental-strip-types crates/talyx_chart_native/tests/generate_footprint_value_area.mjs
node --experimental-strip-types crates/talyx_chart_native/tests/generate_footprint_aggregation.mjs
# For alternate actual GUI captures, use footprint_delta_chart_fixture.ndjson,
# footprint_profile_chart_fixture.ndjson or footprint_delta_profile_chart_fixture.ndjson
# with the same footprint_market_golden.ndjson.
cargo run --locked --manifest-path crates/talyx_chart_native/Cargo.toml -- \
  --headless-footprint-fixture crates/talyx_chart_native/tests/fixtures/footprint_chart_fixture.ndjson crates/talyx_chart_native/tests/fixtures/footprint_market_golden.ndjson
cargo run --locked --features headless-capture --manifest-path crates/talyx_chart_native/Cargo.toml -- \
  --capture-fixture crates/talyx_chart_native/tests/fixtures/footprint_chart_fixture.ndjson footprint.png footprint crates/talyx_chart_native/tests/fixtures/footprint_market_golden.ndjson
```

## Shared presentation layer for standalone and Shell

The Chart and Shell branches have distinct responsibilities:
`talyx-chart-native` owns the chart data reducer, canonical widget-bar
adapter, every plot/drawing/indicator/projection/footprint/alert renderer,
and the common presentation coordinator. The Shell owns windows,
Dock, Workspace state, authenticated Host transport/session and save
lifecycle; it consumes a pinned tested Chart crate. Shell should not
duplicate render or projection algorithms or rerun the independent
crate's algorithm suites merely to embed it.

`scene::ChartScene` is the reusable transport-free presentation
component. It owns the widget, all indicator/drawing/specialized
views, workspace alert price lines, and the local visual override.
`FeedBatch` coalesces real Chart frames and records whether a fast
forming-only update is valid. A new forming timestamp or a script
drawing/color-dependent repaint rebuilds canonical bars; the reset
flag retires the old feed's owned plot/drawing/alert/footprint/projection
state even if a fresh replacement arrives in the same UI drain at the
same numerical revision. Changing the chart identity/series clears
local visual selection and incompatible drawings; changing the
footprint scope retires stale cache rather than reactivating it
later. The caller owns `Feed`, decides authorization and handles
transport failure/reset/replay/navigation and explicit write controls.
`set_visual` rejects native projecting chart types: a local style
change cannot accidentally project already projected backend bars.
`set_footprint_cache` receives validated data, never opens a Market
bridge. `prepare_paint` consumes workspace alerts only when supplied
by a caller with a current scoped read stream; unavailable/replay
removes the alert price lines. The exposed `chart` widget is for
local viewport/drawing/study UI, not a Host writer.

Minimal consumer sketch (same API for standalone and embedded callers):

```rust
use talyx_chart_native::{feed::Feed, scene::{ChartScene, FeedBatch, SceneUpdate}};
let mut feed = Feed::default();
let mut scene = ChartScene::new();
// One time/event drain: acquire frames through the outer client's
// verified transport. This example assumes an already parsed frame.
fn display_frame(feed: &mut Feed, scene: &mut ChartScene,
                 frame: talyx_chart_native::wire::Frame)
                 -> Result<SceneUpdate, talyx_chart_native::wire::WireError> {
    let mut batch = FeedBatch::new(feed);
    batch.apply(feed, frame)?;
    Ok(scene.sync_batch(feed, batch))
}
// On reconnect: feed.await_replace(); batch.mark_reset();
// On UI paint: scene.prepare_paint(&feed, &theme, scoped_alerts, stream_ok);
// scene.show(ui); outer client owns navigation/events and Host commands.
```

The standalone executable uses this same API instead of private
duplicated bar/indicator/drawing update coordination. The two test
consumers exercise coalesced vs individual frame delivery on the
actual worker fixture; shared tests also cover the fast forming path,
guarded visual switching, replay/alert/Market scope and equal-revision
reconnect, canonical payload retention and real egui paint. Shell
integration uses the module's public metrics and
`main_series_matches_feed` diagnostic when a later, explicitly pinned
release adopts it. These tests are not a claim that the new exact
ChartScene commit has already been embedded in the independent Shell
branch. No production writable route or Host capability is added.

A physical native GUI integration on macOS/Windows, a production Chart/Market Host session with live market data, and actual visual parity remain to be verified. The fixed HTTP routes are exercised against a disposable loopback test server; the six projection goldens are generated by the actual Python backend source. The headless test uses the widget's real paint path, not a claim
of completed native GUI acceptance.

## Subsequent milestones

1. Extend supported backend plots to remaining rich plot shapes and
   exact style/axis/legend behavior; extend history controls to date-based paging and exact visible edge margins; golden tests against original frontend semantics and contracts.
2. Extend verified version-guarded stored anchor editing to pointer-drag editing, full styles/visibility/tool settings, synchronize layouts, settings, pane axes and workspace state. Continue preserving all unhandled fields and tools.
3. Extend native footprint functionality, orderflow/DOM and heatmaps without
   double calculation; validate backend indicator/replay/alert semantics and the explicit alert editor
   lost-acknowledgement acceptance case using an isolated real Host and native client before embedding.
4. Expose shared Chart presentation coordination for standalone and embedded Shell,
   benchmark sustained 50k×8 charts and package macOS/Windows/Linux. Shell consumes
   the shared crate rather than reimplementing Chart algorithms. Keep Electron
   fallback until the parity checklist passes.

## Estimated liquidation heatmap (Chart-private native indicator)

This is **estimated USD-equivalent liquidation clusters**, not realized
liquidation trades or Market order-book depth. The original
`NativeDerivativesManager` / `LiquidationHeatmapInstance` computes
quantity-space ΔOI model output on the backend. The Rust client accepts the
original `IndicatorBinding` replace frames with empty time/value arrays
and the compact `heatmapGrid` (colorMode, priceStep, columns, longQty,
shortQty). The fixture generator uses actual original ChartDocument
validation, bars_item, native derivative manager and binding, with
explicit synthetic OI/OHLC data; it captures both color modes, live bar
append followed by backend grid replacement, and replay with future
underlying OI but only revealed backend grid columns.

The shared ChartScene's owned price-pane primitive renders the actual
received grid beneath candles. It uses original web 256-bin log2 P95
normalization (total and separate long/short channels), bipolar
warm/cool or intensity color/opacity and the min-2px display peak
per price/channel aggregation when zoomed out. No new liquidation
quantity, transaction or interpolation of quantity is invented; time
position uses the native canonical time map within the bar window.
The y band is centered on the received price and priceStep; the base
price scale and candle data are unchanged. A visible label explicitly
identifies the estimated backend model.

Validation bounds match the backend 2500 columns and 120 levels/column,
with a combined 300000-cell cap across received grids. Non-finite,
negative quantity, unordered or duplicate time/price, invalid price step
or overflowing channels fail before replacing valid state. Only the
current document's builtin liquidation_heatmap ID and matching replay
scope are accepted. Grid is retired on chart identity/series change,
bars replace/splice, replay transitions, removed/reconfigured indicator,
error and transport reset. Hidden/unsupported non-price placement
detaches only its owned primitive; separate-pane placement and
non-time-based projections are pending (not rendered on the wrong
scale). Replay is additionally bounded to the received chart clock,
and no live snapshot can be reused in replay. Existing profileRows
remain explicitly pending. This is distinct from Market liquidity
heatmap/DOM, which still needs an authorized shared read-only bridge.

Actual original TS HeatmapPrimitive, heatColor/bipolarHeatColor and
buildHeatmapColumns produce reference P95, colors and dense pixel-column
cases; pure isDarkHex import resolves to its original re-export source.
Native tests compare 3 P95 grids, 98 color cases and 6 pixel-column
cases and check actual native paint, exact received backend replacement
and scope/error/reset safety.

```sh
PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_liquidation_heatmap_golden.py
node --experimental-transform-types crates/talyx_chart_native/tests/generate_heatmap_render_reference.mjs
cargo run --locked --manifest-path crates/talyx_chart_native/Cargo.toml -- --headless-fixture crates/talyx_chart_native/tests/fixtures/liquidation_heatmap_bipolar_golden.ndjson
cargo run --locked --features headless-capture --manifest-path crates/talyx_chart_native/Cargo.toml -- --capture-fixture crates/talyx_chart_native/tests/fixtures/liquidation_heatmap_bipolar_golden.ndjson liquidation-heatmap.png
```

## Market order-book liquidity heatmap (read-only fixture)

Distinct from the estimated liquidation model, this surface consumes
received order-book quantities, not executed trades, not USD-equivalent
liquidation model values. The fixture generator uses an isolated Market
store and the original `write_order_book_snapshot` / `read_order_book`
(0.5-price bid/ask-specific binning), actual public `Market.public.series`
column page, actual AuxSession `build_replace` and crypto `book_row`,
validated with the original public SeriesPage/SessionItem DTOs. Inputs
are synthetic depth without network or credentials. Exact session receipt
and status times are deterministic fixture metadata. 44 stored range
snapshots, one session replacement, three raw updates, late historical
overlap, and two missing minutes verify event versus bucket times and
newer session-over-history precedence. Raw session sizes are not rebinned
or represented as exchange executions. For compatibility the conservative
native display groups session snapshots/updates by minute, retaining the
exact source event nanoseconds and receipt metadata; the web controller
also minute-buckets live updates (its initial snapshot may be unbucketed).

The envelope is explicit scoped adapter metadata, not a new Market wire
contract or authorization. Chart ID, instrument, current chart series,
chart timeframe, sessionScope, historical/live eligibility, generation,
and replay cutoff must match. The exact `order_book` 1m series ID is
recomputed with the original vocabulary's SHA-256 sorted JSON identity;
public page IDs must match it. Strict positive finite sizes/prices and
bounded arrays, exact nanosecond strings, sorted/unique page times, exact
historical minute bucket, valid session replace before updates, stale
or wrong scopes and duplicate/invalid rows are checked transactionally.
Limits: 8 MB fixture, max 2500 stored minute snapshots, 500 levels per
side, 300000 total cells; malformed data cannot poison the cache. The
latest observation is explicitly separated from history. A failed/recovering
session retires the latest observation and requires an explicit fresh
adapter generation; existing valid historical visualization is not
labeled live. Replay cannot receive live data. Recorded minute timestamps
do not specify the original intraminute observation time, so replay
conservatively omits a not-yet-closed recorded minute even when the original
web cutoff would allow its start timestamp. UI visibility changes retain
the valid cache, removal/identity/timeframe/session/replay transition
retire it, and transport reset retires the owned primitive. No live Market
bridge is opened here.

Both heatmap surfaces use one native painter / intensity ramp / logarithmic
P95 and >=2px dense column aggregation. Book data passes through the
single-quantity channel so dense pixel buckets retain **max** quantity
at a price, never add across timestamps or sides. Original step override
or inferred per-column minimum gap determines centered price band height;
no book quantities are interpolated. The canonical chart bars and price
scale remain unchanged. Original TS HeatmapPrimitive and buildHeatmapColumns
provide direct single-channel P95, three geometry and 14 color references,
including an explicit same-price peak (7, not 2+7). Actual native paint
tests verify scoped owner, visibility, reset, replay, late overlap and
malformed data. The right-hand DOM ladder below queries this same typed cache instead of another independent feed.
Actual Market access remains pending a verified authorized read-only
Host bridge.

```sh
PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_orderbook_golden.py
node --experimental-transform-types crates/talyx_chart_native/tests/generate_orderbook_render_reference.mjs
cargo run --locked --manifest-path crates/talyx_chart_native/Cargo.toml -- --headless-orderbook-fixture crates/talyx_chart_native/tests/fixtures/orderbook_chart_fixture.ndjson crates/talyx_chart_native/tests/fixtures/orderbook_market_golden.ndjson
cargo run --locked --features headless-capture --manifest-path crates/talyx_chart_native/Cargo.toml -- --capture-fixture crates/talyx_chart_native/tests/fixtures/orderbook_chart_fixture.ndjson orderbook.png orderbook crates/talyx_chart_native/tests/fixtures/orderbook_market_golden.ndjson
```


## Native DOM ladder (shared read-only order book)

The actual original web DOM rail is independent of chart timeframe.
The ChartScene owns a local resizable right panel (DOM toggle/close)
which reads the same scoped order-book Cache as liquidity heatmap.
It never opens a second data subscription, trades, records data, edits
the chart, or treats a snapshot as an executable quote.

The original DOM math is ported: 20px rows / 30px center, min 8 and
max 50 levels per side according to viewport height. Asks best-to-worst
for cumulative size (then reversed for display), bids best-to-worst,
side-relative quantity bars and summed pressure for displayed levels.
Price/size/total columns use the original precision/grouping and
compact-size significant decimals. Mid and spread are computed only
from that same received observation; a crossed or one-sided book
cannot claim a valid two-sided spread. The rail explicitly shows
event UTC time, recorded minute/replay versus fixture session snapshot
or update, delayed/unavailable/closed/revoked status. No stale record
is labeled current when the transport or scope is retired. An explicit
RecordedOnly context for a historical-only authorized transport requires
a matched !live scope and an actual stored minute fully inside the
received closed Chart window; it is labeled recorded, not current/live,
and never substitutes stored history for the regular latest() book.

An optional explicit DOM consumer bit on adapter subscription scope
allows an independent daily or other normalized timeframe chart,
without requiring a liquidity indicator. The heatmap remains
intraday-only. Closing the rail changes local presentation only;
hiding/removing heatmap preserves data in the expressly DOM-scoped
cache, but changing chart identity, timeframe, series or replay scope
retires it. An active existing heatmap scope may display its already
received data in the DOM without changing its authority. No generic
new Market requests are created by UI toggling; the future Shell
transport must supply legitimately authorized scope.

References are generated from the exact original DomPanel.tsx pure
functions and literal useMemo calculation body (without JSX), plus
original precision and compact formatting functions. 21 ladder,
11 viewport height, 20 quantity and 8 price format reference cases
include actual Stage26 session and conservative replay source records
and explicit edge books. DOM fixture variants alter only adapter
metadata (and actual original ChartDocument/series for independent
daily DOM), not the Market payloads. The native UI test sends actual
egui pointer press/release to the painted close control and checks that
only the panel is hidden, the scoped data unchanged. Actual Linux
screenshots demonstrate live-shaped offline session and recorded replay
views with explicit offline labels. No production Market bridge is
opened; authorized transport remains an independent Shell task.

```sh
PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_dom_scope_golden.py
node --experimental-transform-types crates/talyx_chart_native/tests/generate_dom_reference.mjs
cargo run --locked --manifest-path crates/talyx_chart_native/Cargo.toml -- --dom-fixture crates/talyx_chart_native/tests/fixtures/orderbook_chart_fixture.ndjson crates/talyx_chart_native/tests/fixtures/dom_market_golden.ndjson
cargo run --locked --features headless-capture --manifest-path crates/talyx_chart_native/Cargo.toml -- --capture-fixture crates/talyx_chart_native/tests/fixtures/orderbook_chart_fixture.ndjson dom.png dom crates/talyx_chart_native/tests/fixtures/dom_market_golden.ndjson
```

## Realized liquidation price profile

This is the original **tick-only realized liquidation USD profile** from
the private Chart stream, not the estimated liquidation heatmap, order-book
depth or liquidation-flow columns. The actual source is
`RealizedLiquidationsInstance` with compact `profileRows`, `profileDock`
and `profileColors` (empty time/value arrays); the Rust client does not
invent, aggregate or forward-fill events. Synthetic deterministic ticks
and candles through the real native derivatives manager, ChartDocument,
bars_item and IndicatorBinding generate both docks, actual override
colors, visible-range replacement, and bounded replay fixtures. Duplicate
tick IDs and future replay ticks are handled by the **original backend**
and totals verified independently against the synthetic source events.

A small backwards-compatible optional `profileWindow` field is added to
the original backend/wire: exact start/end/cutoff/mode from the *same*
calculation, forwarded through the existing generic indicator binding.
The original frontend remains compatible. Unlike a time-series plot a
price profile has no row timestamps, so the native visible-range primitive
only draws when the received scope matches the actual canonical viewport;
if the viewport changes before a matching backend response it withholds
the old bars instead of recomputing from OHLC or guessing the new scope.
Older Hosts without this additive field remain unavailable/pending for
window-scoped profiles: an untagged delayed result cannot be proven current.
Replay is conservatively confined to the latest revealed closed raw bar
and the backend's actual cutoff; future/forming partial results without
sufficient clock identity are not displayed. Actual backend replacement
after view/append remains authoritative; bar replacement/splice/append,
series/identity/indicator removal/reconfiguration, replay change, error
and transport reset retire stale scope. Unsupported non-price panes and
price-based brick views remain pending rather than plotting on a wrong
scale. No production edits or orders.

The shared series-owned primitive matches original web geometry:
viewport width ratio 0.22 (bounded 24–200px), per-row total normalized to
the largest received total; independent long/short widths, left long
then short / right short then long, exact clipped price interval geometry
and minimum heights, default theme down/up at 70% alpha or backend
explicit RGBA colors. Typed validation checks sorted nonoverlapping
bounded rows (max 256), finite prices/USD and proper price intervals,
dock, colors and scope. The canonical candle arrays and price scale are
unchanged. Direct original frontend `computeRealizedProfileBars`
reference gives 26 dock/viewport/edge cases; native paint checks both
docks, colors, replay, hide and visible-window invalidation, and raw
fixture totals are never interpreted as actual market records.

```sh
PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_realized_profile_golden.py
node --experimental-transform-types crates/talyx_chart_native/tests/generate_realized_profile_reference.mjs
cargo run --locked --features headless-capture --manifest-path crates/talyx_chart_native/Cargo.toml -- --capture-fixture crates/talyx_chart_native/tests/fixtures/realized_profile_left_golden.ndjson profile.png
```

## Alert update delivery and authoritative reconciliation

An explicit, confirmed single-threshold edit still sends the complete
original specification once, with the exact prior revision. There are
two distinct lifecycles: an **unsent review** is invalidated whenever the
chart/workspace connection epoch, scope, health or record changes; a
**dispatched intent** must not be discarded merely because the response
or workspace delta was lost. The original loopback Host and immutable
workspace subscription remain the only authority; no backend routes,
permissions, evaluation, notification settings, or alert kinds change.

The native controls retain the known HTTP status separately from the
decoded result. A valid matching 2xx response plus an exact authoritative
record (ID, base revision + 1, active state and entire specification)
confirms the update, in either arrival order. The same match after a
fresh snapshot is acceptable for a sent intent even though an *unsent*
review cannot cross an epoch. A truncated/missing/unexpected response
or transport/5xx error leaves the outcome unknown; if the authoritative
record subsequently matches, the UI distinguishes **desired state
observed** from HTTP-confirmed attribution. An ordinary identical writer
could in principle create that same state. An advanced, different or
removed record cannot confirm the original intent; explicit 404/409/422
contract rejections remain failures. An initial/pre-commit snapshot,
unavailable or unhealthy store never proves rejection. No optimistic
values or automatic resend, and the prior revision remains in the
existing session-local sent set even if the user explicitly stops
waiting after 65 seconds. This is not a durable outbox across app exits.

The opt-in real acceptance harness creates a disposable loopback Host,
original Chart worker, synthetic Market, actual authenticated window,
and two separate workspaces. The original Chart backend performs each
real revision-guarded transaction; a test-only ASGI wrapper around
the Host response holds the HTTP body, or truncates it after the real
commit. Native Rust uses the existing Controls and chart/workspace
Worker, not hand-authored wire frames. Five isolated cases cover HTTP
first, workspace delta first, lost HTTP body, discarded workspace
connection with fresh snapshot, and both losses. For every case the
actual SQLite record is read query-only, must advance exactly once to
revision 2 with the complete expected spec, and every other alert
(including the foreign workspace) and chart row is byte-identical.
All notification channels are off; closed fixture bars cannot trigger
the synthetic threshold, and there must be zero firing records.
The expected connection-abort logs in the two body-loss cases are
explicit test faults, not production exceptions. This tests actual
transport and shared reconciliation code, not cross-platform GUI
pointer acceptance, actual user alerts, or a Shell write permission.

Run with the project's Host/Chart/Pine worker dependencies installed:

```sh
PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/verify_live_alert_reconciliation.py
```

## Shared layout-local crosshair synchronization

The original web binding synchronizes a pointer's time within a single
Chart layout. Its price-key fields are instrument ID, price basis
(default last), adjustment (default raw), adjustment anchor and import
ID. The shared Rust `LayoutCrosshair`/ `ChartScene` API implements this
as a typed, transport-free local presentation contract. A comparable scale
receives the exact raw pointer price, not the target candle close; a
different price key or price outside the receiver's actual pane receives
the vertical guide only. Indicator/volume panes do not invent a price.
A canonical receiver row is found by upper-bound time lookup and must
contain the source instant in its [open, close) interval and have a
visible centre in the actual rendered viewport. Gaps, future whitespace,
out-of-view rows and unsupported price-based projections clear the cursor
rather than using egui-charts' default nearest/whitespace synchronization.
Time-based chart intervals can differ.

One independent instance per layout receives explicit unique
scene/document membership before every frame; this is not a global
workspace bus. Callers provide a current attached scope only for ready,
complete time-based Chart feeds. Membership carries the actual scene
instance and canonical-data generation, and the series/price identity
and replay cutoff. A coalesced replacement (even with the same numeric
document revision) retires the old scope. A replay control preceding
matching canonical rows or a rewind preceding replacement disables the
scope; the actual row mode is tracked independently of replay control
messages. This is a narrow guard for sync, not a change to Chart data
reduction or general replay policy.

The outer client applies a borrowed receiver-specific position before
drawing each scene, captures physical pointer samples only after
`ChartScene::show`, and publishes the **final** egui pass's samples
after drawing (egui may discard intermediate sizing passes). Empty,
ambiguous or nonmember samples clear the source; disabled/detached scopes
discard stale samples. Receiver-set positions never generate new physical
samples, and a leaving source clears the next frame. No optimistic data,
HTTP actions, extra subscriptions, workspace navigation or writes.
The native Shell may later route its known layout membership through
these shared APIs; it must not duplicate the cursor logic. This stage
demonstrates the contract in actual two-widget native fixture frames,
not a production multi-subscription Shell or cross-workspace route.
Date-range and clicked-time navigation remain separate future work.

The reproducible original frontend reference executes literal
`crosshairPriceKey`, `upperBound` and `showCrosshairAt`/ `visibleBars`
on checked-in synthetic canonical rows, including a deliberate gap,
exclusive close boundary, viewport, and price-key changes. Native
egui pointer frames test exact matching price, different price identity,
out-of-scale vertical-only, offscreen/gap withholding, disabled and
retired membership, replay controls and a test-only five-minute series
formed from the existing synthetic one-minute rows. An explicit EGL
capture test paints two actual native widgets; screenshots are offline
synthetic data, not actual live connections.

```sh
node --experimental-transform-types crates/talyx_chart_native/tests/generate_crosshair_reference.mjs
cargo test --release --locked --manifest-path crates/talyx_chart_native/Cargo.toml --test crosshair_layout
TALYX_CROSSHAIR_CAPTURE_DIR="$PWD" LIBGL_ALWAYS_SOFTWARE=1 cargo test --release --locked \
  --features headless-capture --manifest-path crates/talyx_chart_native/Cargo.toml \
  --test crosshair_layout capture_native_crosshair_pair -- --ignored --nocapture
```

## Shared date range, clicked time and latest-received navigation

The local viewport dispatcher follows the original web layout's separate
date-range and clicked-time toggles. An explicit **Latest received**
button always moves the source and only fans out when either toggle is
enabled. The same unique, current Chart scene membership used for the
crosshair is reused here; layout-local intents are one-shot, receiver
specific and consumed at most once, discarded after reset/detach/disable
or a new final frame. The shared API performs no Host/Market calls.

Take a `navigation_baseline` after applying any received intent and before
the next widget frame. The native adapter compares its actual rendered
UTC window before/after a physical plot wheel or drag gesture and accepts
only the qualifying widget click event with no modifiers, drawing/tool,
annotation/price-line hit or double click. This first native click path
is for a received canonical plot time; time-axis gestures and the
original web's full kinetic/backfill lifecycle are separate work.
A programmatic range install, receiver update or data arrival alone is
not a source intent. Route only the final egui pass, retaining its actual
input events if an intermediate pass was discarded. Both crosshair
configure/publish now return a changed-dispatch flag, and navigation
publish reports pending one-shot work. The embedding can request one
follow-up repaint on a change (including crosshair departure) rather
than continuously repainting an idle layout.

The original `clampSyncedDateRange` and `centeredRange` functions are
ported with checked timestamps/arithmetic: identical observed time
ranges can map to different bar counts on the two intervals; replay
cutoff prevents a live source from syncing the receiver into future
data, while the original bounded source replay right margin is only
empty presentation space. Centering preserves the local logical width
and bounded right margin. A center in an unobserved gap is withheld
rather than snapped to an invented bar. Pending history (older/newer)
or a detached latest window yields an explicit `HistoryRequired`
result without changing raw data or asking a provider for it. The
outer authorized transport can later handle that separately. Latest
during replay means latest received closed bar, not the real market
latest; untagged, incomplete, replay-forming or stale windows are
ineligible.

The literal original frontend reference evaluates 12 range/cutoff
and 10 centering cases. Actual native two-widget tests deliver a real
wheel event (different intervals), unmodified plot click, latest button,
gate/retire a queued receiver on exact same-revision replacement,
reject echo, verify the replay target clamp and unavailable history
without any fetch, and exercise the changed-repaint flag on stationary
crosshair and departure. Test-only coarse data combines the existing
synthetic 1m fixture's rows; the production native client does no
aggregation. An explicit actual EGL capture shows both local viewport
positions, not live Shell subscriptions or a second observer.

```sh
node --experimental-transform-types crates/talyx_chart_native/tests/generate_layout_navigation_reference.mjs
cargo test --release --locked --manifest-path crates/talyx_chart_native/Cargo.toml --test layout_navigation
TALYX_NAVIGATION_CAPTURE="$PWD/layout-navigation.png" LIBGL_ALWAYS_SOFTWARE=1 cargo test --release --locked \
  --features headless-capture --manifest-path crates/talyx_chart_native/Cargo.toml \
  --test layout_navigation capture_native_layout_date_range -- --ignored --nocapture
```

## Replay: authoritative state, separate UI drains, and no premature resend

The original Chart worker delivers replay controls and actual price data
as separate ordered stream messages. On start/rewind it emits a replay
bars replacement before the new replay item; step appends/replaces actual
rows before announcing the advanced clock; stop announces live state
before the new live replacement. A client can paint between these
messages. The shared `Feed` retains the mode of its actual canonical
rows independently of the announced mode. On ordinary time bars the
latest received open must match the announced replay clock; projected
rows use their original source timestamp (a raw clock can advance
without generating another projected column). A lower replay replacement
also explicitly waits for the following lower clock rather than inferring
it from bars. A stale opposite-mode append/update cannot contaminate
the new row mode. Replay/live mode switches and rewinds retire old
worker indicator/comparison data; actual mode-tagged indicator rows
must belong to the current mode. Untagged legacy live indicator
fixtures remain supported; untagged replay rows are not accepted.

During an unmatched transition the shared `ChartScene` holds all
received price rows in the reducer, but removes old main-series
presentation and owned overlays, and displays a waiting label instead
of painting either old live/future bars or new bars before the matching
state. Valid canonical rows are installed only after the mode and clock
agree. Backend drawings with **all** preexisting anchors strictly
beyond the default original replay cutoff are temporarily hidden (not
deleted or edited); ordinary past/spanning drawings and newly received
authoritative Pine data remain distinct. This implements the original
default anti-spoiler for supported stored drawings, not the optional
web replay-hide override or local session-created drawing exception.
The chart has no new persistence behavior, withholds DOM, price overlays
and crosshair on a mismatch, and does not invent any missing bar,
indicator or future point.

The native replay request tracker also separates HTTP acceptance from
the corresponding fresh, coherent workspace/chart stream state.
A second action is disabled while a sent replay start/step/stop remains
unconfirmed, even after the HTTP reply. The current doc/series, newer
actual replay state, expected exact ordinary-bar start/open, advanced
clock or end state, and matching data window must agree; either arrival
order is accepted. An interruption is not retried and disables shared
control until explicitly enabled again. The user may explicitly stop
waiting after the request has returned and 65 seconds have elapsed;
the outcome is marked unknown, not silently resubmitted. This is
session-local control reconciliation, not a durable cross-process
request ledger or proof of attribution in a concurrent ordinary window.

The opt-in acceptance harness uses the actual isolated Host,
authenticated native window session, original Chart worker and a
synthetic Market fixture with 50 distinct closed candles. Two actual
committed fixture drawings and the original SMA worker are present.
The native test drives real start, step, restart/rewind, step-to-end
and stop through Controls and reads each actual Worker frame in its
own FeedBatch/scene drain. It checks data before HTTP and stream
confirmation, the exact canonical row prefixes, pending empty native
scene/owned layers during the real message boundaries, stored
anti-spoiler, and the original worker indicator recovery. The isolated
Host counts exactly the five typed requests and query-only reads
the original SQLite chart rows before/after; replay does not persist
a document change. Neither harness nor actual client uses a production
fixture route, private user profile, live provider, or notification.

```sh
PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/verify_live_replay_session.py
```

## DOM high-precision layout and native CPU paint baseline

The shared read-only DOM rail now measures actual egui mono-font
galleys before rendering midpoint and spread. When the two full labels
cannot fit with a gap, they occupy two disjoint rows; the ladder depth
budget accounts for the extra height. Each price/size/total cell has
its own measured clip/hit rectangle. Text uses its normal size first,
then a 9-point minimum, then an explicit ellipsis only if necessary.
Hovering exposes the complete original formatted value (not a newly
rounded price); no change is made to source precision, raw records,
depth math, cumulative quantity, or authorization. Both standalone
and embedded renderers use this same rail. The normal short midpoint
case retains the single-row layout. The existing original-web ladder,
quantity, height and price-format references still pass.

The real egui geometry test applies 20 decimal places to the existing
synthetic scoped fixture document, leaves the Market observations
unchanged, paints at persisted outer rail widths 248, 296 and 440px,
and checks the actual clipped label text rectangles for disjointness.
It additionally moves a pointer over an elided price and checks that
the actual tooltip paints the full formatted price; optional native
Mesa/EGL capture writes an actual 1120x800 rendered frame, not a mock.

```sh
cargo test --release --locked --manifest-path crates/talyx_chart_native/Cargo.toml --test dom_ladder
TALYX_DOM_PRECISION_CAPTURE="$PWD/dom-precision20.png" LIBGL_ALWAYS_SOFTWARE=1 cargo test \
  --release --locked --features headless-capture --manifest-path crates/talyx_chart_native/Cargo.toml \
  --test dom_ladder high_precision_dom_real_egui_text_geometry_and_full_hover_value -- --nocapture
```

The opt-in benchmark uses deterministic synthetic OHLCV and an existing
empty-indicator candle document; 10,000 and 50,000 closed bars are
installed via the actual FeedBatch/ChartScene code (not a fabricated
timing or a direct widget shortcut). The viewport is 1280x760 with the
default 120 visible bars. The input frames are constructed before the
timer; the first timer measures validated Feed reduction and scene sync,
and the second measures prepare_paint, egui run_ui and CPU tessellation.
It excludes fixture generation, JSON transport parsing, texture upload,
GPU rasterization, desktop input/display latency, and overlays. New
scene/context initial measurements use eight samples, warm same-time
forming updates and closed appends 40 each; p95 uses nearest rank
(the maximum of the eight cold samples). Canonical values, retention
at the 50,000 closed-row cap, forming/closed transitions, and empty
owned output counts are checked outside the timers on every sample.
No time threshold is asserted in CI.

Observed single cloud release run (Rust 1.101.0, AMD EPYC 7763,
9 logical CPUs visible, concurrent unrelated work on the cloud;
milliseconds, **not** an Electron or native GPU comparison):

| Closed history | Operation | Feed+scene p50/p95 | Paint+tessellation p50/p95 |
| ---: | --- | ---: | ---: |
| 10,000 | Initial new scene/context | 4.089 / 6.900 | 4.568 / 11.565 |
| 10,000 | Same-time forming | 0.018 / 0.027 | 0.813 / 1.133 |
| 10,000 | Closed append | 6.167 / 8.431 | 1.114 / 1.350 |
| 50,000 | Initial new scene/context | 20.777 / 92.281 | 6.820 / 14.966 |
| 50,000 | Same-time forming | 0.031 / 0.053 | 0.806 / 1.406 |
| 50,000 | Closed append | 22.001 / 32.277 | 2.534 / 4.473 |

All measured frames produced 527 egui shapes and seven tessellated
primitives. The appending cost grows with retained history despite
the fixed visible window: the present safe closed-append path rebuilds
the main series and resynchronizes row-dependent views. Same-time
forming is already incremental. A separate guarded closed-append
optimization should preserve duplicate/late correction, retention,
forming-bar overlap, owned overlays, local viewport/crosshair and
replay behavior, with the same benchmark and an exact full-rebuild
reference; this baseline intentionally does not weaken those guards.

```sh
cargo test --release --locked --manifest-path crates/talyx_chart_native/Cargo.toml \
  --test native_paint_benchmark actual_native_cpu_paint_10k_50k -- --ignored --nocapture
```

### Closed append: reuse validated render payloads, preserve widget replacement

The follow-up optimization is deliberately incremental at **canonical
render-row conversion**, not a different widget mutation API. A single
strictly newer closed row in an already coherent, complete live candle
window with no worker indicator/comparison dependency can reuse each
unchanged rendered row. Pre-append closed-row count must already meet
the original Outbox.split windowRows; a forming tick never satisfies
a missing closed replacement fragment. A merge scan checks timestamp, bitwise OHLCV,
lack of bar colors, and the exact three-field domain payload (including
null volume and source time) against the current reducer. It clones the
existing immutable payload Arc only after that comparison. A mismatched
or missing row is converted afresh. This also handles the 50,000-closed
row rollover and an already received newer forming bar correctly.
Corrections, multiple changed frames, reset, replacement, splice,
replay, special charts, local visual overrides and worker-dependent
outputs use the original full conversion path.

The original pinned widget's set_data, owned-overlay synchronization,
price formatter, crosshair generation retirement and return value are
unchanged. Its update/remove APIs have different event and
history-completion semantics and a chunked bar-limit eviction policy;
using them here would risk changing visible time/retention semantics.
This optimization still scans and replaces the canonical vector
(linear in retained history), but avoids rebuilding unchanged JSON
payload maps and frees the old vector without destroying every map.

The optimized tests use a separate full-conversion reference (same
actual document/revision attached to the drain to force the unchanged
full path), comparing complete renderer Bar values as well as actual
native visible logical and UTC ranges, shapes, forming/closed states
and the 50k rollover. They verify Arc identity for retained rows,
non-reuse on a closed correction and ambiguous batches, and repair
public-widget row mutations (OHLC, raw null/source metadata, colors,
timestamp). Malformed input still fails validation without a
presentation change. An actual two-scene pointer test verifies that
shared pointer generation still retires and the old peer cursor can
no longer dispatch after a payload-reusing closed append.

Same cloud paired benchmark, using the exact preceding Stage 33
release test executable and this candidate's release test executable
in sequential A/B/A/B order on the same host. Methodology and fixture
are unchanged (40 measured closes per run; synthetic plain candles;
CPU only; other cloud work and scheduling jitter present). Values are
milliseconds p50/p95, not cross-platform/native GPU or Electron
comparisons.

| History | Run | Old reducer+sync | Reuse reducer+sync | Old paint+tess | Reuse paint+tess |
| ---: | --- | ---: | ---: | ---: | ---: |
| 10,000 | A/B 1 | 5.701 / 8.529 | 1.625 / 1.845 | 1.161 / 1.684 | 0.853 / 1.147 |
| 10,000 | A/B 2 | 4.986 / 6.165 | 2.034 / 8.858 | 1.026 / 1.296 | 1.177 / 4.643 |
| 50,000 | A/B 1 | 23.249 / 31.938 | 8.835 / 27.287 | 2.604 / 3.499 | 2.615 / 4.364 |
| 50,000 | A/B 2 | 24.355 / 77.146 | 10.657 / 13.777 | 2.695 / 7.810 | 3.133 / 4.378 |

For the saturated 50k window, reducer+scene median fell by 62.0% and
56.2% in the two pairings, respectively; 95th-percentile reducer+scene
latency also improved in both, with evident scheduling jitter. At 10k
median improved in both, but one p95 was noisier than the baseline. No speedup is asserted for
the unchanged initial load or same-time forming path; no CI timing
threshold. All benchmark samples retained identical canonical payload
values and the same 527 shapes / 7 tessellated primitives. The full
widget replacement remains the safe path for exact chart semantics.


The literal original Python streams.split source is used to generate
the split-window fixture (101 closed rows, ten 10-row fragments and
one final singleton; reduced byte threshold 890 is test-only).
Original source SHA256:
030210fce30bdcfa2e71def5e1278b2a7f71c58f07be5fbc1020610c130a3b5f.
Generated fixture SHA256:
da2741c1ebef60454df8874ff8e5f39f8423ce5ee63797e6fec9c5283a2104a9.
Every prefix is delivered in its own UI drain; the singleton final
fragment must still fully convert. An adversarial early forming tick
is not allowed to make a missing closed fragment eligible. Only the
subsequent genuine close reuses payloads.

A separate 40-sample synthetic workload follows the actual Outbox
ordering (a close before the next forming tick). With both changes
in the same drain, the safe multi-change fallback still applies;
with separate drains only the close can reuse payloads. This is
measured independently of the original single-close benchmark, using
the final exact source on the same cloud:

| History | Drain order | Reducer+scene p50/p95 ms | Paint+tess p50/p95 ms |
| ---: | --- | ---: | ---: |
| 10,000 | Coalesced close + next forming | 5.074 / 6.147 | 1.020 / 1.419 |
| 10,000 | Split close | 1.713 / 2.131 | 0.789 / 1.062 |
| 10,000 | Split next forming | 0.060 / 0.080 | 0.824 / 1.217 |
| 50,000 | Coalesced close + next forming | 26.800 / 102.206 | 2.983 / 8.316 |
| 50,000 | Split close | 8.828 / 11.357 | 2.569 / 3.512 |
| 50,000 | Split next forming | 0.398 / 0.622 | 0.999 / 1.366 |

A coalesced close plus next forming remains the next concrete CPU
optimization opportunity. These are individual drain statistics, not
combined wall-time quantiles or a live transport throughput claim.

```sh
python crates/talyx_chart_native/tests/generate_closed_append_split.py
cargo test --release --locked --manifest-path crates/talyx_chart_native/Cargo.toml \
  --test native_paint_benchmark
cargo test --release --locked --manifest-path crates/talyx_chart_native/Cargo.toml \
  --test native_paint_benchmark actual_ordered_close_and_next_forming_one_or_split_drains -- --ignored --nocapture
```

### Ordered close and next forming in one UI drain

The subsequent guarded extension handles one strictly newer validated
closed candle followed by the next live forming observation in the
**same** FeedBatch. Its opening time must be strictly after the new
closed open and at or beyond its closeTime, with a valid non-overlapping
interval. If a newer forming row was already present, the incoming tick
must match its open; subsequent ticks at that same open may extend the
same batch. A changed update before the close, another closed append,
a different/overlapping forming time, a malformed row, a document or
price-format change, replay/reset/splice/replace, and any other changed
frame still invalidate the reuse path. The original pre-batch closed
windowRows guard, plain candle and indicator/comparison restrictions,
exact per-row validation, and full widget set_data and overlay/
crosshair retirement semantics remain unchanged. No extra data is
invented and no provider or backend route changes.

The existing Python source generator now also runs the original Outbox
using its real default budget. The generated synthetic recording has
four items: complete replacement, previous forming, close, and last
same-time forming after the close; an earlier same-time queued tick
is genuinely replaced by Outbox. Its fixture SHA256 is
7a8cd4d37fb87c12ebef9bc57ec83eb5e098cf8c2a6e7f2b51e9ac59c5f42ba7.
The earlier fragmented replacement fixture remains byte-identical.
Actual Rust scene tests exercise the recorded coalesced pair,
repeated same-slot updates at 1k and saturated 50k, retained Arc
identity, exact full-conversion independent reference, live/oldest/
backscroll native logical and UTC ranges, and all guarded fallback
cases. A real two-scene physical pointer sample is retired after the
coalesced close, with stale dispatch cleared. Original standalone and
split-drain regressions remain in the same suite.

Paired CPU measurements from the exact Stage 34 release test binary
versus the Stage 35 candidate release binary, same synthetic inputs,
viewport and 40 samples per condition, sequential A/B/A/B on the cloud.
The separate-row workloads are unchanged and timing is subject to
other cloud work and scheduling jitter. All runs produce exactly 527
shapes and seven tessellated primitives, and check canonical rows and
retention outside the measured timers. Times are ms, p50/p95:

| History | Run | Prior coalesced reducer+scene | Reuse coalesced reducer+scene | Prior paint+tess | Reuse paint+tess |
| ---: | --- | ---: | ---: | ---: | ---: |
| 10,000 | A/B 1 | 4.830 / 6.334 | 2.042 / 3.189 | 1.073 / 1.435 | 1.075 / 1.482 |
| 10,000 | A/B 2 | 5.823 / 9.741 | 2.065 / 2.657 | 1.109 / 2.858 | 1.071 / 1.359 |
| 50,000 | A/B 1 | 24.085 / 34.355 | 10.265 / 16.333 | 2.594 / 4.045 | 2.968 / 4.852 |
| 50,000 | A/B 2 | 25.850 / 33.485 | 9.689 / 15.561 | 2.997 / 4.269 | 2.809 / 4.452 |

Coalesced 50k reducer+scene medians decreased by 57.4% and 62.5% in
the respective pairings; p95 was also lower in both. For completeness,
the same benchmark's split-drain reducer+scene measurements were:

| History | Run | Prior split close | Reuse split close | Prior split forming | Reuse split forming |
| ---: | --- | ---: | ---: | ---: | ---: |
| 10,000 | A/B 1 | 1.702 / 2.170 | 1.777 / 2.694 | 0.061 / 0.091 | 0.194 / 0.408 |
| 10,000 | A/B 2 | 1.901 / 2.639 | 2.346 / 3.579 | 0.067 / 0.147 | 0.320 / 0.468 |
| 50,000 | A/B 1 | 8.570 / 11.814 | 9.899 / 13.080 | 0.436 / 1.538 | 0.414 / 0.610 |
| 50,000 | A/B 2 | 10.170 / 12.271 | 9.273 / 18.538 | 0.445 / 0.747 | 1.500 / 2.250 |

The standalone forming widget fast path is not changed; measured
non-coalesced numbers are noisy and no speedup or controlled precision
claim is made for them. This is still linear canonical vector
replacement, not constant time, a GPU comparison, or real market
throughput. The source-backed mixed benchmark above is the same
command used for both executable versions.

## Read-only stored alert history

The native Alerts rail has a separate **History** view of the original
Chart private `/alerts/log` endpoint. It is deliberately distinct
from the current connection's received `WorkspaceAlerts.fired` items.
It never creates, edits, pauses, clears or deletes an alert/log, never
evaluates alert conditions, and never sends a notification. The actual
stored name/timeframe, symbol, trigger/bar UTC time, numeric value,
message and per-channel delivery status are displayed as received
from the backend; unavailable values are not invented. The All filter
can include historical events for deleted alerts; specific filters
are chosen from the current verified workspace alert snapshot.

Reads are explicit **Refresh history** and **Load older** actions on
the existing scoped loopback Controls route (no arbitrary route,
redirect, proxy or separate provider credential). A request captures
the exact workspace snapshot epoch, approved local filter, private
serial ticket and exclusive before cursor. Only its exact current
response can install rows; switching filter, disconnection, health
failure, a new workspace snapshot or observed fired-cleared event
retires even outstanding reads. A new current-stream firing merely
marks a refresh hint; it is not appended to stored history. Reads
remain independent of the opt-in chart write/edit controls. All
pages are bounded (100 requested rows or remaining display capacity;
1,000 maximum, two MB response cap), strict newest-first/non-increasing
order, unique firing IDs, expected filter and exclusive before cutoff.
The optional cursor must be the actual oldest returned timestamp of
a full page and progress strictly older; a rejected page leaves the
verified prefix unchanged. No automatic retry or unseen page is
fabricated. Older pages use the original backend exclusive timestamp
cursor: when equal timestamps straddle a page boundary, the original
store may omit tied events. This native adapter does not pretend to
provide a lossless ID-based cursor that the backend does not have.

The acceptance harness seeds the **original** Store in a disposable
Host profile with synthetic historical records and placeholder
delivery statuses, invoking no alert evaluator or external
notification. It exercises actual workspace-scoped private history
reads, known filter/foreign filter, excluded cleared and foreign
workspace items, exact name/timeframe enrichment and the original
equal-timestamp cursor limitation. It compares raw persisted rows
before/after. For the fixture the actual original Host oracle returns
eight visible local stored events in one page, seven via the
exclusive timestamp cursor at a tied boundary, four when filtering
one alert, and zero for a foreign alert in the local workspace.
Source-generated oracle-only verification is separate from native
Controls/UI acceptance.

```sh
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_chart_native/tests/verify_live_alert_history.py --oracle-only
cargo test --release --locked --manifest-path crates/talyx_chart_native/Cargo.toml --test alert_history
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_chart_native/tests/verify_live_alert_history.py
```

In the tested native Linux window, the actual original Chart worker
provided the live **synthetic** fixture chart. Two physical XTEST
clicks opened History and activated Refresh; four tight OCR readings
of the real enabled button all returned `Refresh history`. The
actual scoped Host request returned eight stored rows; the window
displayed the recorded names, timeframe, UTC trigger and bar, value,
message and seeded channel delivery statuses. There was exactly one
GUI history request (limit 100); all six Rust native private-route
pagination requests matched the independent original Host oracle.
The isolated raw chart/object/firing records were byte-equivalent
before/after (SHA256
fee1328cebe7b4918e5b04f8c06538e74147456ad2ade3bb991bf49d99d81bc3
for the recorded test snapshot). No notification was emitted; the
fixture history channel statuses are synthetic existing records.
The GUI screenshot is the actual 1280x760 eframe output, not a mock.

A same-ID live delivery update is not treated as an extra historical
event. The read-only state test starts with one stored firing, sees
a status-only same-ID live event, displays a neutral refresh hint,
and ends with one updated firing on an explicit read. The count says
rows returned and the original tied-timestamp page-boundary warning
remains visible even after the last page.

To reproduce the actual GUI proof use an installed Xvfb, Xlib/Pillow,
Tesseract and exact locked Release binary. The harness creates its
own authenticated disposable TCP display (private random Xauthority,
no existing display or user profile), captures actual pixels and
validates the original read request:

```sh
cargo build --release --locked --manifest-path crates/talyx_chart_native/Cargo.toml
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_chart_native/tests/verify_live_alert_history.py --capture history.png --proof history.json
```

Final optimized locked regression: 116 ordinary Rust tests passed,
release build passed; the actual native history route and GUI
acceptance above passed, as did the five original isolated alert
update/reconciliation HTTP/stream failure/order cases (one exact
revision-guarded action each, no duplicate/firing). The prior
performance benchmarks and separate replay live acceptance remain
opt-in and were not rerun for this read-only feature. Screenshot
SHA256 417c1c7fe4bb549f7f079d7ad22e3008513e64cf02923cca50d4aaad41a03eb8.

## Explicit pause and resume of a single existing alert

The default Alerts rail stays read-only. A separate Allow pause / resume
opt-in replaces threshold-edit selection; Review pause/Resume exposes the exact
alert ID, instrument/series, old revision, state transition, comparison, expiry,
frequency and notification channels. Confirm sends only the typed original
private POST `/alerts/state` with `alertId`, `revision`, `state`. It preserves
the complete seven-field spec. Active→paused stops monitoring; paused→active
restarts monitoring and the original backend deletes its fired-bar dedup record.
The review specifically warns that enabled existing channels can deliver new
alerts after resume. No local evaluation or notifications occur.

Eligibility is deliberately narrower than the original general state route:
only a current exact instrument and series, compatible chart target, supported
single plain-price comparison, valid unexpired active/paused record without
outdated/reason/source flags, verified healthy workspace and coherent live
non-replay Chart. The entire before record and epoch are bound to the review.
Any record metadata, document identity, connection or snapshot change cancels
the unsent review. Price and state share a single dispatched revision ledger
and reconciliation state machine; history cannot start while an alert mutation
is pending. No speculative state change, bulk operation, auto-retry, create or
delete. A matching committed record and exact HTTP acknowledgement are both
required for causal confirmation; if acknowledgement is lost, matching
authoritative state is reported as observed, not attributed to this request.

Disposable original Host/Chart acceptance (impossible synthetic price and all
notification channels disabled), both transition directions under each of the
five existing delivery fault modes; original stale revision and foreign
workspace are rejected by actual Host. The prior threshold update test retains
its original path.

```sh
cargo test --release --locked --manifest-path crates/talyx_chart_native/Cargo.toml
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_chart_native/tests/verify_live_alert_reconciliation.py
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_chart_native/tests/verify_live_alert_reconciliation.py --state
```

For actual eframe/Xvfb UI verification, `--state --capture resume.png --proof state-proof.json`
exercises visible opt-in, review and confirm actions in a disposable workspace
for both directions. `--gui-only` repeats just this fixture. The native rail
shows revision 1 active to paused and revision 2 paused to active, threshold
987654 (synthetic bars at 100), zero notification channels/firings, and the
resume deduplication warning. Exactly two private state requests are audited;
the original durable record finishes at revision 3, all spec fields and
unrelated alert/chart rows unchanged.

### Explicit single close-price alert creation

Native creation is deliberately limited to the current canonical OHLCV candle
series. The original vocabulary identity hash must match exactly, with a
normalized timeframe and no earliest adjustment anchor/import/reference
substitution. The optional name, message, finite close threshold, comparison
and original frequency enum are reviewed in a complete canonical spec; no
expiration is added. All delivery channels default off, with an explicit
desktop-toast choice only. Sound and mobile delivery remain off. The original
Host evaluates the active alert and may fire it immediately; native code never
evaluates or delivers notifications directly.

Creation has no client-generated ID or idempotency key. Explicit confirmation
dispatches once, sharing the pending controls slot with threshold edit, state
changes and history. The before snapshot's IDs/revisions, epoch and exact
chart/instrument/series are checked again before dispatch. A matching already
existing spec or previously dispatched exact spec is blocked within the native
session. Only an exact new ID from successful HTTP **and** a matching
authoritative workspace record confirm creation. If HTTP is lost, matching new
records are displayed as unattributed candidates, even when there is exactly
one. If the workspace is unavailable the count is unavailable. No automatic
retry. Stop-waiting leaves the dispatched spec blocked for the session. This
is not cross-process exactly-once support; the original route provides no such
contract. No real user record or notification is involved in acceptance.

```sh
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_chart_native/tests/verify_live_alert_reconciliation.py --create
# optional real isolated GUI, Xvfb with prior CLI requirements
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_chart_native/tests/verify_live_alert_reconciliation.py --create --capture create.png --proof creation.json
```

## Second-round shared mounted Chart participant

`panel_participant` is a transport-free Chart-owned API for Shell's future
save coordinator, implementing the strict reusable portion of the original
`modules/chart/frontend/module.tsx::panelStateOf/prepareSave` and
`store.ts::settleCharts` contracts. It does **not** grant Host write access,
implement actual multi-store persistence, adopt chart IDs, or call
`/charts/save`. The original `/charts/save` can delete omitted chart IDs; a
partial/hidden/copy/adoption inventory is deliberately not accepted by this
first safe scope.

- `PanelState::parse` accepts the exact inner version-1 Chart panel state,
  validates unique complete ordered inventory/revisions/active chart and
  preserves every opaque layout/top-level field. Fixed existing inventory
  only. No saved-revision fallback for a missing live stream.
- `ChartPanelParticipant` is bound to an authenticated caller-supplied
  workspace/panel, Host boot, owner/presentation/module generations. New
  stream epochs retire old authority. A stale, inconsistent or incomplete
  document cannot be captured; dispatched unresolved edits remain blocked.
- Stage existing shared `Draft` / `StoredDraft` drawing reviews, revalidate
  them at explicit confirmation, emit one typed `Action` through
  `confirm_dispatch`. The embedding owns actual authorization/transport.
  `acknowledge` binds the exact action and HTTP response, and `observe`
  settles only the matching canonical feed/document revision and drawing
  records. An error or ambiguous action never auto retries. The UI owns
  clearing any specific local draft, not the participant.
- `settle` distinguishes Ready / Waiting (opens and dispatched commits) /
  Blocked (unconfirmed local review, uncommitted geometry or unresolved
  failure). `prepare_save` creates an operation/scope/revision-bound capture
  with all live chart revisions. `capture` revalidates exact generation
  and contents. Cancel invalidates the local token while preserving unsaved
  state. `on_verified_saved` accepts only an exact matching independently
  verified **coordinator-supplied** receipt, updating a local baseline; replay,
  wrong scope, changed observation and wrong persisted state/digest fail.
  This is not a durable transaction, a real module onSaved hook, a Host
  authorization check, or claim of cross-store atomic rollback.

After a transport response arrives, call `observe` on the authoritative
current feed again (including stream-before-HTTP ordering). If the Host
commit cannot be safely attributed, require independently verified recovery
and a new mounted scope; do not clear sticky failures merely on reconnect.
Shell continues to own the real authenticated writer, all module
participants, transaction admission, durable journal, rollback and recovery.
The current standalone chart window does not receive a complete mounted
PanelState from Host and therefore does not fabricate one or invoke
workspace saving; the shared contract is intended for the actual Shell
adapter.

Tests:
```sh
cargo test --release --locked --manifest-path crates/talyx_chart_native/Cargo.toml --test panel_participant
# Disposable original Host + original official Chart and synthetic Market:
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_chart_native/tests/verify_live_panel_participant.py
```

The original Host fixture opens two actual charts, commits the exact shared
stored drawing action through existing authenticated native Controls, waits
for real document revision, captures complete panel revisions and opaque
fields, then cancels the local capture. It checks unchanged peer/saved fields
and does not call actual workspace Save. Unit tests separately exercise the
receipt matching contract without claiming a real persistence transaction.

### Shared drawing edit acknowledgement (standalone and mounted participant)

`drawing_commit::DrawingReview` and `SentDrawing` now provide the same
typed, transport-free acknowledgement/authoritative reconciliation state
machine to both the standalone `NativeChart` and the mounted Chart panel
participant. Only the embedding transport dispatches the reviewed fixed
Chart command. HTTP success by itself is insufficient; exact chart ID,
next revision, active drawing group, absent synced peers and the reviewed
record must match the actual authoritative current document. Added records
may carry original backend model defaults, but every explicit reviewed
field must remain; stored-anchor updates preserve the other fields, and
removal requires precisely the reviewed record to be absent in the confirmed
source revision. Both HTTP-before-stream and stream-before-HTTP observation
orders settle identically. A lost/malformed response, explicit backend
rejection or advanced/different record is never reported as confirmed and
never automatically retried. Standalone local geometry is removed only after
confirmed addition and only if the local geometry still equals its review.
A user may stop tracking an unresolved intent without clearing its dispatched
record/revision ledger. The original Chart document edits and workspace save
remain separate; no new Host authorization or production writer is introduced.

The actual disposable Host participant fixture additionally exercises a real
native drawing add via the shared reconciler, consuming the canonical stream
before polling HTTP; prior two-chart capture/cancel remains verified. Unit
cases check response order, stale/rejected/lost acknowledgement, wrong
returned record, exact original default normalization, and advanced revision.

### Stage 42 – shared drawing editor presenter and exact Host snapshot revision

The standalone window has no second copy of drawing selection, anchor editing,
review text, confirmation buttons or cancel/stop-tracking controls. The Chart
crate exposes `drawing_editor_ui::DrawingEditorUi` to a mounted native Shell.
It accepts a borrowed `EditorContext` (current chart/feed, explicit mode,
owner-supplied readiness, reviewed records, and sent ledger), and returns
typed `EditorEvent::{Review, Confirm, CancelAdd, CancelStored,
StopTrackingAdd, StopTrackingStored, Error}`. The presenter has only local
selection/opt-in/text state: it cannot dispatch HTTP, acknowledge, mutate a
Chart, update the sent ledger, or save a workspace. Standalone explicitly
revalidates the exact pending review and its sent ledger before queueing
a typed action through its original transport. Shell must instead stage
the shared review with its authenticated ChartPanelParticipant,
confirm_dispatch and use the participant's single tracker; current observer
mode cannot emit edit events. Mode changes invalidate the UI selection;
read-only stored anchors are disabled. Offline examples have no Host actions.

The workspace coordinator now uses `WorkspaceRevision::parse(Option<&str>)`
for the original Host's full lowercase 64-digit SHA256 SavedInfo.revision
(or explicit unsaved None), not a numeric Chart document revision. No
truncation, numeric increment, or fabricated hash. A verified receipt
must contain a saved revision; changed panel state cannot reuse the old
snapshot hash. An unchanged saved workspace may keep the same hash.
Chart revisions remain numeric and independent. Hash shape validation is
not authentication; only the external coordinator can verify the actual
Host transaction and its durable outcome. The disposable original Host
fixture creates a baseline snapshot and compares it byte-for-value after
native capture/cancel; native never performs a workspace save.

### Stage 43 – single mounted editing ledger and borrowed presentation

`ChartPanelParticipant::editor_view(chart_id, epoch, &feed)` returns the exact
per-slot coherence, ready/pending/terminal outcome and failure, plus borrowed
sent IDs and stored revision keys from the participant itself. The
`EditorContext::from_slot(chart, mode, owner_ready, busy, &view)` adapter
uses the **same exact borrowed Feed** and review object; Shell need not
recreate the standalone review tuples or maintain a parallel sent ledger.
The external owner must supply independently authenticated mode/readiness;
a locally coherent view does not authorize a network action or a save.

The participant marks an exact scope/record/local ID dispatched once
before returning its typed action. A reviewed but undispatched intent can
be cancelled without error. Explicit `stop_tracking(&intent)` is only for
the exact dispatched intent, preserves OutcomeUnknown and the sent ledger,
blocks prepare indefinitely, and cannot be repaired by a late HTTP reply,
a matching stream frame, or reconnect. Owner revocation or transport failure
likewise retires a pending dispatched edit as unknown. Terminal results
include the exact intent, epoch, and disposition; the original owner must
retain unresolved outcomes across creation of a new participant/owner scope.

`SlotEditView::retire_confirmed_local` calls the same Chart-owned exact local
geometry removal guard used in standalone. It requires a Confirmed terminal
outcome, exact current document/group/next revision and original epoch,
and the original local geometry; no unknown/rejected/stale/altered geometry
is deleted. The owner separately reports any remaining local drafts, so
clearing one exact local drawing is not a workspace save-ready assertion.
No Host route or production writer changed.

### Native indicator catalog and reviewed instance settings

The standalone native Chart exposes an **Indicators** window backed by the
original authenticated `/indicators/catalog`. It groups built-ins, displays
user entries, searches title/short name/description and ID, and keeps preview
favorites locally. An unavailable/error entry is not runnable. The
original Market capability table is respected conservatively with coverage
unknown; Market-only/derived/signal-channel entries and user-script execution
remain outside this migration gate. The original Python Chart/PyneCore
worker remains responsible for calculation, definitions and output metadata.

For a supported built-in, the Chart-owned shared `indicator_editor` prepares
an exact revision-bound `indicator.add` with the original scalar defaults and
overlay/new pane placement. The instance editor accepts typed params and
authoritative output metadata for style overrides, visibility and a separately
reviewed defaults reset. It never modifies the Feed as an optimistic result.
Cancel discards the local draft; unlike the original web frontend's immediate
settings edits, native edits intentionally use an explicit reviewed commit.
Time params use UTC milliseconds and unsupported input forms are not guessed.
Existing records/panes/drawings are checked; an indicator-update that would
prune an unrelated unoccupied pane is refused. Both HTTP and the matching
authoritative next document revision are required to confirm. Unknown/lost
acknowledgements and disconnects block repetition in that editor scope.
Original chart document and workspace persistence remain distinct.

Embeddings may use `Catalog`, `SettingsDraft`, `Review`, `Sent` and the shared
`Editor` presenter. The caller supplies actual owner readiness, serializes
one typed `ReadIndicatorCatalog` or `CommitIndicator` action using the existing
Chart transport, calls `sent` only after successful admission and `receive`
only with the original receipt, and must call `interrupt` when scope is
retired. No new Host endpoints, session/permission logic, Market routes or
Shell ownership are introduced; Shell integration is a separate exact pin
and lifecycle gate.

Tests (disposable synthetic Market and original Chart/Host):
```sh
cargo test --locked --test indicator_editor
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_chart_native/tests/verify_live_indicator_editor.py
# optional actual isolated native screenshot (requires the compiled binary and Xvfb):
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_chart_native/tests/verify_live_indicator_editor.py --capture indicator-settings.png
```

No claim is made for complete user-script editing/source file operations,
live provider capability selection, external signal setup, persisted panel
favorites, generalized multi-chart indicator changes, or all platform input
and accessibility behavior.

Acceptance of this feature: locked release compile-check of tests and
formatting passed; the targeted functional test build was **unoptimized**
with debug info disabled, using the exact locked dependencies. Four new
native tests pass. In the actual disposable original Host/Chart Worker, 55
definitions were returned; a reviewed built-in SMA was added at revision
2 and original Pine rows appeared; the input period and original plot
override were committed at revision 3, observed in reverse response
order, and recomputed original Pine rows appeared. The original SQLite
document, peer Chart and saved fields plus Host snapshot comparison showed
no unrelated changes. A first run correctly reported Unknown after an
actual HTTP 200 because the expected drawing group normalization was
wrong. A fresh isolated diagnostic and the original commands source
confirmed that empty groups are removed; the corrected final original
workflow passed. No automatic repeat or relaxed revision/receipt check.
Optional native Xvfb display showed the actual SMA and new Indicators
window, but the physical OCR driver did not complete the settings click.
That optional visual capture is not proof of full physical UI acceptance.
Linux fixture only; no full optimized execution benchmark or platform
release claim.

#### Mounted editor capture/retirement handoff

For the actual Shell owner, `Editor::capture_state()` and
`capture_blocked()` expose only coarse participant readiness. A read-only
catalog request does not block capture. A selected instance/editor draft
(even unchanged), unsubmitted review, pending admission/receipt, or uncertain
dispatch blocks capture. Check the same exact mounted owner's state during
both prepare and capture; the existing ChartPanelParticipant and original
Host workspace admission remain separate and must also pass.

`Editor::retire_owner()` returns the coarse `OwnerRetirement` receipt only
after the embedding's original authorized discard/owner revocation. It
reports discarded local draft/review rather than silently claiming readiness.
On `DispatchedUnknown`, carry that receipt into the replacement editor
with `inherit_retirement`; an old response, connection interruption, clean
retirement receipt, or catalog refresh cannot clear that inherited outcome.
The external owner is responsible for independently verified recovery
before explicitly admitting a clean new owner. These helpers do not authorize
workspace persistence or expose draft content, and do not duplicate the
Shell's Host/session lifecycle. Two focused unit tests plus the previous
four indicator tests passed; actual composed product acceptance belongs
to the Shell integration gate.

#### Persisted original Chart configuration

The Chart-owned `chart_configuration::Editor` stages and reviews changes to
11 ordinary chart types, standard same-instrument minute/hour/day/week
intervals, regular/log/percent/indexed scale mode, inversion, scale side,
and precision (0–8 or Market default). The original `charts/commit` is the
only transaction; a matching HTTP receipt and authoritative document plus
complete presentation are both required. A new timeframe's original
backend-generated series identity is never fabricated by the client.
Timeframe changes exclude imported data, comparisons, research layers,
nonstandard price bases and unsupported intervals. Local drawing geometry,
other editor drafts or in-flight Chart operations block admission. The
standalone local visual picker remains a separate preview, not a saved edit.

The shared Feed now distinguishes exact same-canonical-row ordinary type
changes from projected/timeframe changes, matching the original standard
`flows.series_spec`. Only the same chart, instrument, series and projection
may retain canonical rows across a supported ordinary type switch. Existing
visual/indicator review identity and scene ownership remain strict; actual
new-series/projected generations still retire prior rows. Precision is
applied by shared `ChartScene`, with no change to canonical prices.

Linux functional acceptance (locked unoptimized test build, debug info off):
5 configuration tests, 45 existing stream parity tests, and original Host
plus Chart/Pine Worker fixture. Original revision 1 had 50 coherent 1m bars
and matching default Pine Volume values. Candles → line rev2 retained all
50 rows; 5m rev3 retired the old rows then installed 9 complete five-minute
bars with original backend identity and matching recomputed Pine Volume.
Log, invert, left and precision 3 committed through rev7; original live
status and no problem, unchanged peer Chart, saved SQLite fields and Host
snapshot. No workspace save from the native editor. The original minute
fixture was aggregated only in the disposable copied Market module. A first
real run exposed the original standard-feed type switch without replacement;
the targeted Feed correction passed. A separate startup failure traced to
the unpatched shared Pine runtime, not the configuration, and the final run
used the exact previously qualified Linux CP312 patched wheel solely in the
disposable module import root. Real provider, physical click acceptance,
Mac/Windows installation, range/custom interval/complex-type changes and
multi-chart propagation are not claimed.

```sh
cargo test --locked --manifest-path crates/talyx_chart_native/Cargo.toml --test chart_configuration --test stream_parity
# Point to an unpacked project-qualified patched PineCore wheel/site directory
# only if the original Host Python environment does not already contain it.
TALYX_NATIVE_PATCHED_PYNE_SITE=/path/to/qualified-patched-pyne-site \
PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_chart_native/tests/verify_live_chart_configuration.py
```
