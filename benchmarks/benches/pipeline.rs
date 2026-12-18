//! The demo pipeline, stage by stage: simulate, compare, evaluate the
//! policy, render, and all of it together.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::hint::black_box;

use ballast_cost::Catalogue;
use ballast_policy::Policy;
use ballast_replay::{Scenario, simulate};
use ballast_report::{Format, RenderOptions, render_check};
use criterion::{Criterion, criterion_group, criterion_main};

const BASELINE: &str = include_str!("../../examples/incident-investigation/baseline.yaml");
const CANDIDATE: &str = include_str!("../../examples/incident-investigation/candidate.yaml");
const FIXED: &str = include_str!("../../examples/incident-investigation/candidate-fixed.yaml");
const POLICY: &str = include_str!("../../examples/incident-investigation/ballast.yaml");

fn scenario(text: &str) -> Scenario {
    Scenario::parse(text, "bench").unwrap()
}

fn bench_simulate(c: &mut Criterion) {
    let mut g = c.benchmark_group("simulate");
    for (name, text) in [
        ("baseline", BASELINE),
        ("candidate", CANDIDATE),
        ("candidate-fixed", FIXED),
    ] {
        let s = scenario(text);
        g.bench_function(name, |b| b.iter(|| simulate(black_box(&s)).unwrap()));
    }
    g.finish();
}

fn bench_parse(c: &mut Criterion) {
    let mut g = c.benchmark_group("parse");
    g.bench_function("scenario", |b| b.iter(|| scenario(black_box(CANDIDATE))));
    g.bench_function("policy", |b| {
        b.iter(|| Policy::parse(black_box(POLICY), "bench").unwrap())
    });
    g.finish();
}

fn bench_compare(c: &mut Criterion) {
    let base = simulate(&scenario(BASELINE)).unwrap();
    let cand = simulate(&scenario(CANDIDATE)).unwrap();
    let catalogue = Catalogue::synthetic();
    c.bench_function("compare/demo-baseline-vs-candidate", |b| {
        b.iter(|| ballast_diff::compare(black_box(&base), black_box(&cand), &catalogue).unwrap())
    });
}

fn bench_policy(c: &mut Criterion) {
    let base = simulate(&scenario(BASELINE)).unwrap();
    let cand = simulate(&scenario(CANDIDATE)).unwrap();
    let comparison = ballast_diff::compare(&base, &cand, &Catalogue::synthetic()).unwrap();
    let policy = Policy::parse(POLICY, "bench").unwrap();
    let mut g = c.benchmark_group("policy");
    g.bench_function("evaluate", |b| {
        b.iter(|| ballast_policy::evaluate(black_box(&policy), black_box(&comparison)).unwrap())
    });
    g.bench_function("check", |b| {
        b.iter(|| ballast_policy::check(&policy, None, black_box(comparison.clone())).unwrap())
    });
    g.finish();
}

fn bench_render(c: &mut Criterion) {
    let base = simulate(&scenario(BASELINE)).unwrap();
    let cand = simulate(&scenario(CANDIDATE)).unwrap();
    let comparison = ballast_diff::compare(&base, &cand, &Catalogue::synthetic()).unwrap();
    let policy = Policy::parse(POLICY, "bench").unwrap();
    let result = ballast_policy::check(&policy, None, comparison).unwrap();
    let opts = RenderOptions::default();
    let mut g = c.benchmark_group("render");
    for (name, format) in [
        ("terminal", Format::Terminal),
        ("json", Format::Json),
        ("markdown", Format::Markdown),
        ("sarif", Format::Sarif),
        ("junit", Format::Junit),
        ("html", Format::Html),
    ] {
        g.bench_function(name, |b| {
            b.iter(|| render_check(black_box(&result), format, &opts).unwrap())
        });
    }
    g.finish();
}

/// Everything `ballast demo` does, minus printing: parse three scenarios and
/// the policy, simulate fifteen runs, compare twice, evaluate twice, and
/// render the terminal report.
fn bench_demo(c: &mut Criterion) {
    let opts = RenderOptions::default();
    c.bench_function("demo/full-pipeline", |b| {
        b.iter(|| {
            let baseline = simulate(&scenario(BASELINE)).unwrap();
            let candidate = simulate(&scenario(CANDIDATE)).unwrap();
            let fixed = simulate(&scenario(FIXED)).unwrap();
            let policy = Policy::parse(POLICY, "bench").unwrap();
            let catalogue = Catalogue::synthetic();
            let regression = ballast_policy::check(
                &policy,
                None,
                ballast_diff::compare(&baseline, &candidate, &catalogue).unwrap(),
            )
            .unwrap();
            let corrected = ballast_policy::check(
                &policy,
                None,
                ballast_diff::compare(&baseline, &fixed, &catalogue).unwrap(),
            )
            .unwrap();
            let text = render_check(&regression, Format::Terminal, &opts).unwrap();
            black_box((text, corrected))
        })
    });
}

criterion_group!(
    benches,
    bench_simulate,
    bench_parse,
    bench_compare,
    bench_policy,
    bench_render,
    bench_demo
);
criterion_main!(benches);
