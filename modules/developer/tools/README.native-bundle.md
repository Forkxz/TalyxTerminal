# Developer native backend bundle (qualified fixture composition)

This is module-local artifact assembly and selection, **not an installer or
Host replacement**. The existing original Developer Worker, module
manifest, access control, permissions, async and OS adapters remain the
authority. No native mode selected by a document, panel, provider or public
request. Original release default is off. Prior individual domain fixture
switches remain available (never mix them with a bundle).

Qualified exact target: Linux x86_64, CPython3.12, dev profile,
x86_64-unknown-linux-gnu. Not yet a CPython3.13/macOS/Windows shipping bundle.
The five independent backend libraries, ABIs, and locked Cargo sources:

- documents ABI3 (ctypes pure document domain)
- journal ABI1 (PyO3 original SQLite connection)
- packaging ABI2 (PyO3 archive/template/provider declaration state)
- storage ABI8 (PyO3 physical project/history/recovery, immutable checkpoints, and buffer orchestration)
- language ABI2 (PyO3 session state and IDE metadata)

Each standalone crate is built using its existing Cargo.lock and the
original Rust1.101/PyO3 0.24.2 toolchain; PyO3 uses the same CPython as the
original Worker. Existing qualification libraries are in the explicit
artifact directory; never discover from PATH. The checked-in
`verified_linux_cpython312_pins.json` is the exact independently tested
artifact set. Building at a different path/toolchain may produce different
binary hashes: qualify that actual output and supply reviewed new pins;
do not treat a changed artifact as already verified.

Example from a clean exact Developer feature checkout (use the already
verified artifact directory, or build the five original locked crates with
the qualified interpreter in a unique target dir):

```sh
python modules/developer/tools/assemble_native_bundle.py \
  --artifact-dir /absolute/path/to/qualified/debug \
  --pins modules/developer/tools/verified_linux_cpython312_pins.json \
  --source-commit "$(git rev-parse HEAD)" \
  --output /absolute/path/to/new-developer-bundle
```

The tool requires the exact clean source commit, all five reviewed hashes,
the qualified runtime target, and a fresh destination. It records the
source Git commit/tree, crate Git trees and Cargo.lock SHA, ABI, fixed
relative member filename and exact artifact SHA in canonical sorted JSON.
It copies only those five regular files. No compile, network fetch,
installer, or launch in the assembler; there are no absolute member paths
or timestamps in the manifest. Same inputs yield the same manifest SHA and
copied files.

To select this complete bundle in the **original** Worker process from the
existing authorized launcher, supply only:

```sh
TALYX_DEVELOPER_NATIVE_BUNDLE=/absolute/new-developer-bundle/developer-native-bundle.json
TALYX_DEVELOPER_NATIVE_BUNDLE_SHA256=<exact assembler manifest SHA256>
TALYX_DEVELOPER_NATIVE_BUNDLE_DISPOSABLE=yes
```

This explicit pinned manifest gate verifies all five expected ABI/target,
paths and exact SHA (reject missing, additional/duplicate/malformed, wrong
target/ABI/digest, mixed individual override, linked member). The original
per-domain loaders each independently recheck artifact SHA/ABI. Every
domain is loaded eagerly from the trusted deployment before the original
Developer initializes project/recovery storage, or startup refuses. The
original Worker logs its observed source commit/tree, manifest SHA and all
five loaded domains. No partial mode or fallback to an unverified library.

The original Host still owns launch/process/environment, authentication,
provider authorization and dispatch. A composing launcher pins the staged
Developer source commit to the manifest source and the exact generated
manifest hash, and does not need a duplicate backend implementation.
No real basedpyright/IDE/debugger external process is exercised by the
bundle qualification; original native language session fixtures remain
separate. Portable OS and actual SDK/provider adapters are still original.
