# Benchmark results

These are measurements from one machine on one day. Treat them as an order of
magnitude, not a guarantee. Re-run them on your own hardware.

## Machine

| | |
|---|---|
| Date | 2026-12-18 |
| CPU | Apple M5 Pro (15 logical CPUs) |
| Memory | 25,769,803,776 bytes (24 GiB) |
| OS | macOS 27.2.1, `Darwin 27.2.0 ... RELEASE_ARM64_T6050 arm64` |
| Rust | rustc 1.100.0 (0ef1bc386 2026-11-09), cargo 1.100.0 |
| Build | `bench` and `release` profiles (thin LTO, codegen-units 1) |

The machine was otherwise idle apart from this work. No other cargo build ran during the benchmark run.

## Methodology

* Criterion 0.8, `--warm-up-time 1 --measurement-time 3`, default 100 samples
  (10 samples for the large-trace groups, which take 100+ ms per iteration).
* Each figure is Criterion's `[lower estimate  point estimate  upper estimate]`
  interval for the mean. The table shows the point estimate and the interval.
  Criterion's summary line does not print a median, so none is quoted.
* Large traces are generated inside the benchmark by simulating a scenario of
  repeated tool calls, then written once to a temporary directory. Generation
  and writing are outside the measurement. A "read" benchmark includes
  reading the file, parsing, validating and the run/event limit checks
  (`ballast_core::io::read_trace`).
* Fixture sizes: 1 run x 200,000 events is 103,156,532 bytes as JSON Lines and
  154,356,816 bytes as one JSON document. 100 runs x 2,000 events is
  102,330,032 bytes as JSON Lines and 153,356,256 bytes as JSON.
* The demo pipeline benchmark does what `ballast demo` does, minus printing:
  parse three scenarios and the policy, simulate 15 runs, compare twice,
  evaluate the policy twice, render the terminal report.

## Commands

```sh
cargo bench -p ballast-benchmarks -- --warm-up-time 1 --measurement-time 3
cargo build --release
# Wall time of 50 demo runs
/usr/bin/time -p bash -c 'for i in $(seq 50); do target/release/ballast demo --color never >/dev/null; done'
# Single demo run, peak RSS
/usr/bin/time -l target/release/ballast demo --color never
# Large trace: generate with `ballast record`, then read with `validate`
target/release/ballast record --scenario big.yaml -o big.jsonl   # 1 run x 200,000 events
target/release/ballast record --scenario big.yaml -o big.json
/usr/bin/time -l target/release/ballast validate big.jsonl
/usr/bin/time -l target/release/ballast validate big.json
```

`hyperfine` was not installed, so the demo wall time uses a shell loop.

## Demo pipeline (`benches/pipeline.rs`)

| Benchmark | Point estimate | Interval |
|---|---|---|
| simulate / baseline (5 runs) | 309.97 us | 307.45 - 312.73 us |
| simulate / candidate (5 runs) | 500.90 us | 495.45 - 508.60 us |
| simulate / candidate-fixed (5 runs) | 317.53 us | 316.84 - 318.38 us |
| parse / scenario | 99.214 us | 99.103 - 99.329 us |
| parse / policy | 15.683 us | 15.673 - 15.695 us |
| compare / demo baseline vs candidate | 115.99 us | 115.84 - 116.13 us |
| policy / evaluate | 15.940 us | 15.921 - 15.956 us |
| policy / check (includes cloning the comparison) | 30.409 us | 30.362 - 30.458 us |
| render / terminal | 11.720 us | 11.681 - 11.764 us |
| render / json | 40.648 us | 40.593 - 40.700 us |
| render / markdown | 41.813 us | 41.754 - 41.876 us |
| render / sarif | 45.077 us | 44.976 - 45.221 us |
| render / junit | 26.755 us | 26.734 - 26.777 us |
| render / html | 139.26 us | 139.08 - 139.44 us |
| **demo / full pipeline** | **1.6501 ms** | 1.6466 - 1.6537 ms |

## Large traces (`benches/trace_io.rs`)

| Benchmark | Point estimate | Interval | Throughput (point) |
|---|---|---|---|
| read JSONL (streaming), 1 run x 200k events | 252.50 ms | 251.04 - 253.63 ms | 389.61 MiB/s |
| read JSON document, 1 run x 200k events | 200.87 ms | 200.31 - 201.59 ms | 732.86 MiB/s |
| read JSONL (streaming), 100 runs x 2k events | 244.12 ms | 242.46 - 246.15 ms | 399.76 MiB/s |
| read JSON document, 100 runs x 2k events | 190.05 ms | 188.97 - 191.48 ms | 769.56 MiB/s |
| `serde_json::from_str::<Trace>`, 1 x 200k | 173.05 ms | 171.54 - 174.57 ms | 850.68 MiB/s |
| `serde_json::from_str::<Trace>`, 100 x 2k | 164.02 ms | 163.88 - 164.19 ms | 891.66 MiB/s |
| compare two traces, 100 runs x 2k events each | 143.15 ms | 141.73 - 144.71 ms | n/a |
| write JSONL, 100 runs x 2k events | 155.28 ms | 153.36 - 158.02 ms | n/a |
| write JSON (pretty), 100 runs x 2k events | 95.842 ms | 94.950 - 96.642 ms | n/a |

Throughput is bytes of the file being read, so JSON and JSONL figures are not
comparable byte for byte: the JSON file is about 50% larger for the same trace
(pretty-printed). In wall time the JSON document read was faster than the
JSONL read in this run.

## `ballast demo` end to end (release binary)

* 50 sequential runs took 0.25 s wall in total (`/usr/bin/time -p`, resolution
  0.01 s), about 5 ms per run on average. Single runs printed `0.00 real`
  because of the same resolution.
* Peak RSS of one demo run: 7,585,792, 7,340,032 and 7,569,408 bytes in three
  runs (about 7 MB).

## Peak memory reading a large trace (`ballast validate`, release binary)

`validate` loads the whole trace into memory, so this is the cost of reading
1 run x 200,000 events.

| Input | Size | Wall | Max resident set size | Peak memory footprint |
|---|---|---|---|---|
| `big.jsonl` | 103,156,532 bytes | 0.25 s | 200,998,912 bytes (about 192 MiB) | 199,279,144 bytes |
| `big.json` | 154,356,816 bytes | 0.64 s | 1,510,834,176 bytes (about 1.4 GiB) | 1,509,836,264 bytes |

Reading the same trace as one JSON document used about 7.5 times the memory
of reading it as JSON Lines. In the Criterion run the JSON document read was
faster, so the trade is memory for speed, and JSON Lines is the format to use
for large traces.

## Not measured

* No profile of where time goes inside the large-trace read.
* No comparison against other tools.
* Memory was measured only for `validate`, not for `compare` or `check` on large traces.
* Results for other hardware, OSes or the Linux `time` tool's different output.
