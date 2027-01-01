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

## Stage 56: full pinned Manifest v5 schema and original contract identity

The selected Rust catalog now actually validates the **full existing
Draft 2020-12 module manifest v5 schema**, embedded from
`contracts/manifest_v5.schema.json` with exact SHA256
`852289809588f47ddb271b08599723ee6b7b2aa74bb4ee224f7035dd4ec52115`.
The Host sends the fingerprint of its current exact repository schema;
a stale schema/binary pair refuses. It cannot supply a new schema,
file path or resolver. The pinned general standard validator is
`jsonschema = 0.33.0`, with default features disabled: neither HTTP nor
file resolution nor reqwest is in the resolved feature graph. The
actual schema has no external references; objects declared opaque
(e.g. props/actions/descriptors containing a literal $ref) are not
interpreted as additional schema documents. The original full schema,
including negative-lookahead preview paths and nested properties/rules,
is used rather than a handwritten partial validator.

Original Python top-level object and manifestVersion diagnostics remain.
For a valid selected Rust schema result, the original Python schema
validator is **not called as a second success authority**. If Rust rejects,
the original Python schema validator is invoked only to reproduce its
exact ordered first-five invalid-module diagnostic. If Python would
accept a Rust-rejected edge, selected mode refuses explicitly; it
never adopts that Python value as success. The differential found nine
Python-valid final-newline regex-anchor variants that the standard Rust
validator refuses conservatively; those are documented as unsupported in
selected mode, not silently accepted. The earlier strict standard JSON
lexical bounds remain, including invalid/unsupported nonstandard input.

For `public/contract.json`, the repository has no separate formal
contract JSON schema. Rust now executes precisely the existing
`Catalog.load` contract identity boundary (object and declared module
id match); Python renders the same original invalid-module messages.
This is not validation of every action/stream/extension declaration,
which remains original generated contract and worker authority.
Original guide/docs YAML, locale dictionaries, preview file containment
and magic-byte validation/normalization, official asset digests, file
copy/extraction/path handling, dependency/permission and lifecycle
authority remain unchanged.

Selected manifest validation is now used in original discovery, local
package staging (and the existing remote-package staging handoff),
in-place install, reload, and the original contract generation and
install/upgrade paths. Selected contract identity is used in the
original catalog loads and generated contract reads. The default route
remains original Python; remote network sources were not exercised.
Only isolated local fixtures and unchanged official metadata were used.

### Actual Stage 56 acceptance

Locked standard Rust 7/7 optimized tests and Release passed. Exact
binary SHA256:
`d581045ac8b2341a3f1ef191a320b74d3161dd09c0fa07919fc8ff5ffec742b9`.
Actual independent full-schema Python/Rust differential passed 1,044
unique schema cases: 268 accepted by both, 767 invalid in both, nine
conservative Python-valid/Rust-refused final-newline regex variants,
**zero observed native accepts of Python-invalid schema**. This is
tested conformance, not an assertion of universal equivalence over all
possible JSON strings. Thirteen actual official and fixture manifests
decoded in exact original ordered form; 271 actual original diagnostics
and 16 contract cases matched, including English/zh-CN custom errors.
Malformed/nonstandard lexical input and exact wrong schema SHA refused.
Selected valid original manifest reads explicitly verified that the
Python success schema validator was not invoked.

Actual original Host WebSocket startup and local Python workers passed
both default and selected paths, with identical original malformed
manifest/contract/schema/duplicate diagnostics. Invalid manifest in
actual staged install, proposed upgrade, reload and in-place install
was refused; invalid contract identity in an upgrade refused before the
old worker PID stopped. Real selected valid local and in-place installs
and upgrade passed even with the original Python success schema validator
patched to fail. The original missing-file preview normalized to None
as before; the actual worker's stored fixture note survived a genuinely
crashing new worker and original rollback to version 1.1.0. The selected
actual path exercised 23 native manifest schema validations, 20 contract
identity checks and 45 lexical decodes. No real account/user data,
provider connections, production activation, or Mac/Windows acceptance.

```sh
export PYTHONPATH="$PWD/sdk:$PWD"
export TALYX_HOST_CATALOG_TEST_BINARY="$PWD/crates/talyx_host_catalog/target/release/talyx-host-catalog"
python crates/talyx_host_catalog/tests/manifest_parity.py
python crates/talyx_host_catalog/tests/live_host_manifest.py
```

## Stage 57: original Host capability route selection

