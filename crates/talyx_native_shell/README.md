# TALYX Native Shell (Rust / egui)

This branch is the independent native **main UI** migration of TALYX 0.4.11, based on `4f0ef745`. It does not replace or modify the existing Electron application and does not depend on the Chart migration branch.

## Run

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

This is a working shell migration milestone, **not a full terminal replacement**. The native workspace layout preview uses the Host's normalized summary geometry and native tabs, not yet the complete Dockview splitter/layout engine. Module bodies (Chart, Market, Quant, Agent, Developer) are intentionally labeled placeholders until their own Rust UI ports arrive. The Community discovery/download/install, complete Dockview parity (arbitrary nested splits, drag/resize and popouts), mounted module state flush and saved-layout resave, Host workspace close/stop actions, native action registration, settings sync, tray/installer and update workflow are not ported. Existing saved layouts are preview-only except explicit revision-guarded renames. Scratch previews are session-only until explicitly saved as a new layout. The app never writes existing module data or closes a Host workspace automatically. The original Electron execution path remains the supported full terminal in the meantime.

HomeStone's original animated WebGL shader and exact Inter/JetBrains Mono fonts are not yet ported; the native mesh and default egui fonts preserve the dark/light palette and proportions without browser rendering. Additional native OS/window packaging and visual parity should be validated on macOS/Windows/Linux.

## Verification

```sh
cargo fmt --manifest-path crates/talyx_native_shell/Cargo.toml --all -- --check
cargo test --locked --manifest-path crates/talyx_native_shell/Cargo.toml
cargo build --locked --manifest-path crates/talyx_native_shell/Cargo.toml
```

The six routine Rust integration tests cover binary Host framing, a loopback WebSocket server with a real-shaped saved record and origin, endpoint allowlisting, native workspace model validation/readonly behavior, normalized tile mapping, layout-v6 serialization and equal split semantics, and headless egui Home rendering at 1180×760 and 540×530. The optional real Host smoke script uses a temporary data directory and in-memory secrets with all module processes disabled. It seeds one disposable saved workspace and invokes the built native executable:

```sh
# Use the project's Python environment and set PYTHONPATH to the repository root and sdk/.
PYTHONPATH="$PWD:$PWD/sdk" python crates/talyx_native_shell/tests/live_host_smoke.py
# Also test real open/save/rename, stale revision and duplicate-name rejection, inside the disposable Host only:
PYTHONPATH="$PWD:$PWD/sdk" python crates/talyx_native_shell/tests/live_host_smoke.py --mutations
```

## Next migration steps

1. Integrate native module-view registrations (including the independent Chart branch) and process-aware lifecycle.
2. Extend native docking from Tabs/Columns/Rows to arbitrary nested splits, resizing and drag/reorder; implement existing saved-layout edit/save with module flush and rollback invariants.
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
