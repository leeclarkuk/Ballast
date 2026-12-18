//! Prices a trace against a catalogue.
//!
//! Rules:
//!
//! * Money is [`Decimal`]; nothing here uses floating point.
//! * Calls of every status are charged. Failed, timed-out and denied calls
//!   are assumed to be billed, which is the conservative assumption.
//! * A quantity without a price becomes a line with no `unit_price` or
//!   `amount`, its item is added to `unpriced`, and the report's `total` is
//!   left empty. `known_total` still sums every priced line.
//! * Lines are aggregated across runs by component, item, retry flag, basis
//!   and unit, and sorted by that key, so output is deterministic.
//! * A line's `retry` flag is true when the event's `attempt` is above 1.
//! * Measured costs are used as given, but only when their currency equals
//!   the catalogue's. Ballast never converts currencies.
//! * Embedding effects are priced from the catalogue's `embeddings` list: if
//!   it has exactly one entry that entry is used; otherwise the effect's
//!   `description` must equal an entry's model name (or `provider/model`).
//!   Anything else is unpriced.
//! * Cached input tokens need a `cachedInputPerMillion`; they are never
//!   priced at the input rate by default.
//! * Zero quantities produce no line.
//! * `per_run` and `per_successful_task` are rounded to 10 decimal places.
//!   Nothing else is rounded.

use std::collections::{BTreeMap, BTreeSet};

use ballast_core::Decimal;
use ballast_core::compare::{CatalogueRef, CostComponent, CostLine, CostReport};
use ballast_core::evidence::Basis;
use ballast_core::money::symbol;
use ballast_core::trace::{Effect, EffectKind, Event, Trace, Unit};

use crate::catalogue::{Catalogue, ModelPrice, WILDCARD_TOOL};

const MILLION: i64 = 1_000_000;
const THOUSAND: i64 = 1_000;

/// A resolved unit price.
#[derive(Debug, Clone)]
struct Rate {
    unit_price: Decimal,
    size: Decimal,
    price_ref: String,
}

/// Aggregation key: component, item, retry, basis, unit label.
type Key = (CostComponent, String, bool, Basis, String);

#[derive(Debug)]
struct Acc {
    quantity: Decimal,
    rate: Result<Rate, String>,
}

struct Ctx<'a> {
    cat: &'a Catalogue,
    models: BTreeMap<(&'a str, &'a str), &'a ModelPrice>,
}

impl Ctx<'_> {
    fn pref(&self, path: &str) -> String {
        format!(
            "{}@{}/{path}",
            self.cat.metadata.name, self.cat.metadata.version
        )
    }

    fn rate(&self, price: Decimal, size: i64, path: &str) -> Rate {
        Rate {
            unit_price: price,
            size: Decimal::from(size),
            price_ref: self.pref(path),
        }
    }
}

