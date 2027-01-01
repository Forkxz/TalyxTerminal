# TALYX Host native read-only catalog (Stage 54)

This is an explicit Linux developer-preview replacement of the original
Host-owned discovery and catalog publication boundary. It is not a new
module registry, business module, SDK, worker process manager, routing
authority, or full Rust Host.

In the selected path Rust actually executes:

* official/installed root candidate discovery, hidden-directory exclusion,
  original manifest-presence filter, per-root lexical order and official
  before installed;
* lexical standard JSON decoding for discovery-time module manifest and
  contract documents, preserving object insertion order, duplicate-key
  last value and arbitrary-precision number text;
* original loaded inventory/state and unreadable entries for
  **platform.modules.list**;
* original ordered module definitions and platform synthetic definition,
  digest-keyed asset addresses and unchanged manifest/contract objects for
  **platform.modules.definitions**;
* ordered enabled-module extension projections for
  **platform.catalog.implementations**, including actual SDK worker
  extension-change notifications.

Python remains the single original authority for the exact v5 JSON
schema, version and contract identity checks, previews, locales,
authoring guide/docs, official digest and installed fresh digest,
duplicate registration, disabled-state persistence, startup and dependencies,
installation/reload/upgrade/removal, router/permission enforcement and
worker process lifecycle. Rust receives original loaded manifest/contract
and supervisor facts, not new credentials or serialized worker state.
No Market code, provider, data source or Chart algorithm changes.
Original default Python paths and public schemas remain unchanged.

## Explicit selection and limits

The Host accepts both local options, or neither (default Python):
```sh
cargo build --manifest-path crates/talyx_host_catalog/Cargo.toml --release --locked
binary="$PWD/crates/talyx_host_catalog/target/release/talyx-host-catalog"
python -m host --data-dir /absolute/disposable/data --user-dir /absolute/disposable/user \
  --native-catalog-binary "$binary" \
  --native-catalog-sha256 "$(sha256sum "$binary" | cut -d' ' -f1)"
```

Use a genuinely private disposable profile and the existing original
Host environment. The example launches normal configured official
workers as the original Host does; the automated acceptance below
selects only local fixture workers to avoid any real provider or account.
This explicit preview does not imply support for actual user profiles,
platform packaging, Mac or Windows.

The Host preflights absolute local binary, regular file, exact
SHA256 and Linux sealed memfd. The same bytes are executed on each
bounded synchronous request with no unrelated inherited file descriptors,
no inherited credential environment, no remotely selectable executable or
new public action. SHA256 establishes the locally configured executable
identity; this is not an independent sandbox for arbitrary untrusted
native programs. The opt-in is intentionally explicit and the selected
engine never silently falls back to Python, including failure during
discovery. A failed extension notification is logged and omitted rather
than reporting an already completed original lifecycle operation failed.

The original Python invalid-JSON diagnostic is reproduced only after
the Rust decoder rejects malformed input; Python is not used as an
alternative success parser. Preview limits: standard finite JSON only,
64 MiB request/response, 4096 catalog entries, supported valid UTF-8 names.
Python-specific non-standard NaN/Infinity, lone Unicode surrogates,
extreme parser limits, invalid UTF-8 paths and unusual filesystem
errors may refuse closed rather than produce an identical Python-specific
result. In particular an internal arbitrary-precision serde number map
key is rejected instead of being misinterpreted as an ordinary number.
No performance gain is asserted; the selected subprocess boundary is
synchronous and still has startup and serialization overhead.

## Actual original Host verification

The disposable fixture uses the **unchanged original Host, WebSocket
bridge/origin handshake, original schema validators and two actual
Python test workers**. The fixture adds a watcher to a disposable copy
of the existing echo worker and regenerates its contract; no repository
business module is changed. Official Chart and Market manifest, contract,
locale/guide/preview/digest metadata is read unchanged from the original
repository and both business workers remain stopped. Run:

```sh
export PYTHONPATH="$PWD/sdk:$PWD"
export TALYX_HOST_CATALOG_TEST_BINARY="$PWD/crates/talyx_host_catalog/target/release/talyx-host-catalog"
python crates/talyx_host_catalog/tests/live_host_catalog.py
cargo test --manifest-path crates/talyx_host_catalog/Cargo.toml --release --locked
```

