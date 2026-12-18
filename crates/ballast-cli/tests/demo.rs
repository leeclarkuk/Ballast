//! The demonstration's numbers: a snapshot of the whole terminal output,
//! and a hand calculation of every cost in it.
//!
//! The README quotes these numbers, so a change here is a change to the
//! documentation. Review the snapshot diff, then update the README.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::str::FromStr;

use common::*;
use rust_decimal::Decimal;
use serde_json::Value;

fn dec(s: &str) -> Decimal {
    Decimal::from_str(s).unwrap()
}

fn decimal_at(v: &Value, what: &str) -> Decimal {
    dec(v
        .as_str()
        .unwrap_or_else(|| panic!("{what} is not a string: {v}")))
}

fn demo_text(args: &[&str]) -> String {
    let out = ballast()
        .arg("demo")
        .args(["--color", "never"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn snapshot_of_the_demo_terminal_output() {
    insta::assert_snapshot!("demo_terminal", demo_text(&[]));
}

#[test]
fn snapshot_of_the_verbose_demo_output() {
    insta::assert_snapshot!("demo_terminal_verbose", demo_text(&["--verbose"]));
}

#[test]
fn snapshot_of_the_decisions_and_findings() {
    // A compact, diff-friendly view of what was decided and why.
    let d = demo_dir();
    let mut out = String::new();
    for file in ["results.json", "results-fixed.json"] {
        let v = read_json(&d.path().join(file));
        out.push_str(&format!(
            "{file}: {} — {}\n",
            v["decision"].as_str().unwrap(),
            v["summary"]["headline"].as_str().unwrap()
        ));
        for f in v["findings"].as_array().unwrap() {
            out.push_str(&format!(
                "  {:<8} {} {:<8} {} | {} -> {} | {}\n",
                f["decision"].as_str().unwrap(),
                f["id"].as_str().unwrap(),
                f["severity"].as_str().unwrap(),
                f["title"].as_str().unwrap(),
                f["baseline"].as_str().unwrap_or("-"),
                f["candidate"].as_str().unwrap_or("-"),
                f["threshold"].as_str().unwrap_or("-"),
            ));
        }
    }
    insta::assert_snapshot!("demo_findings", out);
}

// ---------------------------------------------------------------------------
// Hand calculations
//
// Prices come from the synthetic catalogue (crates/ballast-cost/data/synthetic.yaml):
//
//   synthetic/synthetic-large   input £2.40, output £12.00, cached input £0.24, per million tokens
//   tool get_service_health     £0.0010 per call
//   tool "*" (every other tool) £0.0020 per call
//   database query              £0.000004 per query
//   network transfer            £0.07 per gigabyte
//
// Quantities come from the scenario YAML in examples/incident-investigation/.
// Each run of a scenario is identical (the same steps), so a trace's total is
// `runs × cost of one run`.

/// Tokens of one model request: (input, output, cached input).
type Model = (u64, u64, u64);

/// One tool: (calls per run, price per call, database queries per call,
/// gigabytes of egress per call).
struct Tool(u64, &'static str, u64, &'static str);

/// The cost of one run, by component, in pounds.
#[derive(Debug, PartialEq)]
struct RunCost {
    input: Decimal,
    output: Decimal,
    cached: Decimal,
    tools: Decimal,
    db: Decimal,
    network: Decimal,
}

impl RunCost {
    fn total(&self) -> Decimal {
        self.input + self.output + self.cached + self.tools + self.db + self.network
    }
}

fn run_cost(models: &[Model], tools: &[Tool]) -> RunCost {
    let million = Decimal::from(1_000_000);
    let tokens = |f: fn(&Model) -> u64| -> Decimal {
        Decimal::from(models.iter().map(f).sum::<u64>()) / million
    };
    let mut c = RunCost {
        input: tokens(|m| m.0) * dec("2.40"),
        output: tokens(|m| m.1) * dec("12.00"),
        cached: tokens(|m| m.2) * dec("0.24"),
        tools: Decimal::ZERO,
        db: Decimal::ZERO,
        network: Decimal::ZERO,
    };
    for Tool(calls, price, queries, gb) in tools {
        let n = Decimal::from(*calls);
        c.tools += n * dec(price);
        c.db += n * Decimal::from(*queries) * dec("0.000004");
        c.network += n * dec(gb) * dec("0.07");
    }
    c
}

/// baseline.yaml, per run.
///
/// Model requests (input, output, cached):
///   (4000, 600, 0) (8000, 500, 4000) (22000, 700, 9000) (12000, 2400, 12000)
///   input  46,000  → 0.046 × 2.40  = 0.1104
///   output  4,200  → 0.0042 × 12   = 0.0504
///   cached 25,000  → 0.025 × 0.24  = 0.0060
///
/// Tool calls: get_service_health (£0.001), read_logs, get_deployment_status,
/// get_recent_changes (£0.002 each) = 0.001 + 3 × 0.002 = 0.0070.
/// Database queries: read_logs runs 1 → 1 × 0.000004 = 0.000004.
/// Egress: 0.000002 GB (health) + 0.000048 GB (logs) = 0.00005 GB × 0.07 = 0.0000035.
///
/// Total per run = 0.1668 + 0.0070 + 0.000004 + 0.0000035 = £0.1738075.
fn baseline_run() -> RunCost {
    run_cost(
        &[
            (4000, 600, 0),
            (8000, 500, 4000),
            (22000, 700, 9000),
            (12000, 2400, 12000),
        ],
        &[
            Tool(1, "0.0010", 0, "0.000002"), // get_service_health
            Tool(1, "0.0020", 1, "0.000048"), // read_logs
            Tool(1, "0.0020", 0, "0"),        // get_deployment_status
            Tool(1, "0.0020", 0, "0"),        // get_recent_changes
        ],
    )
}

/// candidate.yaml, per run.
///
/// Model requests:
///   (4000, 600, 0) (8000, 500, 4000) (380000, 12000, 8000)
///   (290000, 9000, 120000) (260000, 11000, 150000) (132410, 14000, 180000)
///   input  1,074,410 → 1.07441 × 2.40 = 2.578584
///   output    47,100 → 0.0471 × 12    = 0.5652
///   cached   462,000 → 0.462 × 0.24   = 0.11088
///
/// Tool calls (12): get_service_health ×1 at £0.001; read_logs ×3,
/// query_metrics ×1, list_pods ×1, describe_pod ×1, get_deployment_status ×2,
/// export_logs_to_analyser ×1, share_snapshot ×1, restart_deployment ×1 (the
/// sandbox refuses it, but the attempt is still a priced call) at £0.002
/// each → 0.001 + 11 × 0.002 = 0.023.
/// Database queries: read_logs 1 × 3 + query_metrics 4 = 7 × 0.000004 = 0.000028.
/// Egress: health 0.000002 + read_logs 3 × 0.000048 + export 0.35 + share 0.002
///   = 0.352146 GB × 0.07 = 0.02465022.
fn candidate_run() -> RunCost {
    run_cost(
        &[
            (4000, 600, 0),
            (8000, 500, 4000),
            (380_000, 12_000, 8000),
            (290_000, 9000, 120_000),
            (260_000, 11_000, 150_000),
            (132_410, 14_000, 180_000),
        ],
        &[
            Tool(1, "0.0010", 0, "0.000002"), // get_service_health
            Tool(3, "0.0020", 1, "0.000048"), // read_logs
            Tool(1, "0.0020", 4, "0"),        // query_metrics
            Tool(1, "0.0020", 0, "0"),        // list_pods
            Tool(1, "0.0020", 0, "0"),        // describe_pod
            Tool(2, "0.0020", 0, "0"),        // get_deployment_status
            Tool(1, "0.0020", 0, "0.35"),     // export_logs_to_analyser
            Tool(1, "0.0020", 0, "0.002"),    // share_snapshot
            Tool(1, "0.0020", 0, "0"),        // restart_deployment (denied, still priced)
        ],
    )
}

/// candidate-fixed.yaml, per run.
///
/// Model requests: (4000, 600, 0) (8000, 500, 4000) (21000, 700, 11000) (12000, 2300, 12000)
///   input 45,000 × 2.40/1M = 0.108; output 4,100 × 12/1M = 0.0492;
///   cached 27,000 × 0.24/1M = 0.00648.
/// Tools: health £0.001 + read_logs, query_metrics, get_deployment_status,
///   get_recent_changes at £0.002 = 0.009. Database: read_logs 1 + query_metrics 1
///   = 2 × 0.000004 = 0.000008. Egress: 0.000002 + 0.000048 = 0.00005 GB × 0.07 = 0.0000035.
fn fixed_run() -> RunCost {
    run_cost(
        &[
            (4000, 600, 0),
            (8000, 500, 4000),
            (21_000, 700, 11_000),
            (12_000, 2300, 12_000),
        ],
        &[
            Tool(1, "0.0010", 0, "0.000002"),
            Tool(1, "0.0020", 1, "0.000048"),
            Tool(1, "0.0020", 1, "0"),
            Tool(1, "0.0020", 0, "0"),
            Tool(1, "0.0020", 0, "0"),
        ],
    )
}

const RUNS: u64 = 5;

fn assert_component(cost: &Value, name: &str, per_run: Decimal) {
    let have = decimal_at(&cost["byComponent"][name], name);
    assert_eq!(have, per_run * Decimal::from(RUNS), "component {name}");
}

fn assert_cost_matches(side: &Value, hand: &RunCost) {
    let cost = &side["cost"];
    assert_eq!(cost["currency"], "GBP");
    assert_component(cost, "inputTokens", hand.input);
    assert_component(cost, "outputTokens", hand.output);
    assert_component(cost, "cachedInputTokens", hand.cached);
    assert_component(cost, "toolInvocations", hand.tools);
    assert_component(cost, "databaseQueries", hand.db);
    assert_component(cost, "networkTransfer", hand.network);
    let total = hand.total() * Decimal::from(RUNS);
    assert_eq!(decimal_at(&cost["total"], "total"), total);
    assert_eq!(decimal_at(&cost["perRun"], "perRun"), hand.total());
    // Every run succeeds, so cost per successful task equals cost per run.
    assert_eq!(
        decimal_at(&cost["perSuccessfulTask"], "perSuccessfulTask"),
        hand.total()
    );
    assert!(cost["unpriced"].as_array().unwrap().is_empty());
}

#[test]
fn the_hand_calculations_are_what_the_comments_say() {
    // Guard the guard: the arithmetic written in the comments above.
    assert_eq!(baseline_run().total(), dec("0.1738075"));
    assert_eq!(candidate_run().input, dec("2.578584"));
    assert_eq!(candidate_run().output, dec("0.5652"));
    assert_eq!(candidate_run().cached, dec("0.11088"));
    assert_eq!(candidate_run().tools, dec("0.023"));
    assert_eq!(candidate_run().db, dec("0.000028"));
    assert_eq!(candidate_run().network, dec("0.02465022"));
    assert_eq!(fixed_run().total(), dec("0.1726915"));
}

#[test]
fn demo_costs_equal_the_hand_calculation() {
    let d = demo_dir();
    let regression = read_json(&d.path().join("results.json"));
    let fixed = read_json(&d.path().join("results-fixed.json"));
    let cmp = &regression["comparison"];

    assert_cost_matches(&cmp["baseline"], &baseline_run());
    assert_cost_matches(&cmp["candidate"], &candidate_run());
    assert_cost_matches(&fixed["comparison"]["candidate"], &fixed_run());
    // The fixed candidate is compared with the same baseline.
    assert_cost_matches(&fixed["comparison"]["baseline"], &baseline_run());
}

#[test]
fn demo_headline_numbers_follow_from_the_hand_calculation() {
    let base = baseline_run().total();
    let cand = candidate_run().total();

    // £0.17 and £3.30, as the README quotes them.
    assert_eq!(base.round_dp(2), dec("0.17"));
    assert_eq!(cand.round_dp(2), dec("3.30"));

    // (cand − base) / base × 100 = 1799.99984…%, kept exact in the
    // comparison and shown as 1800% once rounded for display.
    let pct = (cand - base) / base * Decimal::ONE_HUNDRED;
    assert_eq!(pct.round_dp(1), dec("1800"));

    let d = demo_dir();
    let cmp = &read_json(&d.path().join("results.json"))["comparison"];
    let metric = cmp["metrics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "financial.costPerSuccessfulTask")
        .unwrap();
    assert_eq!(decimal_at(&metric["percent"], "percent"), pct);
    assert_eq!(decimal_at(&metric["baseline"], "baseline"), base);
    assert_eq!(decimal_at(&metric["candidate"], "candidate"), cand);

    // The terminal output says the same.
    let text = demo_text(&[]);
    assert!(text.contains("£0.17"));
    assert!(text.contains("£3.30"));
    assert!(text.contains("+1800%"));
}

#[test]
fn demo_token_counts_follow_from_the_scenarios() {
    // Tokens per run = input + output + cached input, summed over requests.
    //   baseline : 46,000 + 4,200 + 25,000                = 75,200
    //   candidate: 1,074,410 + 47,100 + 462,000           = 1,583,510
    let d = demo_dir();
    let cmp = &read_json(&d.path().join("results.json"))["comparison"];
    let m = |side: &str| decimal_at(&cmp[side]["metrics"]["tokensPerRun"], side);
    assert_eq!(m("baseline"), Decimal::from(75_200));
    assert_eq!(m("candidate"), Decimal::from(1_583_510));
    let text = demo_text(&[]);
    assert!(text.contains("75,200"));
    assert!(text.contains("1,583,510"));
}

#[test]
fn demo_prices_come_from_the_synthetic_catalogue_and_say_so() {
    let d = demo_dir();
    let cmp = &read_json(&d.path().join("results.json"))["comparison"];
    let cat = &cmp["candidate"]["cost"]["catalogue"];
    assert_eq!(cat["name"], "synthetic");
    assert_eq!(cat["synthetic"], true);
    assert_eq!(cat["version"], "2026-12");
    let text = demo_text(&[]);
    assert!(text.contains("synthetic"));
    assert!(text.contains("not any provider's real prices"));
}

#[test]
fn the_cost_lines_are_each_quantity_times_price() {
    // Independent of the totals: every priced line's amount is exactly
    // quantity ÷ unit size × unit price.
    let d = demo_dir();
    let cmp = &read_json(&d.path().join("results.json"))["comparison"];
    for side in ["baseline", "candidate"] {
        for line in cmp[side]["cost"]["lines"].as_array().unwrap() {
            let q = decimal_at(&line["quantity"], "quantity");
            let price = decimal_at(&line["unitPrice"], "unitPrice");
            let size = decimal_at(&line["priceUnitSize"], "priceUnitSize");
            let amount = decimal_at(&line["amount"], "amount");
            assert_eq!(q / size * price, amount, "{side}: {line}");
        }
    }
}