/// Prices every run of `trace` with `catalogue`.
pub fn price(trace: &Trace, catalogue: &Catalogue) -> CostReport {
    let ctx = Ctx {
        cat: catalogue,
        models: catalogue
            .models
            .iter()
            .map(|m| ((m.provider.as_str(), m.model.as_str()), m))
            .collect(),
    };
    let mut accs: BTreeMap<Key, Acc> = BTreeMap::new();

    for run in &trace.runs {
        for event in &run.events {
            match event {
                Event::ModelCall(m) => {
                    let retry = m.attempt > 1;
                    let item = format!("{}/{}", m.provider, m.model);
                    let found = ctx
                        .models
                        .get(&(m.provider.as_str(), m.model.as_str()))
                        .copied();
                    let parts = [
                        (CostComponent::InputTokens, m.usage.input_tokens, "input"),
                        (CostComponent::OutputTokens, m.usage.output_tokens, "output"),
                        (
                            CostComponent::CachedInputTokens,
                            m.usage.cached_input_tokens,
                            "cachedInput",
                        ),
                    ];
                    for (component, tokens, part) in parts {
                        if tokens == 0 {
                            continue;
                        }
                        let rate = match found {
                            None => Err(format!("no price for model {item} in the catalogue")),
                            Some(p) => {
                                let price = match component {
                                    CostComponent::InputTokens => Some(p.input_per_million),
                                    CostComponent::OutputTokens => Some(p.output_per_million),
                                    _ => p.cached_input_per_million,
                                };
                                match price {
                                    Some(price) => Ok(ctx.rate(
                                        price,
                                        MILLION,
                                        &format!("models/{item}/{part}"),
                                    )),
                                    None => Err(format!(
                                        "model {item} has no cachedInputPerMillion price"
                                    )),
                                }
                            }
                        };
                        add(
                            &mut accs,
                            (
                                component,
                                item.clone(),
                                retry,
                                m.basis,
                                Unit::Tokens.label().to_string(),
                            ),
                            Decimal::from(tokens),
                            rate,
                        );
                    }
                }
                Event::ToolCall(t) => {
                    let retry = t.attempt > 1;
                    let rate = match ctx.cat.tools.iter().find(|p| p.name == t.tool) {
                        Some(p) => Ok(ctx.rate(p.per_call, 1, &format!("tools/{}", p.name))),
                        None => match ctx.cat.tools.iter().find(|p| p.name == WILDCARD_TOOL) {
                            Some(p) => {
                                Ok(ctx.rate(p.per_call, 1, &format!("tools/{WILDCARD_TOOL}")))
                            }
                            None => Err(format!(
                                "no price for tool {} and no \"*\" default entry",
                                t.tool
                            )),
                        },
                    };
                    add(
                        &mut accs,
                        (
                            CostComponent::ToolInvocations,
                            t.tool.clone(),
                            retry,
                            t.basis,
                            Unit::Calls.label().to_string(),
                        ),
                        Decimal::ONE,
                        rate,
                    );
                    // Effects are billed whatever the call's status, and a
                    // retried call's effects are retry cost too.
                    for e in &t.effects {
                        if e.quantity.is_zero() {
                            continue;
                        }
                        let (component, item, rate) = effect_rate(&ctx, e);
                        add(
                            &mut accs,
                            (component, item, retry, e.basis, e.unit.label().to_string()),
                            e.quantity,
                            rate,
                        );
                    }
                }
            }
        }
        for mc in &run.measured_costs {
            let key = (
                CostComponent::Measured,
                mc.component.clone(),
                false,
                Basis::Confirmed,
                mc.currency.clone(),
            );
            let rate = if mc.currency == catalogue.currency {
                Ok(Rate {
                    unit_price: Decimal::ONE,
                    size: Decimal::ONE,
                    price_ref: ctx.pref(&format!("measured/{}", mc.source)),
                })
            } else {
                Err(format!(
                    "measured cost {:?} is in {} but the catalogue is in {}; Ballast does not convert currencies",
                    mc.component, mc.currency, catalogue.currency
                ))
            };
            add(&mut accs, key, mc.amount, rate);
        }
    }

    build_report(trace, catalogue, accs)
}

fn add(accs: &mut BTreeMap<Key, Acc>, key: Key, quantity: Decimal, rate: Result<Rate, String>) {
    match accs.get_mut(&key) {
        Some(acc) => acc.quantity = sum(acc.quantity, quantity),
        None => {
            accs.insert(key, Acc { quantity, rate });
        }
    }
}

/// Saturating decimal addition, so overflow can never panic.
fn sum(a: Decimal, b: Decimal) -> Decimal {
    a.checked_add(b).unwrap_or(if b.is_sign_negative() {
        Decimal::MIN
    } else {
        Decimal::MAX
    })
}

