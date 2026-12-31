# TALYX Native Shell (Rust / egui)

This branch is the independent native **main UI** migration of TALYX 0.4.11, based on `4f0ef745`. It does not replace or modify the existing Electron application and does not depend on the Chart migration branch.

## Run

Requires Rust 1.95+, and a native desktop with supported OpenGL and windowing libraries. Linux additionally needs X11 or Wayland and the system graphics stack. From the repository root:

```sh
cargo run --locked --manifest-path crates/talyx_native_shell/Cargo.toml
```

This opens the native shell offline, without made-up workspace or module data. To read the real Host's saved workspace catalog, start TALYX Host through the existing development workflow (see [development.md](../../docs/development.md)). A disposable test Host can instead run with its own data directory:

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
* Workspaces search, recent card, installed-module catalog search, native preview tabs, new session-only scratch workspace, add/remove module placeholders, theme switch.
* A Rust WebSocket adapter uses the same window handshake protocol as `web/src/kernel/bridge.ts` and the existing `platform.workspace.list`, `platform.modules.definitions`, `platform.workspace.list_open`, and `platform.workspace.load` capabilities. Network reads run off the UI thread and use bounded TCP I/O timeouts. Only direct loopback endpoints and local origins are accepted, and no credentials or desktop tokens are copied.

## Boundaries

This is a working shell migration milestone, **not a full terminal replacement**. The native workspace layout preview uses the Host's normalized summary geometry and native tabs, not yet the complete Dockview splitter/layout engine. Module bodies (Chart, Market, Quant, Agent, Developer) are intentionally labeled placeholders until their own Rust UI ports arrive. The Community discovery/download/install, workspace persistence and lifecycle writes, native action registration, settings sync, tray/installer and update workflow are not ported. Scratch previews are session-only; saved workspaces are read-only. No existing user data is changed. The original Electron execution path remains the supported full terminal in the meantime.

HomeStone's original animated WebGL shader and exact Inter/JetBrains Mono fonts are not yet ported; the native mesh and default egui fonts preserve the dark/light palette and proportions without browser rendering. Additional native OS/window packaging and visual parity should be validated on macOS/Windows/Linux.

## Verification

```sh
cargo fmt --manifest-path crates/talyx_native_shell/Cargo.toml --all -- --check
cargo test --locked --manifest-path crates/talyx_native_shell/Cargo.toml
cargo build --locked --manifest-path crates/talyx_native_shell/Cargo.toml
```

The five Rust integration tests cover binary Host framing, a loopback WebSocket server with a real-shaped saved record and origin, endpoint allowlisting, native workspace model validation/readonly behavior, normalized tile mapping, and headless egui Home rendering at 1180×760 and 540×530. The optional real Host smoke script uses a temporary data directory and in-memory secrets with all module processes disabled. It seeds one disposable saved workspace and invokes the built native executable:

```sh
# Use the project's Python environment and set PYTHONPATH to the repository root and sdk/.
PYTHONPATH="$PWD:$PWD/sdk" python crates/talyx_native_shell/tests/live_host_smoke.py
```

## Next migration steps

1. Integrate native module-view registrations (including the independent Chart branch) and process-aware lifecycle.
2. Migrate native docking, split/resizing, layout-v6 restoration and save with revision/module flush/rollback invariants.
3. Restore settings, workspace lifecycle, community actions, status notifications, session reconnect/events and close confirmation semantics with Host contracts.
4. Replace Electron process bootstrap and add native installers only after parity testing.

The Host and existing platform contracts remain the source of truth; do not build a second competing workspace database.

### Actual offscreen screenshot capture (Linux Mesa)

When a desktop display is unavailable, capture the **same native egui Home and Workspaces paint output** with the Linux EGL surfaceless renderer. This uses Mesa software OpenGL, not browser screenshots or simulated UI drawings. The renderer consumes the actual application's tessellated egui shapes and texture updates, and reads the final RGBA framebuffer into PNG.

```sh
LIBGL_ALWAYS_SOFTWARE=1 cargo run --locked \
  --manifest-path crates/talyx_native_shell/Cargo.toml --example capture_shell -- output/native-shell-shots
```

Optional live read-only Host URL and origin can be supplied as the second and third example arguments. Output files are `talyx-native-home.png` and `talyx-native-workspaces.png`. The preview uses an actual simulated pointer click on the Workspaces navigation item between captures. The screenshots exclude any OS window frame and require a Linux Mesa EGL installation. Use a disposable Host when capturing test data; do not share private workspace names without permission.
