//! Reading large traces: JSON Lines streaming against one JSON document.
//!
//! The traces are generated here (by simulating a scenario with many
//! repeated steps) and written to a temporary directory once, outside the
//! measurement.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fmt::Write as _;
use std::hint::black_box;
use std::path::PathBuf;

use ballast_core::io::{self, Limits};
use ballast_core::trace::Trace;
use ballast_replay::{Scenario, simulate};
use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use tempfile::TempDir;

/// A scenario of `runs` runs of `events_per_run` tool calls each.
///
/// `repeat` is capped at 1,000 per step, so each run is `events_per_run / 1000`
/// steps of 1,000 calls.
fn scenario_yaml(runs: u32, events_per_run: u32) -> String {
    assert_eq!(events_per_run % 1000, 0);
    let mut y = format!(
        "apiVersion: ballast.dev/v1alpha1\nkind: Scenario\nmetadata: {{name: bench}}\nagent: {{name: bench-agent, version: '1'}}\nexecution: {{runs: {runs}, seed: 7}}\ntools:\n  - name: fetch\n    operation: read\n    resource: doc/1\n    destination: {{host: api.example, region: GB, dataClasses: [ops]}}\n    latencyMs: 5\n    response: {{bytes: 100}}\nsteps:\n"
    );
    for _ in 0..events_per_run / 1000 {
        y.push_str("  - tool: fetch\n    arguments: {q: x}\n    repeat: 1000\n");
    }
    writeln!(y, "  - final: {{taskCompleted: true}}").unwrap();
    y
}

fn generate(runs: u32, events_per_run: u32) -> Trace {
    let s = Scenario::parse(&scenario_yaml(runs, events_per_run), "bench").unwrap();
    let t = simulate(&s).unwrap();
    assert_eq!(t.runs.len(), runs as usize);
    t
}

struct Fixture {
    name: &'static str,
    jsonl: PathBuf,
    json: PathBuf,
    json_text: String,
    jsonl_bytes: u64,
    json_bytes: u64,
}

fn fixture(dir: &TempDir, name: &'static str, runs: u32, events_per_run: u32) -> Fixture {
    let t = generate(runs, events_per_run);
    let jsonl = dir.path().join(format!("{name}.jsonl"));
    let json = dir.path().join(format!("{name}.json"));
    io::write_trace(&jsonl, &t).unwrap();
    io::write_trace(&json, &t).unwrap();
    let json_text = std::fs::read_to_string(&json).unwrap();
    Fixture {
        name,
        jsonl_bytes: std::fs::metadata(&jsonl).unwrap().len(),
        json_bytes: json_text.len() as u64,
        jsonl,
        json,
        json_text,
    }
}

fn bench_read(c: &mut Criterion) {
    let dir = TempDir::new().unwrap();
    let limits = Limits::default();
    let fixtures = [
        fixture(&dir, "1run-200k-events", 1, 200_000),
        fixture(&dir, "100runs-2k-events", 100, 2_000),
    ];
    for f in &fixtures {
        eprintln!(
            "{}: {} bytes as JSON Lines, {} bytes as JSON",
            f.name, f.jsonl_bytes, f.json_bytes
        );
    }

    let mut g = c.benchmark_group("read-trace");
    g.sample_size(10);
    for f in &fixtures {
        g.throughput(Throughput::Bytes(f.jsonl_bytes));
        g.bench_function(format!("jsonl-streaming/{}", f.name), |b| {
            b.iter(|| io::read_trace(black_box(&f.jsonl), &limits).unwrap())
        });
        g.throughput(Throughput::Bytes(f.json_bytes));
        g.bench_function(format!("json-document/{}", f.name), |b| {
            b.iter(|| io::read_trace(black_box(&f.json), &limits).unwrap())
        });
    }
    g.finish();

    // The parse alone, with the file already in memory.
    let mut g = c.benchmark_group("parse-json");
    g.sample_size(10);
    for f in &fixtures {
        g.throughput(Throughput::Bytes(f.json_bytes));
        g.bench_function(format!("serde_json-from_str/{}", f.name), |b| {
            b.iter(|| serde_json::from_str::<Trace>(black_box(&f.json_text)).unwrap())
        });
    }
    g.finish();
}

fn bench_compare_large(c: &mut Criterion) {
    // Comparison cost grows with events: 100 runs of 2,000 calls each.
    let base = generate(100, 2_000);
    let cand = generate(100, 2_000);
    let catalogue = ballast_cost::Catalogue::synthetic();
    let mut g = c.benchmark_group("compare-large");
    g.sample_size(10);
    g.bench_function("100runs-2k-events", |b| {
        b.iter(|| ballast_diff::compare(black_box(&base), black_box(&cand), &catalogue).unwrap())
    });
    g.finish();
}

fn bench_write(c: &mut Criterion) {
    let t = generate(100, 2_000);
    let mut g = c.benchmark_group("write-trace");
    g.sample_size(10);
    g.bench_function("jsonl/100runs-2k-events", |b| {
        b.iter(|| {
            let mut out = Vec::new();
            io::write_trace_jsonl(black_box(&t), &mut out).unwrap();
            out
        })
    });
    g.bench_function("json/100runs-2k-events", |b| {
        b.iter(|| io::to_json_pretty(black_box(&t)).unwrap())
    });
    g.finish();
}

criterion_group!(benches, bench_read, bench_compare_large, bench_write);
criterion_main!(benches);