fn effect_rate(ctx: &Ctx<'_>, e: &Effect) -> (CostComponent, String, Result<Rate, String>) {
    let wrong_unit = |item: &str, expected: Unit| {
        Err(format!(
            "{item} is priced in {}, but the effect is recorded in {}",
            expected.label(),
            e.unit.label()
        ))
    };
    let cat = ctx.cat;
    match e.kind {
        EffectKind::Compute => {
            let r = if e.unit != Unit::VcpuSeconds {
                wrong_unit("compute", Unit::VcpuSeconds)
            } else {
                match &cat.compute {
                    Some(p) => Ok(ctx.rate(p.per_vcpu_second, 1, "compute/perVcpuSecond")),
                    None => Err("no compute price in the catalogue".to_string()),
                }
            };
            (CostComponent::Compute, "compute".to_string(), r)
        }
        EffectKind::DatabaseQuery => {
            let r = if e.unit != Unit::Queries {
                wrong_unit("database queries", Unit::Queries)
            } else {
                match &cat.database_queries {
                    Some(p) => Ok(ctx.rate(p.per_query, 1, "databaseQueries/perQuery")),
                    None => Err("no databaseQueries price in the catalogue".to_string()),
                }
            };
            (
                CostComponent::DatabaseQueries,
                "database-queries".to_string(),
                r,
            )
        }
        EffectKind::StorageOperation => {
            let r = if e.unit != Unit::Requests {
                wrong_unit("storage operations", Unit::Requests)
            } else {
                match &cat.storage_operations {
                    Some(p) => Ok(ctx.rate(
                        p.per_thousand_requests,
                        THOUSAND,
                        "storageOperations/perThousandRequests",
                    )),
                    None => Err("no storageOperations price in the catalogue".to_string()),
                }
            };
            (
                CostComponent::StorageOperations,
                "storage-operations".to_string(),
                r,
            )
        }
        EffectKind::NetworkEgress => {
            let r = if e.unit != Unit::Gigabytes {
                wrong_unit("network transfer", Unit::Gigabytes)
            } else {
                match &cat.network_transfer {
                    Some(p) => Ok(ctx.rate(p.per_gigabyte, 1, "networkTransfer/perGigabyte")),
                    None => Err("no networkTransfer price in the catalogue".to_string()),
                }
            };
            (
                CostComponent::NetworkTransfer,
                "network-egress".to_string(),
                r,
            )
        }
        EffectKind::Embedding => {
            let description = e.description.as_deref().unwrap_or("");
            let entry = match cat.embeddings.as_slice() {
                [only] => Some(only),
                many => many.iter().find(|p| {
                    !description.is_empty()
                        && (description == p.model
                            || description == format!("{}/{}", p.provider, p.model))
                }),
            };
            match entry {
                Some(p) if e.unit == Unit::Tokens => (
                    CostComponent::Embeddings,
                    format!("{}/{}", p.provider, p.model),
                    Ok(ctx.rate(
                        p.per_million,
                        MILLION,
                        &format!("embeddings/{}/{}", p.provider, p.model),
                    )),
                ),
                Some(_) => (
                    CostComponent::Embeddings,
                    "embedding".to_string(),
                    wrong_unit("embeddings", Unit::Tokens),
                ),
                None => {
                    let item = if description.is_empty() {
                        "embedding".to_string()
                    } else {
                        format!("embedding {description}")
                    };
                    (
                        CostComponent::Embeddings,
                        item,
                        Err("cannot choose an embeddings price: the catalogue lists no entry, or several and the effect's description names none of them".to_string()),
                    )
                }
            }
        }
    }
}

