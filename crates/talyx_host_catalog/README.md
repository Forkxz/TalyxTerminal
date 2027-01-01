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

## Stage 58: bounded private persistent native catalog transport

Linux only. The existing Python default and the explicitly selected
one-shot sealed Rust process transport remain available unchanged in
authority. A **separate** opt-in adds one owned persistent helper for
the original Host lifetime:

```sh
# CLI syntax only; the ordinary CLI loads its configured official modules.
# A disposable data path alone does not disable provider startup. The actual
# isolated tests below use their own fixture root and explicit worker selection.
python -m host --data-dir /absolute/disposable/data \
  --user-dir /absolute/disposable/user \
  --native-catalog-binary /absolute/talyx-host-catalog \
  --native-catalog-sha256 EXACT_SHA256 --native-catalog-persistent
```

The CLI refuses the persistent flag without both executable and exact
SHA before creating a profile. A selected Host still verifies the
absolute no-symlink regular file and bounded exact SHA, executes its
already-read bytes from a single sealed memfd, and keeps only private
stdin/stdout pipes, the executable descriptor and a minimal LANG
environment. A changed source executable after preflight is not
reopened. No external listener, generic proxy, new action/dispatch
authority, caller/body/credential transmission, live route/catalog
cache, provider changes or production default switch.

Private frame: big-endian sequence u64 followed by length u32,
then the exact version-1 request (maximum 64 MiB). Sequence starts at
one and strictly increases; the response repeats the sequence and
includes the SHA256 of the exact request bytes. The Rust evaluator is
the same read-only implementation as one-shot. An exact bound rejection
returns an explicit rejected envelope, preserving operation-error
semantics without reusing a result. Wrong sequence/length/digest,
truncated frame, malformed/duplicate JSON envelope, pipe error, dead
child or deadline failure is terminal for this selected Host lifetime:
terminate/reap, no implicit respawn, fallback or replay. Existing
result-specific and Host authorization/endpoint guards remain original.
A single lock serializes requests, nonblocking partial reads/writes use
an absolute eight-second transport deadline (including lock admission,
frame write/read and final reply check), and closing the Host cancels
the pipe wait promptly. This is bounded synchronous IPC, not an
asynchronous scheduler or a guarantee against arbitrary CPU stalls.

Original Host start and close own child cleanup, including early
startup failure; exact Linux parent PID is checked on both sides of
PDEATHSIG installation. The helper dies even when stopped and unable
to handle ordinary EOF. No user profile, financial data source, Market
provider or Chart changes; no Mac/Windows activation or installer.

### Actual Stage 58 acceptance

Exact locked Rust optimized 9/9 + Release passed; binary SHA256
`3284dbd280ad87a3f16ee0cd1f50662a7a1a81257b1c598302a3b472f226f7eb`.

Genuine sealed helper verified actual executable hash, immutable seals,
actual parent PID and minimal environment, path replacement after
preflight, real 256 KiB partial pipe I/O, 40 serialized concurrent
requests on the same process and exact operation refusal followed by
valid request. Actual Rust refuses foreign parent, wrong sequence,
zero/oversize and truncated request header/body without response.
Twelve intentionally corrupt disposable executable peers test wrong
sequence/digest/duplicate key/envelope, oversize, truncated reply
header/body, death, actual eight-second timeout (8.006s), shortened
test-only partial-write deadline (0.257s), reply replay and foreign
digest even with matching new sequence. No reuse after such failure.
Actual stopped in-flight child closes/reaps; original Host.start
failure after child starts also reaps. A real authenticated original
Host/worker/window call with helper SIGKILL mid-flight receives two
unavailable responses, no fallback/restart and original business worker
unchanged. A distinct genuine original Host process was killed while
its owned helper was SIGSTOPped: exact kernel SIGKILL of that child
was observed and reaped by the isolated test subreaper, not merely EOF.
Normal actual Host shutdown in persistent tests also reaps child.

### Actual matched live workload, not a production SLA

Two sequential sets in forward/reverse order, each genuine original
Host and actual synthetic echo/consumer workers and authenticated
window. Same original 5-page warm-up, 300 requests through the real
two-hop worker path at 10,000 rows/page, concurrent worker ticks at
20 ms and Host loop elapsed probe at nominal 5 ms. All six tests
completed, selected modes each actually executed 301 route selections.
One-shot and persistent used the same exact Stage58 Rust binary.

