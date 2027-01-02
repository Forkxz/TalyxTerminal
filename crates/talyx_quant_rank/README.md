# Quant native ranking, economic-price, portfolio and multi-factor domains

The original Quant Python Worker selects the optional local _rank_bundle program
artifact inside modules/quant/native/ before a loose source extension.
The bundle is explicitly built from this module's source, not installed to the
shared Python environment. An absent native bundle/loose source extension retains
the original Python implementation. A selected but corrupt or incompatible bundle
fails closed rather than silently falling back. Bundle verification is integrity
and ABI checking, **not** a signature or authorization grant: only use an owner-
approved trusted program payload.

Build with the target interpreter, Rust toolchain and pre-populated offline Cargo
cache; choose unique output and target directories:

    python crates/talyx_quant_rank/build_bundle.py --output /path/to/new/_rank_bundle --target-dir /path/to/target

The two bundle files are the native CPython extension and manifest containing its
SHA256, exact native source digest, ABI, required exports and runtime identity.
Stage into an isolated **pinned Quant module copy** as native/_rank_bundle/.
Keep the original strategy engine's separate binary/loader unchanged. This does
not install a shared runtime, alter Market or replace the original Host.

The builder defaults to release, offline locked Cargo, one job, and remapped
source paths. The output must not already exist. It validates the just-built
native module in an isolated Python process. A bundle must be rebuilt for a
different CPython extension suffix or OS/machine. The platform fixture verifies
Linux CPython only; macOS and Windows product acceptance remain separate.
