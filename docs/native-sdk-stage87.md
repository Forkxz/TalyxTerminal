# Stage 87 — SDK typed output audit, no rewrite

This checkpoint follows Stage 86 (parent `501bc44f681a87b2126e8535f2eefe0cd9d7ae75`). It changes acceptance scripts and documentation only. Production/default SDK, Host, Kernel, Market/provider, and independent Chart code remain unchanged.

## What actually happens

`Codec.check` first validates declared Python types strictly with Pydantic-core; on validation failure it writes the **original** JSON value and checks that exact representation's strict JSON type. A successful validation does not substitute the normalized result. `wire.encode` uses orjson with the JavaScript safe integer rule, original model alias/exclude-unset behavior, numpy-specific finite and safe-integer checking and TextColumn fragments; if the declaration has not already checked finite floating point it also walks the Python value. The original JSON bytes, order and error classification are part of the observed behavior. `Codec.accept` validates an answer but returns the exact original object. Ordinary `Context.call` on the 10k-row fixture is a generic decoded dictionary, not a second typed validation; changing that to lazy columns or retained bytes would change the public SDK contract.

Both Pydantic-core and orjson already execute native Rust code. Merely replacing the Python-facing wrapper cannot remove the independent contract validation, safe-value checks, and JSON representation requirements. No alternate runtime path is enabled.

## Offline bounded corpus and CPU attribution

`scripts/acceptance/sdk_output_audit.py` runs 890 named/deterministic synthetic cases against the unchanged official Codec, including strict scalar coercion, containers, TypedDict, dataclass, model alias/unset/default, discriminated and untagged union, dates and enums, Unicode, TextColumn, numpy scalars and arrays, NaN/Inf and signed JavaScript integer boundaries. It records bytes or exact ContractError metadata, as well as the identity-preserving accept path or error. Constructor exceptions are preserved, not treated as successful validation.

Two tempting **offline counterfactuals** are deliberately never registered or used by Host:
- encode first with original wire encoder, then strict JSON validation for every output;
- validate strictly in Python and serialize the normalized Pydantic value using its JSON serializer, retaining original fallback for rejected Python values.

| Observations different from original | Count | New acceptance | New refusal | Changed valid bytes |
|---|---:|---:|---:|---:|
| Encode first | 1/890 | 0 | 1 | 0 |
| Normalized Pydantic dump | 142/890 | 97 | 2 | 39 |

Remaining differences are nonmatching error observations. The encode-first refusal is a deliberately malformed existing model_construct instance: original validation of that already-constructed model does not revalidate the invalid field. This is inherited behavior, not a recommended trust shortcut. The normalized serializer would emit NaN as null, exceed the JavaScript-safe integer range, accept a non-string map key, and normalize original field order, timezone representation and whitespace in TextColumn. It also refuses some original numpy values. These are observable contract differences; none are accepted by this migration. The corpus is bounded, not a proof of all Pydantic declarations.

The actual original echo fixture constructs one 10,000-row, six-column decimal-string page once (680,890 bytes, SHA256 `c5b6f498c3d6d404180759a68cc462ff96bd923d9360fba773f3dffa7abdf406`). The local audit separately measures 7 blocks × 300 operations, with alternating order, warmup and per-thread CPU timing. Exact dependency versions Python3.12.16 / Pydantic2.13.4 / pydantic-core2.46.4 / orjson3.13.0 / numpy2.3.5.

| Operation | Median CPU ms/page, restored isolated run |
|---|---:|
| Original strict Python validation | 1.155 |
| Original wire encoding | 0.642 |
| Original combined Codec.check | 1.706 |
| Encode-first counterfactual | 6.824 |
| Validated-dump counterfactual | 2.732 |
| Original decode | 2.316 |

The alternatives produce identical bytes for that *single* valid fixture, yet are slower locally and fail broader parity. Separate medians need not add. The earlier lost-cloud run observed matching corpus classifications and local check 1.685ms; only restored raw evidence is archived. These local times are CPU attribution, not a system speedup. No safe generic optimization is demonstrated; matched speed claims for an unimplemented candidate are inapplicable.

## Actual original Host+SDK functional and profile gates

The private `sdk_output_live.py` fixture uses the real original Host/SDK process transport and exact two original fixture workers, with local copied test declarations only. Default and selected Stage86 Runtime (budget48MiB/headroom1MiB/batched status) each produced exactly 19 matching observations, including original caller-denied direct and spoofed requests with zero handler marker; module two-hop alias/output order/default omissions; coercible integer/extra/unsafe integer rejection and exact read error metadata; original direct NaN/infinity/integer refusal; write-side invalid output after an actual in-memory effect with execution unknown/effects may_have_occurred; genuine extension positive/negative results; actual exit7/restart with new PID and zero marker then one valid two-hop call. No synthetic authorization or cached output. The actual SDK/column/transport/extension/window/cross-process restart pytest gate passed 36 tests; the original hardware-sensitive timing gate alone was deselected during restoration (performance evaluated separately).

Fresh exact native binary SHA256 is `acf94967a3400e32dc0ec97448e97f6baf39b30480f2de7b98486e17f5759b03`, byte-identical to Stage86. Original matched workload ran 300 actual pages (600 total) with profiler-on in default and selected modes, separate fresh Host+actual SDK in each and serial, with no compiler running. Echo Pydantic validate_python self CPU 0.345 / 0.341s, orjson.dumps 0.201 / 0.188s and Codec.check cumulative 0.602 / 0.585s (403/421 total calls including tick outputs). Consumer orjson.loads self CPU 0.568 / 0.549s (806/844 total calls including frame envelopes). The actual consumer Codec.check only twice per run, not per page; its wire.decode was called 402/421 times, generic Python dictionary and tick body. This reaffirms native library functions dominate as in Stage86; validation and exact bytes are not redundant. Profiler-on page rates 138.90/117.86 are descriptive only and are not a claimed speed comparison. There is no new SDK candidate requiring uninstrumented matched 300-page and sustained A/B gates; Stage86 already provides prior raw uninstrumented paired and exact tick-count evidence. No new performance gain is claimed.

Raw corpus, source/command versions and actual profile/test records are archived separately. This checkpoint contains no runtime code, no production enabling, no Mac/Windows or Electron measurement, and no Market/provider changes.

## Next

Proceed separately with actual resource ownership, not another generic SDK rewrite. Stage84 bounds logical outbound frames/private reservation but not inbound decoder allocations (Decoder retains Vec capacity after clear) or Python pending bodies/cursors. First qualify exact per-owner and aggregate inbound retained capacity versus logical pending, with old-generation release, genuine multi-SDK partial frames and healthy peer headroom. Any later explicit selected aggregate reservation must be acquired before growth, bound exact generation, preserve original framing/authorization, distinguish known unsent from accepted/unknown, and fail closed without replay. A separately scoped waiting payload/cursor accounting gate can use trusted Python byte lengths and native opaque tickets; no payload/content need cross the scalar ABI, and no blanket RSS claim. Retired registry retention/generation cap remain separately unresolved.
