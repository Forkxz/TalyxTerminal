# Talyx native Chart — milestones 1–2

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
enforced by Host's existing private route; the preview only subscribes to
the chart, and never submits broker orders or changes persisted Chart state.
Release packaging and independent native workspace/session creation are
future milestones.

Optional reproducible image capture on Linux Mesa/EGL (actual app paint,
no desktop display or mock image):

```sh
LIBGL_ALWAYS_SOFTWARE=1 cargo run --locked --features headless-capture \
  --manifest-path crates/talyx_chart_native/Cargo.toml -- \
  --capture-fixture crates/talyx_chart_native/tests/fixtures/demo.ndjson chart.png
```

Append `light` for a light screenshot. This is a Linux-only opt-in feature;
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
| Existing Chart document, live binary/text stream, explicit end, retry | Native transport + typed reducer |
| History replace/split/append/splice; corrected last bar; delayed close; separate forming update | Implemented and tested |
| 50,000 closed bar bound and one forming bar; UTC millisecond timestamps | Implemented and tested |
| Candles, OHLC, hollow, line, area, HLC, step and other standard document styles | Native renderer |
| Pan/zoom/crosshair, latest view, dark/light, price precision | Native widget and controls |
| SMA20, EMA50, RSI14, BB20 and basic trend/Fibonacci drawings | Local preview only; not Talyx persisted indicators/drawings |
| Heikin-Ashi/brick/Kagi/P&F/range | Existing backend projected bars; basic candles only until exact renderer parity |
| Backend replay/status/delay | Read/display state; playback controls and navigation not migrated |
| History backfill, multi-chart layout and synchronized crosshairs | Pending (existing web continues to provide these) |
| Backend Python/PyneCore numeric line outputs; comparison prices; basic panes | Implemented for static solid zero-offset line plots, display-time alignment, gaps, indicator errors, visibility, scale side/mode, and pane separation |
| Rich Pine plots (dynamic colors, histogram/area shapes, fill, hline, annotations, offsets, volume/percent specialized display), profile/heatmap | Pending and counted; not silently recast as ordinary lines |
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

- `cargo check --locked` and 11 Rust regression tests passed, including a local
  authenticated-route-shaped WebSocket server test, null-volume projected
  rows, headless egui rendering, revisions, reconnect, 50k retention, backend-computed series alignment, separate native panes and null gaps.
- `--headless-fixture`: 220 bars, 591 paint shapes on the first full frame; the synthetic fixture exercises SMA, RSI in a separate pane and a comparison on the left scale. A 1440×900 PNG was generated by Mesa llvmpipe using real egui_glow painting.
- Existing web and desktop TypeScript checks passed.
- Desktop suite: 24 pass/1 skip/1 fail (26 total), including both new native
  launcher tests passing. The exact existing Windows installer test also
  fails on an independent unmodified baseline checkout (22 pass/1 skip/
  1 fail, 24 total). That unrelated failure is not hidden or modified.

A physical native GUI integration on macOS/Windows, a production Host
session with live market data, and actual visual parity remain to be
verified. The headless test uses the widget's real paint path, not a claim
of completed native GUI acceptance.

## Subsequent milestones

1. Extend the basic backend plot/compare renderer to rich plot shapes and
   exact style/axis/legend behavior; support navigation and server-approved
   backfill; golden tests against original frontend semantics and contracts.
2. Persist native drawing/edit commands through Chart revision APIs;
   synchronize layouts, settings, pane axes and workspace state.
3. Port specialized projection display and orderflow/DOM controls without
   double calculation; validate backend indicator/replay/alert semantics.
4. Benchmark sustained 50k×8 charts, package macOS/Windows/Linux, then
   integrate with the separate native desktop-shell branch. Keep Electron
   fallback until the parity checklist passes.