Each latency cell below is **p50 / p95 / p99**, milliseconds.
Throughput is completed pages/elapsed wall seconds.

| Round | Transport | Pages/s | Page round trip | Tick latency | Loop probe elapsed |
|---|---|---:|---:|---:|---:|
| 1 | Python | 195.13 | 4.807 / 6.987 / 10.754 | 2.218 / 3.366 / 5.712 | 5.628 / 6.099 / 6.953 |
| 1 | One-shot | 103.24 | 9.138 / 11.149 / 19.872 | 2.250 / 4.307 / 9.314 | 8.436 / 9.999 / 14.416 |
| 1 | Persistent | 176.70 | 5.323 / 7.151 / 9.253 | 2.578 / 4.424 / 24.197 | 5.486 / 6.107 / 6.354 |
| 2 | Persistent | 175.68 | 5.393 / 7.283 / 9.678 | 1.907 / 3.559 / 9.368 | 5.432 / 6.062 / 6.394 |
| 2 | One-shot | 99.59 | 9.326 / 12.423 / 33.614 | 2.557 / 4.957 / 25.816 | 8.607 / 10.382 / 12.831 |
| 2 | Python | 195.84 | 4.897 / 5.937 / 10.245 | 1.769 / 3.224 / 4.041 | 5.507 / 6.093 / 6.472 |

Persistent improved pages/s by about 71% and 76% versus per-call
sealed processes, but remained roughly 9–10% lower versus Python.
Page and loop tail latency improved in these observed runs. Tick p99
was variable and one persistent round (24.197 ms) exceeded the
original timing test's 10 ms target. This is a substantial reduction
of process-launch overhead, not a universal performance claim or
full timing SLA; continue native mode explicitly opt-in.

```sh
export PYTHONPATH="$PWD/sdk:$PWD"
export TALYX_HOST_CATALOG_TEST_BINARY="$PWD/crates/talyx_host_catalog/target/release/talyx-host-catalog"
python crates/talyx_host_catalog/tests/private_transport.py
python crates/talyx_host_catalog/tests/transport_benchmark.py
# Run existing catalog/dependency/manifest/route acceptance fixtures
# using TALYX_HOST_CATALOG_TEST_PERSISTENT=1 or 0 for explicit mode.
```

All six prior corpus/actual Host fixtures passed independently with
both explicit native transports: 1,044 full manifest schema cases
(the documented nine conservative refusals unchanged), 2,852
dependency decisions and 4,396 route/authorization outcomes; original
catalog notifications, startup/install/upgrade/rollback and real
worker/extension/event/stream reload/restart acceptance remained exact.
In the matched direct mixed route/authorization corpus, one-shot
p50/p99 2.885/6.856 ms versus persistent 0.103/0.416 ms (includes
Python pre-denials; not page round trip). The remaining 36 original
default tests passed again, with the two exact inherited/environment
exceptions already reproduced and documented at Stage57 excluded,
and five deliberately out-of-scope tests deselected. Actual CLI
persistent-only invocation returned exit 2 without creating either
explicit disposable data/user directory.

## Stage 59: original public AI contract metadata projection

The existing explicit native modes (one-shot and private persistent)
now execute the complete original read-only `host/ai.py` tool input
schema projection, public Summary paths and action detail output-field
projection in Rust. The Python default remains the original functions.
This is contract metadata, not model inference, a new action, provider
integration, or permission authority.

Python first runs the original AI caller filter. One ordered batch per
module contains **only AI-visible action input/output schemas** and
their original shared public contract definitions; no invocation body,
caller/session/workspace identity, credentials, runtime values, action
effects/description/permission record or provider connection. Public
definitions can contain schema annotations, including definitions
shared with other declarations; only the reachable input definition
closure is returned. Slots bind the ordered results to the exact
visible inventory. Python checks slot count/identity, input schema
shape and sorted unique Summary paths. Detail uses Rust only after the
original Python `find` permission check for a visible action.