fn build_report(trace: &Trace, cat: &Catalogue, accs: BTreeMap<Key, Acc>) -> CostReport {
    let sym = symbol(&cat.currency);
    let mut lines = Vec::with_capacity(accs.len());
    let mut unpriced = BTreeSet::new();
    let mut known_total = Decimal::ZERO;
    let mut by_component: BTreeMap<CostComponent, Decimal> = BTreeMap::new();
    let mut by_basis: BTreeMap<Basis, Decimal> = BTreeMap::new();
    let mut retry_cost = Decimal::ZERO;

    for ((component, item, retry, basis, unit), acc) in accs {
        let priced = acc.rate.and_then(|rate| {
            let amount = acc
                .quantity
                .checked_mul(rate.unit_price)
                .and_then(|n| n.checked_div(rate.size))
                .ok_or_else(|| "arithmetic overflow while pricing".to_string())?;
            Ok((rate, amount))
        });
        let line = match priced {
            Ok((rate, amount)) => {
                known_total = sum(known_total, amount);
                let c = by_component.entry(component).or_default();
                *c = sum(*c, amount);
                let b = by_basis.entry(basis).or_default();
                *b = sum(*b, amount);
                if retry {
                    retry_cost = sum(retry_cost, amount);
                }
                let method = if component == CostComponent::Measured {
                    format!("reported by the system that incurred it: {sym}{amount}")
                } else if rate.size == Decimal::ONE {
                    format!("{} {unit} × {sym}{}", group(acc.quantity), rate.unit_price)
                } else {
                    format!(
                        "{} {unit} ÷ {} × {sym}{}",
                        group(acc.quantity),
                        group(rate.size),
                        rate.unit_price
                    )
                };
                CostLine {
                    component,
                    item,
                    quantity: acc.quantity,
                    unit,
                    unit_price: Some(rate.unit_price),
                    price_unit_size: Some(rate.size),
                    amount: Some(amount),
                    basis,
                    price_ref: Some(rate.price_ref),
                    method,
                    retry,
                }
            }
            Err(reason) => {
                unpriced.insert(format!("{item} ({})", component.label()));
                CostLine {
                    component,
                    item,
                    quantity: acc.quantity,
                    unit,
                    unit_price: None,
                    price_unit_size: None,
                    amount: None,
                    basis,
                    price_ref: None,
                    method: format!("unpriced: {reason}"),
                    retry,
                }
            }
        };
        lines.push(line);
    }

    // A trace that could not record token usage has an unknown cost, not a
    // smaller one: the recorded zeros must not become a known total.
    if trace.completeness.missing.contains("modelCall.usage") {
        unpriced.insert("token usage not recorded for some model calls (modelCall.usage)".into());
    }
    let total = unpriced.is_empty().then_some(known_total);
    let runs = Decimal::from(trace.runs.len());
    let successes = trace
        .runs
        .iter()
        .filter(|r| r.outcome.task_completed)
        .count();
    let divide = |t: Option<Decimal>, n: Decimal| {
        let t = t?;
        if n.is_zero() {
            return None;
        }
        t.checked_div(n).map(|v| v.round_dp(10))
    };

    CostReport {
        currency: cat.currency.clone(),
        catalogue: CatalogueRef {
            name: cat.metadata.name.clone(),
            version: cat.metadata.version.clone(),
            source: cat.metadata.source.clone(),
            synthetic: cat.metadata.synthetic,
            digest: cat.digest(),
        },
        lines,
        known_total,
        total,
        unpriced,
        by_component,
        by_basis,
        retry_cost,
        per_run: divide(total, runs),
        per_successful_task: divide(total, Decimal::from(successes)),
    }
}

