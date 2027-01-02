# Stage 90 — actual receive/waiting resource-budget cost qualification

Base `2a36fb3f6ec83c73817de9ee0730a9da0c018c7d` (Stage89); benchmark-only changes. All formal runs used the exact unchanged locked Rust release binary SHA256 `f1a314140baac3aae8f2e53d69f58764f772528c0da55ebfc6a089d9f29edd96`. Production/default, Market/provider, Chart/main remain untouched. No optimization, Electron/Mac/Windows or user profile test in this checkpoint.

## Method

Real original authenticated Host, two original active echo+consumer SDK workers, native owner/launch/dispatch/FIFO selected as before. The exact same copied fixture source for all cases; two-owner case leaves the additional late/sample_ext workers unloaded, four-owner case starts them as two genuine original authorized quiet SDK processes (including original lifecycle watchers). Four is the available isolated fixture scope, not a large-fleet scalability test. Fixed active original SDK consumer calls echo for the same six 10k decimal-string columns (680,890 JSON body bytes), nominal 20ms original tick stream, five warm-up pages, 30s sustained per case, fresh Host per case. No provider calls or fabricated owners.

All three modes use unchanged selected batched read and outbound48MiB/headroom1MiB. Receive-only enables 64MiB aggregate/17MiB+64KiB+8 per decoder/1MiB idle headroom; both additionally enables 72MiB waiting aggregate/64MiB per-origin/18MiB ticket. Off means these *two* newer budgets off, **not** original Python/default or Stage85 desktop A. Reasonable selected caps intentionally fit original legal maximum when headroom exists; 5/8MiB Stage88 stress owner limits were not used. One MiB reserve implies at most aggregate/1MiB idle owners at admission (e.g. 12 or24 in earlier stress settings,64 in this setting before other capacity usage). No production admission threshold proposed.

For each owner count, exactly three blocks with Latin rotation off→receive→both, receive→both→off, both→off→receive, interleaving counts in order 2b0,4b0,4b1,2b1,2b2,4b2. No competing compiler/benchmark active. 18 actual ~30s runs, serial; 540s active workload. Short pilot and actual legal-maximum gate separate and excluded. Fresh process tree and scalar receipt verified actual owner keys/PIDs and same end identities; no waiting work in fixed ready-provider page loop (verified zero waiting at the boundary). Therefore this measures receive overhead and additional **idle** waiting-budget selection, not active large pending-body admission.

CPU: sampled Host and whole process tree accumulated user+system CPU between first/last complete same-process-set samples inside start/result interval; divide by page count (sampled coverage about29.9–30.0s). Sampler outside measured tree, ~50ms interval plus collection time; PSS peak sum of same captured processes, RSS separately raw, not decoder memory. Two-owner process tree7, four-owner13; includes wrappers/guardians and extra SDK idle processes. Page p95/p99 per actual round trip; tick p95/p99 exact original emitted/received join using sequence and timestamp, bounded 0.2s drain plus trace retrieval. P99 descriptive; independent per-run percentiles, no pooled/SLA claim. Exact native event-loop lag probe retained in raw.

## Actual per-run results

All 18 exit0. 71,174 actual pages. 25,571 ticks actually emitted; 25,561 received by work end, all 25,571 after bounded drain; zero missing, duplicates or reordering. The counts reflect successful actual SDK sends/iterator receipts, not presumed nominal emission frequency.