Rust preserves root ref sibling merge and insertion order; default
input object type only if absent; transitive, sorted local definition
closure (including nested recursive refs encountered once); existing
embedded definitions semantics; Unicode ordering and exact arbitrary
JSON integers. No external schema resolution. Summary marker and
path-local reference recursion, original union traversal, properties,
additionalProperties/items/prefixItems wildcard semantics are retained;
the public output is the original sorted-distinct Summary paths.
Output fields use original two-level property-depth bound (array items
do not consume property depth), original union-before-own traversal,
reference sibling override, first-seen path/kind order, last truthy
unit and exact JSON numeric truthiness. Root Summary on non-object
schemas remains empty; a missing local Summary ref is ignored as before.
Missing references that the original tool/field projection requires
are refused instead of guessed or omitted.

Selected metadata is bounded: at most 4,096 actions / 16,384 shared
definitions, two million traversal steps per batch, depth 128,
65,536-byte paths and the existing 64 MiB transport/output bound
(including conservative output budget). Cyclic root input refs (which
could loop in the original), malformed noncanonical branch/property
shapes, unsupported schema types/invalid field types, missing required
definitions and excessive bounds fail closed. No silent Python success
fallback or partial/truncated catalog. Existing native strict standard
JSON lexical bounds still apply. This is scoped generated-contract
compatibility, not all arbitrary noncanonical Python objects.

Original Python module enumeration, caller filtering, hidden names,
catalog version/cache invalidation, panel descriptions, paging, guide
text, annotations, MCP session/Host checks, `find`, permissions,
workspace checks and execution/dispatch remain authoritative. On
selected projection failure after an original lifecycle operation has
completed, its successful mutation is not misreported as failed:
the stale MCP instructions are replaced by an explicit unavailable
message and the current-version catalog has not been built. The next
authenticated catalog request refuses and a new MCP session receives
HTTP 503, without Python fallback or old listing. When the selected
metadata path becomes available a new catalog can be built. Selected
initial startup still fails closed if the necessary projection fails.

### Actual Stage 59 acceptance

Locked optimized Rust 12/12 tests and Release passed, exact binary
SHA256 `27b5d23c635e7c5d1a23ea19948fceb20cd2cfad3c278ed8f9dd680cec8bd3e9`.

For **each** native transport, actual static original platform and all
five official module public contracts plus three original generated
fixture contracts compared against independent original Python
functions: 9 contracts, 185 visible actions, 46 hidden excluded,
1,948 ordered output fields and four Summary paths, exact compact
JSON equality including map order and integer representation. A further
188 seeded edge input/Summary cases and 185 valid detail cases matched,
with original-invalid detail and selected root-cycle, missing reference,
depth, malformed schema, inventory and returned-slot refusals. Static
Market metadata was only read; Market/provider and Chart source were
not modified or started.

Genuine disposable original Host, real echo/consumer and installed
fixture worker, authenticated loopback window and real original
MCP HTTP JSON-RPC initialize/initialized/tools/list/DELETE verified in
Python, one-shot and persistent modes. No tools/call, model or provider
execution. All three observed ordered metadata results were
byte-equivalent: seven enabled modules, 133 visible action cards,
20 paginated responses, 134 MCP rows including its original control
tool, three initial visible action details and one additional detail
after actual installed-worker enable. Each selected mode recorded
29 successful ordered metadata batches and four native detail
projections. The actual boundary was inspected: only prefiltered visible
schema pairs plus public definitions; hidden detail denied before
projection. Original Python projection functions were deliberately
patched to fail in both selected modes, proving no successful
projection fallback. Actual isolated worker enable while metadata was
unavailable still completed, next authenticated catalog returned
unavailable, existing MCP session tools/list returned an error without
a result, and new MCP initialization returned 503; recovered metadata
on the same existing MCP session published the additional actual tool,
and disable restored the exact original catalog and MCP list. The explicit HTTP test did not open an
unnecessary background streaming GET.

```sh
export PYTHONPATH="$PWD/sdk:$PWD"
export TALYX_HOST_CATALOG_TEST_BINARY="$PWD/crates/talyx_host_catalog/target/release/talyx-host-catalog"
python crates/talyx_host_catalog/tests/ai_projection_parity.py
python crates/talyx_host_catalog/tests/live_ai_projection.py
```