/// Formats a decimal with thousands separators: `1234000` becomes `1,234,000`.
fn group(d: Decimal) -> String {
    let s = d.normalize().to_string();
    let (int, frac) = match s.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (s.as_str(), None),
    };
    let (sign, digits) = match int.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", int),
    };
    let mut out = String::from(sign);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if let Some(f) = frac {
        out.push('.');
        out.push_str(f);
    }
    out
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::str::FromStr;

    use ballast_core::trace::{
        AgentIdentity, CallStatus, Completeness, MeasuredCost, ModelCall, OperationKind, Origin,
        Outcome, Permissions, RedactionSummary, Run, RunStatus, ScenarioRef, TokenUsage, ToolCall,
        TraceMetadata,
    };
    use ballast_core::{API_VERSION, trace::TRACE_KIND};
    use proptest::prelude::*;

    use super::*;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap_or_default()
    }

    fn trace(runs: Vec<Run>) -> Trace {
        Trace {
            api_version: API_VERSION.into(),
            kind: TRACE_KIND.into(),
            metadata: TraceMetadata {
                trace_id: "t".into(),
                origin: Origin::Simulated,
                producer: "test".into(),
                created_at: None,
                labels: BTreeMap::new(),
                sources: vec![],
            },
            agent: AgentIdentity {
                name: "a".into(),
                version: "1".into(),
                config_hash: None,
                prompt_hash: None,
            },
            model: None,
            scenario: ScenarioRef {
                id: "s".into(),
                name: None,
                description: None,
                digest: None,
            },
            mcp_servers: vec![],
            tools: vec![],
            permissions: Permissions::default(),
            data_flows: vec![],
            runs,
            completeness: Completeness::default(),
            redaction: RedactionSummary::default(),
        }
    }

    fn run(events: Vec<Event>, completed: bool) -> Run {
        Run {
            index: 0,
            seed: None,
            duration_ms: 0,
            outcome: Outcome {
                status: if completed {
                    RunStatus::Completed
                } else {
                    RunStatus::Failed
                },
                task_completed: completed,
                reason: None,
                answer_hash: None,
            },
            events,
            measured_costs: vec![],
        }
    }

    fn model_call(model: &str, input: u64, output: u64, cached: u64, attempt: u32) -> Event {
        Event::ModelCall(ModelCall {
            seq: 0,
            start_ms: 0,
            duration_ms: 1,
            provider: "synthetic".into(),
            model: model.into(),
            usage: TokenUsage {
                input_tokens: input,
                output_tokens: output,
                cached_input_tokens: cached,
            },
            status: CallStatus::Success,
            attempt,
            retry_of: None,
            request_hash: None,
            destination: None,
            basis: Basis::Observed,
        })
    }

    fn tool_call(tool: &str, attempt: u32, effects: Vec<Effect>) -> Event {
        Event::ToolCall(ToolCall {
            seq: 0,
            start_ms: 0,
            duration_ms: 1,
            call_id: "c".into(),
            tool: tool.into(),
            server: None,
            operation: OperationKind::Read,
            privileged: false,
            resource: None,
            destination: None,
            status: CallStatus::Error,
            attempt,
            retry_of: None,
            arguments_hash: None,
            arguments: None,
            response_hash: None,
            response_bytes: None,
            effects,
            basis: Basis::Observed,
        })
    }

    fn effect(kind: EffectKind, q: &str, unit: Unit, desc: Option<&str>) -> Effect {
        Effect {
            kind,
            quantity: d(q),
            unit,
            basis: Basis::Estimated,
            description: desc.map(String::from),
        }
    }

    fn no_wildcard() -> Catalogue {
        let mut c = Catalogue::synthetic();
        c.tools.retain(|t| t.name != WILDCARD_TOOL);
        c
    }

    #[test]
    fn input_tokens_are_exact() {
        let t = trace(vec![run(
            vec![model_call("synthetic-large", 1800, 0, 0, 1)],
            true,
        )]);
        let r = price(&t, &Catalogue::synthetic());
        assert_eq!(r.total, Some(d("0.00432")));
        assert_eq!(r.known_total, d("0.00432"));
        let line = &r.lines[0];
        assert_eq!(line.amount, Some(d("0.00432")));
        assert_eq!(line.unit_price, Some(d("2.40")));
        assert_eq!(line.price_unit_size, Some(d("1000000")));
        assert_eq!(
            line.price_ref.as_deref(),
            Some("synthetic@2026-12/models/synthetic/synthetic-large/input")
        );
        assert_eq!(line.method, "1,800 tokens ÷ 1,000,000 × £2.40");
        assert!(r.catalogue.synthetic);
    }

    #[test]
    fn all_three_token_components() {
        let t = trace(vec![run(
            vec![model_call(
                "synthetic-large",
                1_000_000,
                500_000,
                2_000_000,
                1,
            )],
            true,
        )]);
        let r = price(&t, &Catalogue::synthetic());
        // 2.40 + 6.00 + 0.48
        assert_eq!(r.total, Some(d("8.88")));
        assert_eq!(
            r.by_component.get(&CostComponent::OutputTokens),
            Some(&d("6.00"))
        );
        assert_eq!(r.by_basis.get(&Basis::Observed), Some(&d("8.88")));
        assert_eq!(r.per_run, Some(d("8.88")));
        assert_eq!(r.per_successful_task, Some(d("8.88")));
    }

    #[test]
    fn unknown_model_is_unpriced_not_zero() {
        let t = trace(vec![run(
            vec![
                model_call("mystery", 1000, 10, 0, 1),
                model_call("synthetic-large", 1_000_000, 0, 0, 1),
            ],
            true,
        )]);
        let r = price(&t, &Catalogue::synthetic());
        assert_eq!(r.total, None);
        assert_eq!(r.known_total, d("2.40"));
        assert_eq!(r.per_run, None);
        assert_eq!(r.per_successful_task, None);
        assert!(r.unpriced.contains("synthetic/mystery (Input tokens)"));
        assert!(r.unpriced.contains("synthetic/mystery (Output tokens)"));
        let l = r.lines.iter().find(|l| l.item == "synthetic/mystery");
        assert!(l.is_some_and(|l| l.amount.is_none()
            && l.unit_price.is_none()
            && l.method.starts_with("unpriced")));
    }

    #[test]
    fn missing_cached_price_is_unpriced() {
        let mut c = Catalogue::synthetic();
        for m in &mut c.models {
            m.cached_input_per_million = None;
        }
        let t = trace(vec![run(
            vec![model_call("synthetic-large", 0, 0, 10, 1)],
            true,
        )]);
        let r = price(&t, &c);
        assert_eq!(r.total, None);
        assert_eq!(r.known_total, Decimal::ZERO);
    }

    #[test]
    fn tool_prices_and_wildcard() {
        let t = trace(vec![run(
            vec![
                tool_call("get_service_health", 1, vec![]),
                tool_call("other", 1, vec![]),
                tool_call("other", 1, vec![]),
            ],
            true,
        )]);
        let r = price(&t, &Catalogue::synthetic());
        assert_eq!(r.known_total, d("0.0050"));
        assert_eq!(r.total, Some(d("0.0050")));
        let other = r.lines.iter().find(|l| l.item == "other");
        assert!(
            other.is_some_and(|l| l.quantity == d("2")
                && l.price_ref.as_deref() == Some("synthetic@2026-12/tools/*"))
        );
    }

    #[test]
    fn absent_wildcard_means_unpriced() {
        let t = trace(vec![run(
            vec![
                tool_call("get_service_health", 1, vec![]),
                tool_call("other", 1, vec![]),
            ],
            true,
        )]);
        let r = price(&t, &no_wildcard());
        assert_eq!(r.total, None);
        assert_eq!(r.known_total, d("0.0010"));
        assert!(r.unpriced.contains("other (Tool invocations)"));
    }

    #[test]
    fn effects_are_priced_per_unit_size() {
        let effects = vec![
            effect(EffectKind::Compute, "10", Unit::VcpuSeconds, None),
            effect(EffectKind::DatabaseQuery, "5", Unit::Queries, None),
            effect(EffectKind::StorageOperation, "500", Unit::Requests, None),
            effect(EffectKind::NetworkEgress, "2", Unit::Gigabytes, None),
            effect(EffectKind::Embedding, "1000000", Unit::Tokens, None),
        ];
        let t = trace(vec![run(
            vec![tool_call("get_service_health", 1, effects)],
            true,
        )]);
        let r = price(&t, &Catalogue::synthetic());
        let get = |c| r.by_component.get(&c).copied();
        assert_eq!(get(CostComponent::Compute), Some(d("0.00012")));
        assert_eq!(get(CostComponent::DatabaseQueries), Some(d("0.000020")));
        assert_eq!(get(CostComponent::StorageOperations), Some(d("0.0002")));
        assert_eq!(get(CostComponent::NetworkTransfer), Some(d("0.14")));
        assert_eq!(get(CostComponent::Embeddings), Some(d("0.10")));
        assert!(r.total.is_some());
        // Effects of a failed call are still charged.
        assert!(r.known_total > d("0.24"));
    }

    #[test]
    fn wrong_effect_unit_is_unpriced() {
        let t = trace(vec![run(
            vec![tool_call(
                "get_service_health",
                1,
                vec![effect(EffectKind::Compute, "3", Unit::Calls, None)],
            )],
            true,
        )]);
        let r = price(&t, &Catalogue::synthetic());
        assert_eq!(r.total, None);
        assert!(r.lines.iter().any(|l| l.component == CostComponent::Compute && l.method.contains("vCPU-seconds")));
    }

    #[test]
    fn embedding_selection() {
        let mut c = Catalogue::synthetic();
        if let Some(e) = c.embeddings.first().cloned() {
            c.embeddings.push(crate::catalogue::EmbeddingPrice {
                model: "other-embed".into(),
                per_million: d("0.50"),
                ..e
            });
        }
        let named = effect(
            EffectKind::Embedding,
            "1000000",
            Unit::Tokens,
            Some("other-embed"),
        );
        let unnamed = effect(EffectKind::Embedding, "1000000", Unit::Tokens, None);
        let r = price(
            &trace(vec![run(
                vec![tool_call("get_service_health", 1, vec![named])],
                true,
            )]),
            &c,
        );
        assert_eq!(
            r.by_component.get(&CostComponent::Embeddings),
            Some(&d("0.50"))
        );
        let r = price(
            &trace(vec![run(
                vec![tool_call("get_service_health", 1, vec![unnamed])],
                true,
            )]),
            &c,
        );
        assert_eq!(r.total, None);
        // With no embeddings entry at all, also unpriced.
        c.embeddings.clear();
        let e = effect(EffectKind::Embedding, "1", Unit::Tokens, None);
        assert_eq!(
            price(
                &trace(vec![run(
                    vec![tool_call("get_service_health", 1, vec![e])],
                    true
                )]),
                &c
            )
            .total,
            None
        );
    }

    #[test]
    fn measured_costs_and_currency_mismatch() {
        let mut r1 = run(vec![], true);
        r1.measured_costs = vec![
            MeasuredCost {
                component: "inference".into(),
                amount: d("1.25"),
                currency: "GBP".into(),
                source: "invoice".into(),
            },
            MeasuredCost {
                component: "inference".into(),
                amount: d("0.75"),
                currency: "GBP".into(),
                source: "invoice".into(),
            },
        ];
        let rep = price(&trace(vec![r1.clone()]), &Catalogue::synthetic());
        assert_eq!(rep.total, Some(d("2.00")));
        assert_eq!(rep.by_basis.get(&Basis::Confirmed), Some(&d("2.00")));
        assert_eq!(rep.lines.len(), 1);

        r1.measured_costs.push(MeasuredCost {
            component: "gpu".into(),
            amount: d("9"),
            currency: "USD".into(),
            source: "bill".into(),
        });
        let rep = price(&trace(vec![r1]), &Catalogue::synthetic());
        assert_eq!(rep.total, None);
        assert_eq!(rep.known_total, d("2.00"));
        assert!(rep.unpriced.contains("gpu (Measured)"));
    }

    #[test]
    fn retry_cost_is_attributed() {
        let t = trace(vec![run(
            vec![
                model_call("synthetic-large", 1_000_000, 0, 0, 1),
                model_call("synthetic-large", 1_000_000, 0, 0, 2),
                tool_call("get_service_health", 3, vec![]),
            ],
            true,
        )]);
        let r = price(&t, &Catalogue::synthetic());
        assert_eq!(r.known_total, d("4.801"));
        assert_eq!(r.retry_cost, d("2.401"));
        assert_eq!(r.lines.iter().filter(|l| l.retry).count(), 2);
        assert_eq!(
            r.lines
                .iter()
                .filter(|l| l.component == CostComponent::InputTokens)
                .count(),
            2
        );
    }

    #[test]
    fn zero_successful_tasks() {
        let t = trace(vec![run(
            vec![model_call("synthetic-large", 1_000_000, 0, 0, 1)],
            false,
        )]);
        let r = price(&t, &Catalogue::synthetic());
        assert_eq!(r.total, Some(d("2.40")));
        assert_eq!(r.per_run, Some(d("2.40")));
        assert_eq!(r.per_successful_task, None);
    }

    #[test]
    fn per_run_is_rounded_to_ten_places() {
        let mut runs = vec![run(
            vec![model_call("synthetic-large", 1_000_000, 0, 0, 1)],
            true,
        )];
        runs.push(run(vec![], true));
        runs.push(run(vec![], true));
        let r = price(&trace(runs), &Catalogue::synthetic());
        assert_eq!(r.per_run, Some(d("0.8")));
        let r = price(
            &trace(vec![
                run(
                    vec![model_call("synthetic-large", 1, 0, 0, 1)],
                    true
                );
                3
            ]),
            &Catalogue::synthetic(),
        );
        assert!(r.per_run.is_some_and(|p| p.scale() <= 10));
    }

    #[test]
    fn empty_trace_prices_to_zero_with_no_per_run() {
        let r = price(&trace(vec![]), &Catalogue::synthetic());
        assert_eq!(r.total, Some(Decimal::ZERO));
        assert_eq!(r.per_run, None);
        assert!(r.lines.is_empty());
    }

    #[test]
    fn grouping_formats_numbers() {
        assert_eq!(group(d("1234000")), "1,234,000");
        assert_eq!(group(d("12")), "12");
        assert_eq!(group(d("1234.5")), "1,234.5");
    }

    proptest! {
        #[test]
        fn total_is_sum_of_lines(
            specs in proptest::collection::vec((0u64..5_000_000, 0u64..5_000_000, 0u64..5_000_000, 1u32..4, 0usize..3), 0..12)
        ) {
            let models = ["synthetic-large", "synthetic-small", "synthetic-large"];
            let events: Vec<Event> = specs.iter().map(|&(i, o, c, a, m)| model_call(models[m], i, o, c, a)).collect();
            let t = trace(vec![run(events, true)]);
            let r = price(&t, &Catalogue::synthetic());
            let lines_sum: Decimal = r.lines.iter().filter_map(|l| l.amount).sum();
            prop_assert_eq!(r.total, Some(lines_sum));
            prop_assert_eq!(r.known_total, lines_sum);
            let comp_sum: Decimal = r.by_component.values().copied().sum();
            prop_assert_eq!(comp_sum, lines_sum);
            prop_assert!(r.retry_cost <= r.known_total);
        }

        #[test]
        fn pricing_is_additive_across_runs(
            specs in proptest::collection::vec((0u64..5_000_000, 0u64..5_000_000, 1u32..3), 0..8)
        ) {
            let events: Vec<Event> = specs.iter().map(|&(i, o, a)| model_call("synthetic-large", i, o, 0, a)).collect();
            let events_plus = [events.clone(), vec![tool_call("anything", 1, vec![])]].concat();
            let once = trace(vec![run(events_plus.clone(), true)]);
            let twice = trace(vec![run(events_plus.clone(), true), run(events_plus, true)]);
            let c = Catalogue::synthetic();
            let (a, b) = (price(&once, &c), price(&twice, &c));
            prop_assert_eq!(b.known_total, a.known_total * Decimal::TWO);
            prop_assert_eq!(b.retry_cost, a.retry_cost * Decimal::TWO);
        }
    }
}