| Owners | Block | Mode | Pages/s | Host CPU ms/page | Tree CPU ms/page | Page p95/p99 ms | Tick p95/p99 ms | Peak tree PSS MiB | Emitted/end/drain |
|---:|---:|---|---:|---:|---:|---:|---:|---:|---:|
| 2 | 0 | off | 149.25 | 1.744 | 7.194 | 9.40/14.14 | 5.28/17.09 | 181.12 | 1418/1418/1418 |
| 2 | 0 | receive | 128.90 | 2.459 | 8.436 | 10.79/14.44 | 5.75/8.01 | 180.14 | 1415/1415/1415 |
| 2 | 0 | both | 121.50 | 2.677 | 8.993 | 11.61/17.00 | 6.40/10.94 | 180.23 | 1415/1414/1415 |
| 2 | 1 | receive | 133.30 | 2.370 | 8.180 | 10.10/13.76 | 5.80/8.41 | 180.16 | 1418/1417/1418 |
| 2 | 1 | both | 131.09 | 2.457 | 8.315 | 10.08/13.05 | 5.46/7.60 | 181.19 | 1424/1423/1424 |
| 2 | 1 | off | 140.19 | 1.887 | 7.730 | 9.72/13.27 | 5.37/8.30 | 180.57 | 1427/1426/1427 |
| 2 | 2 | both | 133.16 | 2.370 | 8.153 | 10.04/14.04 | 5.53/9.42 | 182.26 | 1427/1427/1427 |
| 2 | 2 | off | 143.28 | 1.767 | 7.517 | 10.64/18.60 | 6.17/12.63 | 180.48 | 1412/1411/1412 |
| 2 | 2 | receive | 136.48 | 2.246 | 7.925 | 10.76/15.23 | 5.91/9.29 | 180.85 | 1423/1422/1423 |
| 4 | 0 | off | 136.07 | 2.003 | 7.970 | 10.65/15.10 | 5.98/9.95 | 235.44 | 1420/1420/1420 |
| 4 | 0 | receive | 134.96 | 2.454 | 8.047 | 9.76/12.63 | 5.60/7.76 | 236.18 | 1428/1428/1428 |
| 4 | 0 | both | 123.53 | 2.698 | 8.818 | 11.16/16.93 | 6.39/9.20 | 235.90 | 1418/1418/1418 |
| 4 | 1 | receive | 121.93 | 2.719 | 8.924 | 11.40/16.69 | 6.85/13.28 | 236.08 | 1422/1421/1422 |
| 4 | 1 | both | 131.27 | 2.544 | 8.291 | 10.31/13.96 | 5.69/9.53 | 235.69 | 1424/1423/1424 |
| 4 | 1 | off | 130.60 | 2.120 | 8.370 | 10.98/13.81 | 5.95/8.18 | 235.83 | 1421/1420/1421 |
| 4 | 2 | both | 125.77 | 2.659 | 8.652 | 11.07/16.52 | 6.67/19.23 | 234.93 | 1424/1423/1424 |
| 4 | 2 | off | 140.47 | 1.848 | 7.706 | 10.40/13.77 | 5.74/8.82 | 237.31 | 1424/1424/1424 |
| 4 | 2 | receive | 109.66 | 3.105 | 9.991 | 13.51/17.74 | 7.54/11.55 | 235.13 | 1411/1411/1411 |

### Median of three runs per mode (not paired delta, not pooled tails)

| Owners | Mode | Pages/s | Host CPU ms/page | Tree CPU ms/page | Page p95/p99 | Tick p95/p99 | Peak PSS MiB | Loop lag p99 ms |
|---:|---|---:|---:|---:|---:|---:|---:|---:|
| 2 | off | 143.28 | 1.767 | 7.517 | 9.72/14.14 | 5.37/12.63 | 180.57 | 3.30 |
| 2 | receive | 133.30 | 2.370 | 8.180 | 10.76/14.44 | 5.80/8.41 | 180.16 | 3.35 |
| 2 | both | 131.09 | 2.457 | 8.315 | 10.08/14.04 | 5.53/9.42 | 181.19 | 3.31 |
| 4 | off | 136.07 | 2.003 | 7.970 | 10.65/13.81 | 5.95/8.82 | 235.83 | 3.04 |
| 4 | receive | 121.93 | 2.719 | 8.924 | 11.40/16.69 | 6.85/11.55 | 236.08 | 3.84 |
| 4 | both | 125.77 | 2.659 | 8.652 | 11.07/16.52 | 6.39/9.53 | 235.69 | 3.65 |

### Paired deltas within each actual block, percent (test/base − 1)

Each cell is block0 / block1 / block2, followed by median paired %. Negative throughput is worse; positive CPU/latency is worse. PSS positive means more sampled peak memory. All independent metrics and exact per-block underlying samples are retained in raw.

| Owners | Comparison | Throughput | Host CPU/page | Tree CPU/page | Page p95 | Page p99 | Joined tick p95 | Joined tick p99 | PSS |
|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 2 | receive vs off | -13.63/-4.91/-4.75 (**-4.91**) | +41.00/+25.57/+27.11 (**+27.11**) | +17.27/+5.82/+5.43 (**+5.82**) | +14.74/+3.86/+1.16 (**+3.86**) | +2.15/+3.69/-18.10 (**+2.15**) | +8.99/+7.94/-4.22 (**+7.94**) | -53.11/+1.32/-26.45 (**-26.45**) | -0.54/-0.23/+0.21 (**-0.23**) |
| 2 | both vs off | -18.59/-6.49/-7.07 (**-7.07**) | +53.52/+30.21/+34.12 (**+34.12**) | +25.02/+7.57/+8.46 (**+8.46**) | +23.46/+3.72/-5.58 (**+3.72**) | +20.24/-1.66/-24.51 (**-1.66**) | +21.33/+1.62/-10.46 (**+1.62**) | -35.97/-8.46/-25.43 (**-25.43**) | -0.49/+0.34/+0.99 (**+0.34**) |
| 2 | both vs receive | -5.74/-1.66/-2.43 (**-2.43**) | +8.88/+3.69/+5.51 (**+5.51**) | +6.61/+1.65/+2.88 (**+2.88**) | +7.60/-0.14/-6.67 (**-0.14**) | +17.71/-5.16/-7.83 (**-5.16**) | +11.32/-5.86/-6.51 (**-5.86**) | +36.55/-9.66/+1.40 (**+1.40**) | +0.05/+0.57/+0.78 (**+0.57**) |
| 4 | receive vs off | -0.81/-6.64/-21.94 (**-6.64**) | +22.54/+28.26/+68.07 (**+28.26**) | +0.96/+6.62/+29.64 (**+6.62**) | -8.40/+3.82/+29.92 (**+3.82**) | -16.37/+20.88/+28.89 (**+20.88**) | -6.38/+15.27/+31.34 (**+15.27**) | -22.05/+62.48/+31.07 (**+31.07**) | +0.31/+0.11/-0.92 (**+0.11**) |
| 4 | both vs off | -9.22/+0.51/-10.46 (**-9.22**) | +34.68/+20.00/+43.90 (**+34.68**) | +10.64/-0.94/+12.27 (**+10.64**) | +4.77/-6.12/+6.41 (**+4.77**) | +12.07/+1.09/+19.99 (**+12.07**) | +6.89/-4.29/+16.12 (**+6.89**) | -7.61/+16.50/+118.19 (**+16.50**) | +0.20/-0.06/-1.00 (**-0.06**) |
| 4 | both vs receive | -8.47/+7.66/+14.70 (**+7.66**) | +9.91/-6.45/-14.38 (**-6.45**) | +9.59/-7.09/-13.40 (**-7.09**) | +14.37/-9.58/-18.10 (**-9.58**) | +34.01/-16.37/-6.91 (**-6.91**) | +14.17/-16.97/-11.59 (**-11.59**) | +18.52/-28.30/+66.47 (**+18.52**) | -0.12/-0.16/-0.09 (**-0.12**) |