Stage58 genuine private transport corruption/deadline/process-death
and cleanup gate passed again on the exact Stage59 binary. All six
prior corpus/actual Host fixtures passed in both one-shot and
persistent modes (1,044 full manifest schema cases including the
nine documented conservative refusals, 2,852 dependency decisions,
4,396 original route/authorization outcomes and actual original
catalog/manifest/dependency/route worker lifecycles). The same 36
remaining original default route/window/lifecycle tests passed
again; the Stage57's two independently reproduced existing
exceptions and five out-of-scope tests remain deselected. Seven
original default AI metadata/schema/details/guide/summary tests
also passed. No original tool-call/model/provider execution was
added to these metadata acceptance tests.

## Stage 60: defensive ordered ZIP central-directory safety planner

Both explicit native catalog transports now execute the original ZIP
archive lexical/inventory plan in Rust. The Python default remains
unchanged. The new operations accept only original ZIP central-directory
metadata: decoded `ZipInfo.filename`, external attributes, declared
size and original `is_dir()`, plus exact count/limit. They never open
a file, receive an archive/destination path or archive entry contents,
resolve a filesystem target, extract, write, or grant a lifecycle
permission. Existing manifest/contract validation after original
package extraction is unchanged; configuration profile content,
manifest checksum keys, secret-vault exclusion, schema/format checking
and checksum verification remain original Python.

Rust checks count before any entry; symlink mode before raw empty
entry skip; slash/backslash normalization; drive/root/traversal,
NUL/colon (including ADS), trailing-dot/space and reserved Windows
stem rules; duplicate versus case-insensitive collision in original
order. ASCII case rules are native. For **non-ASCII only**, trusted
Python supplies its original exact, normalized-relative-scope
`lower()` and uppercase stem transforms (not Rust Unicode tables or
casefold), preserving contextual sigma, Kelvin sign, dotted I and
other original Python/version-dependent semantics. Rust binds
those facts to exact normalized components. Native output is the
contiguous ordered prefix through the first lexical/collision error;
duplicate/collision records retain the exact normalized relative path.
Native declared total is the exact non-directory size sum, clamping
negative metadata to zero and avoiding 64-bit overflow.

**Defense in depth:** the native plan is required but is not the sole
extraction admission authority. The original Python path validator and
actual resolved containment are independently applied to each admitted
relative entry, with identity bound to the original ZIP member. Python
verifies symlink/skip/index, exact duplicate/collision kind, complete
inventory and exact independently calculated declared total. The
physical path check precedes that entry's collision error, and earlier
physical failure precedes a later native error. A native rejection is
not rerun through Python as a success path. An inconsistent or
unavailable result refuses before extraction. Original Python
compressed-size, actual declared/uncompressed resource caps, streamed
byte checks, profile checksums, extraction and mutation/rollback
remain the actual authority. This is not an assertion of a new
complete ZIP extractor or new filesystem-race guarantees.

The selected central-directory inventory is bounded at 50,000
entries, one MiB/member and the existing 64 MiB message bound.
Original count limits of 5,000 module entries and 50,000 config
archive entries remain; over-limit count is sent without entries.
Unsupported noncanonical metadata/Unicode scope/size inputs or
oversized transport refuse rather than truncate or fall back. Actual
module package staging, legacy direct Catalog.install and original
configuration inspection/restaging use this path only with explicit
native selection. Configuration archive manifest content and its
member-key validation are deliberately still Python, no profile
content sent to this helper. No config apply, external fetch, provider
changes or actual user profile use.

### Actual Stage 60 acceptance

Locked Rust optimized 15/15 and Release passed, exact binary
SHA256 `edad4fefe15c5cead70f7cab2cb574e636dae547a59b8509e4c7667232aaf77e`.

Each real one-shot and persistent transport matched the original
Python member/path oracle in two languages across 1,083 unique
names (2,166 outcomes: 278 admitted, 1,886 original errors and two
physical symlink-loop exceptions). Each matched 206 actual local ZIP
inventories in both languages (412 outcomes: 72 admitted, 340
original errors), including Unicode lower/upper, duplicate, case
collision, symlink, earlier real containment failure versus later
lexical/collision, and directory/empty semantics. Actual central
directories of 5,000/5,001 and 50,000/50,001 entries matched original
accept/refuse limits; exact synthetic ZIP64 size facts summed to
36,893,488,147,419,103,230 bytes, not actual huge file content.
Real small archives with lowered fixture-only compressed/declared
size limits proved original Python refusal before extraction.
Twelve intentionally forged selected response plans (false ok for
reserved/trailing names, wrong relative/duplicate/case/symlink,
false skip/size/index/omission/false collision/physical escape)
all failed actual extraction; no file admitted. Actual original
configuration scanner validated exact staged profile/bytes, refused
tampered checksum, unsafe paths, a synthetic forbidden vault entry and
unsafe file key in the original profile contents, and sent only
central-directory metadata. Real legacy direct Catalog.install also rejected an unsafe
fixture and admitted an exact legitimate generated fixture via
the selected plan, without starting another worker.