Explicit existing Linux native-catalog opt-in now selects capabilities
for the original Host's incoming calls and subscriptions using the
sealed Rust helper. Its single-operation query contains only the exact
capability string, call/sub kind and current scoped declaration names.
No invocation body, caller identity, credentials, worker PID, endpoint
or live process state is passed. It returns a bounded route-kind plan;
it cannot invoke a capability or perform a write. The complete original
selection precedence is platform namespace first, then extension
implementation names (original split with a retained remainder), then
installed module action/event/stream declarations; subscription events
precede same-named streams. A missing namespace, action or stream keeps
the original localized diagnostic. A malformed one-colon extension,
unrecognized kind, malformed declaration inventory or inconsistent
selected response fails unavailable rather than silently accepting.
Original Python mode is unchanged.

The original Kernel router still invokes `Host.authorize` using the
original stamped caller. The existing dependency and trigger
exception, extension-owner and declared-caller checks, original effect
recording, actual worker enabled/failed/ready/starting selection and
endpoint identity, readiness queue, stream event delivery, response
validation, cancellation and restart handling remain Python.
A returned successful native plan must be consistent with the exact
local declaration, kind and namespace; only the current live Host can
obtain an endpoint. No caching or authorization expansion, including
writes through original authorized calls. The selector is a read-only
planner, not a blanket read-only restriction on existing legitimate
Host actions.

### Actual Stage 57 acceptance

Locked Rust optimized 8/8 tests and Release passed, exact binary
SHA256 `65bbb570a397f68f9349a20bd85f84b04e476d6b974d6ebac87dad8b1e2b7c0d`.
Actual original Host same-instant Python oracle versus native path:
4,396 combined resolve/authorize cases, 156 actual and special
capabilities, seven caller contexts (user, AI, code and modules),
both call/subscription, English/zh-CN and 28 disposable declaration
collision cases. All results matched (1,384 routes including exact
endpoint object identity/effects/event flag, 3,012 original errors).
Malformed extension/declaration inventory explicitly refused.

Real original Host/websocket/worker fixture on both paths proved
foreign origin refusal, exact user/workspace/module stamping and
impersonation refusals, actual module-only action, dependency denial
for foreign call/ordinary subscription while the original authorized
trigger subscription returns the exact cursor, genuine extension calls
and original input/output validation, actual event and stream
publication, missing/unstarted/disabled responses. A real installed
worker enabled, disabled and re-enabled with fresh endpoint. A changed
worker with stale generated contract failed activation, and the old
endpoint did not receive the next call. Only original contract
generation and reload admitted the new route. A real in-flight request
interrupted by worker SIGKILL received provider_restarted; the
supervisor recovered a different PID and current endpoint. Explicit
selected-unavailable response refused before original routing, no
fallback. Actual selected fixture recorded 4,021 native selections.

The sealed subprocess per selection is deliberately experimental.
Observed mixed direct route/authorization decision latency (including
Python denials before native selection) p50 2.596 ms, p99 4.619 ms in
the single isolated Linux run; not a full end-to-end throughput or
20 ms transport SLA acceptance. Original Python path remains default.
A bounded persistent or in-process native transport and original timing
tests are a prerequisite to making native route selection the default.
No live providers, user data, platform installer, Mac/Windows or
production activation are claimed. Market and Chart source unchanged.

```sh
export PYTHONPATH="$PWD/sdk:$PWD"
export TALYX_HOST_CATALOG_TEST_BINARY="$PWD/crates/talyx_host_catalog/target/release/talyx-host-catalog"
python crates/talyx_host_catalog/tests/live_host_routes.py
```

The previous Stage 54/55/56 actual catalog, dependency/lifecycle and
manifest/contract suites also passed on this exact binary (including
2,852 dependency and 1,044 schema corpus cases). The expanded default
original route/window/worker/lifecycle test run had 36 passing and two
failures. Both failures were reproduced with identical diagnostics in
a separate exact Stage 56 parent checkout (`82cfe35d196bc1f33f146542de52b890bf2c9343`)
using the same isolated cloud environment: original
`test_reloading_one_module_restarts_only_it` leaves a generated
contract stale while changing its handler; original
`test_upgrade_with_changed_requirements_rolls_back_offline_to_intact_old_venv`
fails contract generation with missing `pydantic` in its isolated
fixture virtual environment. No default path was changed to mask them.
The Stage 57 fixture specifically verifies the real stale-contract
rejection and subsequent correct original generation/reload lifecycle.