## Actual resource limits preserve legal max when headroom exists

Separate original SDK module-origin READ cursor subscription while actual late provider starting; native decoder observed header1,047,636/body16,777,216 and actual admitted waiting body16,777,216 + cursor encoded1,047,554 + existing READ scope actual copy1,047,554 =18,872,324B (ticket cap18,874,368). Healthy independent original SDK read succeeded while waiting; original provider ready, actual complete exact body/cursor lengths and waiting charge zero. A genuine original typed echo stream then emitted exact protocol maximum header1,048,576/body16,777,216; authenticated window got full16MiB body and cursor length1,048,508, one item/end. Native exact frame lengths observed at actual peek; no synthetic credential or test bypass. End resource snapshot with three real owners allocated196,608B, charged3,145,728B, all pending zero and each retained capacity≤1MiB; exact native shutdown. This verifies the selected reasonable capacity settings, not guaranteed concurrent legal max for arbitrary many owners. No total process-memory bound.

## Conclusions

Receive-only vs off at2 owners: median paired throughput **−4.91%**, Host CPU/page **+27.11%**, tree CPU/page **+5.82%**. Both: **−7.07%/+34.12%/+8.46%**. At4 receive-only **−6.64%/+28.26%/+6.62%**, both **−9.22%/+34.68%/+10.64%**. Host overhead positive all six receive and all six both pairs; throughput receive down all six; both down five of six (four-owner block1 +0.51%). Tail direction not uniform: 2-owner both page99 median paired−1.66%, joined tick99−25.43%; 4-owner both +12.07%/+16.50% (one tick99 pair+118.19%). No performance gain claim. PSS changes roughly ±1% within owner count here; four owners have ~55MiB higher total process-tree PSS than two, largely extra original processes, not logical decoder allocation.

Both-vs-receive marginal cost mixed, especially four owners; this workload intentionally has no actual queued waiting pressure, so cannot quantify active waiting reservation overhead. Receive selected validation scan and repeated FFI are the likely next measurable target (actual code path scans exact owner resource projections and whole runtime aggregate before/after selected receive/take). This stage establishes cost, not attribution or scale slope. Next separate checkpoint should profile actual receipt/FFI calls; consider one bounded native bulk snapshot return preserving independently verified exact current/peer capacities, same pre/post/complete-frame checks and all prior corrupted receipt/fault/retire semantics, rerun same matched gates. No disabling exact checks merely to get speed. Do not enable production based on these data.

## Reproduce

Exact Stage89 Release native SHA above; Rust1.101.0 and Python3.12.16. Build original locked catalog, worker supervisor and kernel crates as Stage88/89; export the same exact private fixture binary paths and PYTHONPATH=SDK+repository.

For each (owners, start-run) in (2,0),(4,0),(4,1),(2,1),(2,2),(4,2), run serially and retain raw before next:

```sh
python scripts/acceptance/native_runtime_baseline.py --owners OWNERS --sustained 30 --modes resource-off resource-receive resource-both --start-run BLOCK --repeats 1 --out oOWNERS-bBLOCK.json
python scripts/acceptance/native_resource_summary.py RAW_DIRECTORY --out summary.json
python scripts/acceptance/native_resource_benchmark.py  # actual legal max, outside timing
```

Original previous benchmark modes default and runtime-budget-batched passed separate one-second smoke, excluded. Four-owner all-mode one-second pilot separately passed, excluded. Paired raw/digests, per-run sampled records, joined tick traces and exact manifest archived privately for reproducibility.