Real original Host, authenticated loopback window and disposable
local installed worker in **all three modes**: 23 exact lifecycle
diagnostics covering ten unsafe ZIP install and ten unsafe upgrade
variants and three count/compressed/declared size refusals. Original
old PID, package files, version and fixture note stayed unchanged
on invalid upgrade; no escaped or leftover staging file. Legitimate
Unicode and backslash-normalized package files installed; actual
same module upgraded; an actual crashing new worker rolled back to
1.1.0 with exact previous fixture note/files. Selected ZIP planner
unavailability refused without fallback or stopping the old worker.
Both selected modes recorded 53 genuine successful native scan
requests, inspected to contain only central-directory facts and
scoped case transforms, never archive content/path. Actual
authenticated original configuration inspect rejected unsafe and
checksum-tampered ZIPs, staged a valid disposable profile and
original restaging reproduced exact files; no application to live
configuration or provider access. All three modes' compared
diagnostics and substantive outcomes were exact.

```sh
export PYTHONPATH="$PWD/sdk:$PWD"
export TALYX_HOST_CATALOG_TEST_BINARY="$PWD/crates/talyx_host_catalog/target/release/talyx-host-catalog"
python crates/talyx_host_catalog/tests/zip_plan_parity.py
python crates/talyx_host_catalog/tests/live_zip_plan.py
```

All earlier private transport and actual AI metadata/MCP gates passed
again. Both explicit native modes passed all six previous original
catalog/manifest/dependency/route corpus and worker lifecycle fixtures
(including the 1,044 manifest, 2,852 dependency and 4,396 route
decisions), now through the selected ZIP staging path where applicable.
The same 36 remaining original default route/window/lifecycle tests
passed (seven previously documented/inapplicable cases deselected),
plus ten original AI metadata and archive/profile-security tests.
Existing default-only Stage57 exceptions are unchanged and documented.
Only scanner/preview/restaging was exercised for migration; no
configuration apply or actual user profile, Mac/Windows installer,
external download or provider operation was tested.

### Stage 61 — Worker activation declaration agreement (native opt-in)

The original SDK `check_ready` name/flag agreement is now calculated in
Rust through `check-ready` using exactly the two ordered inventories
and three flags: actions, streams, changes, deleteWorkspace, migration.
The Host projects validated name inventories and canonical booleans.
Declared migration/deletion objects contribute only the original
truthiness, never their contents. No routes, handshake token, PID,
implementation metadata, caller, private body, credentials, or values
are forwarded. Duplicate names collapse into sets; Unicode code point
order and original flag/missing/extra diagnostic order are retained.
Malformed selected declaration shapes (including non-boolean ready flags,
non-array served inventories and non-object declared inventories) fail
closed rather than emulate Python's permissive coercions. Original
default Python behavior stays unchanged.

The original Supervisor authenticates the existing worker connection and
one-time handshake, verifies the native output independently with the
SDK check, and exclusively owns ready state, endpoint, process stop,
routing admission, queued calls, permissions, and rollback. An unavailable,
incorrect or malformed native result follows normal failed activation
and stop; it cannot fall back to Python success or leave the process
waiting indefinitely. This is not replacement of the process supervisor
or an independent activation/authorization mechanism.

Locked optimized Rust: 17 tests, including exact flags/set/order and
strict input. Exact SDK differential across all five repository official
static contracts (without starting their workers), and 2,048 disagreement
combinations of names, duplicate/order, Unicode, and hook flags: 21
matching agreements and 2,042 disagreement results per native mode;
8 noncanonical inputs and 4 malformed responses refused.
The actual original SDK worker and authenticated window exercised all
three modes. Clean startup, actual missing/extra agreement on reload
and upgrade, real malformed authenticated ready, failed process stopped
and old endpoint unroutable, exact diagnostic parity and recovered fresh
worker; actual local package upgrade rolled back from 1.1.0 to 1.0.0
with unchanged old contract, version and fixture note. Both selected
modes also refused a forged successful native result and unavailable
native helper on actual worker reload, before restoring the valid
worker. Each selected run observed eight genuine native agreement
operations with only the projected facts. No actual Market/Chart workers
or real user profiles ran.