Actual test results: locked optimized Rust 2/2 and Release build pass.
Both default Python and selected Rust original Host WebSocket fixtures pass
11 list rows, 8 definitions and identical original malformed JSON,
contract, schema and duplicate diagnostics. Both actual workers become
ready, unstarted official/disabled installed states remain stopped, and
normal user caller protection still holds. Exact same-instant original
Python oracle equals all actual Rust outputs, including genuine process
PIDs and installed asset digests. Across the two genuine Host runs, only
different worker PIDs and fresh installed digests are normalized.
Original ordered manifest/contract object keys and values match the
original on-disk declarations. The real original disable action on a
disposable installed fixture produces the exact updated extension catalog,
and the actual echo worker receives that update via SDK watcher and
independently reads the same catalog. The real selected path calls Rust
discovery once, lexical decode 25 times, definitions 4, list 2, extension
projection 7. Wrong executable digest refuses before Host store writes;
selected simulated transport failure returns unavailable without Python
fallback, and unrelated ordinary worker calls remain functional. Direct
native checks cover all process states and problem fallback; unknown and
duplicate requests refuse; large integer, order, duplicate keys match;
non-standard NaN and internal serde reserved key refuse. The original CLI
requires both explicit binary options before profile creation.
Local default regressions: 19 passed and one existing Windows-only
held-open-file uninstall case skipped (Linux).

## Stage 55: dependency graph planner

The same explicit selected Rust catalog now owns the existing pure Host
`Catalog.check_dependencies` and `Catalog.dependents` computations.
Each decision uses a fresh snapshot of the original installed catalog,
including disabled modules, and the ordered proposed requires map.
Python maps the structured missing / cycle / OK decision to the exact
original localized error code and message. Required missing/disabled
dependencies preserve declaration order and take precedence over cycle
checks. Optional missing dependencies do not block readiness. The
reachable DFS traverses **all** edges, including optional and disabled
modules, sorted by dependency id, with the proposed module's edges
replacing its original declaration. It reports the same first back-edge
on the reachable stack, not an unrelated cycle. Dependents are sorted,
enabled, nonoptional direct dependents, excluding the queried module.
The original require_enabled=false path is preserved for only-subset
startup and disabled reload/upgrade. No new routing/authorization,
module mutation or process lifecycle is implemented in Rust. The
original Python install, upgrade, rollback, enable/disable, uninstall,
reload and startup code calls this pure planner at its existing checks;
default Python implementation remains unchanged. A selected native
failure returns unavailable and cannot grant permission or fall back.

Graph limits: 4096 loaded modules, 65,536 input edges including proposed
edges, 512 reachable DFS stack depth; overly large or malformed selected
facts fail closed. This explicitly bounded native prototype does not
promise Python-specific recursion behaviour at extreme depths.

Actual differential tests use the original Python Catalog as oracle and
real sealed Rust process, exhaustively cover 3^4 directed two-node
edge classifications (missing/required/optional), four enabled masks,
both queried/proposed modules and both required-enabled modes, plus
192 seeded larger graphs with replacement, missing and ordered names,
unreachable cycles and Unicode, actual English and zh-CN platform
diagnostics, duplicate fact and over-depth refusal. The genuine
original Host dependency fixture starts only local synthetic modules,
uses actual WebSocket and Python worker processes, and exercises native
decisions in the existing lifecycle, including a real worker startup
failure and original rollback. No Market/provider or Chart code/data.

Run with the Stage54 selected test binary:
```sh
python crates/talyx_host_catalog/tests/dependency_parity.py
python crates/talyx_host_catalog/tests/live_host_dependencies.py
```

### Actual Stage 55 acceptance

Locked optimized Rust 5/5 tests and Release passed; exact executable
SHA256 `bfd3b7008bc7a7c85a0767cfc37110acafa75b0843efc2ecef5c59c0b4049877`.
The actual differential oracle passed **2,852** operations: 1,686
checks (380 missing, 1,129 reachable cycle, 177 OK) and 1,166 direct
dependents. Exact original English/Chinese localized diagnostics:
`a requires z_missing, a_missing, b` / `a 依赖 z_missing, a_missing, b`,
`a has a circular dependency on a` / `a 与 a 存在循环依赖`.
Duplicate graph facts and over-depth selected input refused.

Actual original Host default and selected-Rust fixtures passed identical
startup and lifecycle diagnoses with real isolated workers. Missing and
disabled required dependencies failed without a child PID; optional
missing/disabled workers and unrelated workers became ready; both
reachable optional cycles were refused. Actual user WebSocket disable
and uninstall were refused for a provider with two sorted required
dependents; after disabling those dependents, the provider was disabled
without blocking an optional client, required enable was refused, then
the original provider and clients were genuinely reenabled. A proposed
reload cycle was blocked before the old worker's PID changed; a valid
missing-optional reload regenerated/restarted the worker. Actual local
install and upgrade with missing dependencies were refused before
adoption or stopping old PID; valid original install and upgrade ran.
An intentional crashing new original worker caused real original rollback
to 1.1.0, preserving its saved fixture note. A disabled upgrade with
missing required dependency remained disabled/stopped, and its enable
was refused. Simulated selected planner transport failure prevented an
otherwise valid disable, without Python fallback or stopping that worker.
The actual selected path executed 23 native dependency checks and 7
dependents operations. The earlier Stage54 real catalog/worker visibility
regression passed, and 22 local original regression tests passed with one
pre-existing Windows-only held-open-file uninstall skip. No production
default activation, actual user profile, provider connection or
cross-platform packaging acceptance.