```sh
export PYTHONPATH="$PWD/sdk:$PWD"
export TALYX_HOST_CATALOG_TEST_BINARY="$PWD/crates/talyx_host_catalog/target/release/talyx-host-catalog"
TALYX_HOST_CATALOG_TEST_PERSISTENT=0 python crates/talyx_host_catalog/tests/ready_parity.py
TALYX_HOST_CATALOG_TEST_PERSISTENT=1 python crates/talyx_host_catalog/tests/ready_parity.py
python crates/talyx_host_catalog/tests/live_ready.py
```

Linux local preview only; no Mac/Windows activation verification, no
default switch, no production data, no new mutation or execution
authority. Original Market compatibility/provider sources and standalone
Chart remain unchanged.

### Stage 62 — Local module package version planning (native opt-in)

Local package inspection, install minimum-platform eligibility and
upgrade/downgrade comparison now use a pinned standard Rust
`semver = 1.0.28` comparator. Host passes only two normalized
version strings; Python retains its exact whitespace stripping and
leading v/V removal. Rust parses both in original operand order and
uses SemVer precedence (not total Rust ordering; build metadata is
ignored). The original Python comparison independently verifies each
native result before it may influence the package plan or admission.
Both-invalid at the same operand retains the localized original error,
and the original minimum-version invalid-input result is incompatible.
Unavailability, malformed reply, disagreement and unsupported
Python-valid input refuse without fallback or an admitted downgrade.
The native domain is narrower than Python's arbitrary-size integer
core components and Unicode decimal cores; no successful native
fallback is provided for them. Python can also normalize Unicode
digits/leading zeros in strict remote tag names; those tag helpers and
remote release/update/index/download paths remain original Python,
not this migration. The original schema, fresh-install behavior
(no extra SemVer gate if no minimum/comparison), permission checks,
module lock, actual local file/worker operations, downgrade
confirmation, saved data and rollback remain Host-owned. A failed
native preview discards only its own staged package.

Locked Rust optimized tests: 18/18. Independent exact Python
`semantic_version` oracle uses 49 boundary/valid/invalid versions,
all ordered pairs, two languages, both compare and minimum operations:
9,604 results per selected transport, including 1,682 exact successful
comparisons, 2,184 exact invalid comparisons, 3,878 exact minimum
results, and 936/924 conservatively unsupported compare/minimum cases
(including mixed operands); no observed false acceptance. Original
tag normalization tested unchanged. Forged order/invalid/shape and
failed helper refusal tested; no native request for absent minimum.

Actual original authenticated window, local packages and original SDK
worker in all three modes: future and malformed minimum refused,
minimum with equal build metadata admits install, same precedence
build metadata, prerelease downgrade warning and unconfirmed refusal,
invalid version and future minimum upgrades rejected before stopping
the old worker, genuine upgrade, actual crashing worker rollback to
1.1.0 with exact prior manifest and note, then explicitly confirmed
downgrade to 1.0.0. Both selected modes additionally refuse a huge
Python-valid core, forged same/higher result and unavailable helper;
the old PID/files/note remain intact and failed preview stage removed.
Each native mode observed 26 actual comparison requests containing
only version strings. Compared local lifecycle diagnostics and
substantive outcomes were exact; default-only huge core preview was
permitted by original Python, never installed. No actual remote
source, provider/backend Market/Chart worker, real user profile or
Mac/Windows behavior was tested.

```sh
export PYTHONPATH="$PWD/sdk:$PWD"
export TALYX_HOST_CATALOG_TEST_BINARY="$PWD/crates/talyx_host_catalog/target/release/talyx-host-catalog"
TALYX_HOST_CATALOG_TEST_PERSISTENT=0 python crates/talyx_host_catalog/tests/version_parity.py
TALYX_HOST_CATALOG_TEST_PERSISTENT=1 python crates/talyx_host_catalog/tests/version_parity.py
python crates/talyx_host_catalog/tests/live_version.py
```
