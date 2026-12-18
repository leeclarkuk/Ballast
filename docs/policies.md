# Policies

A policy is a YAML document of limits. `ballast check` applies it to the comparison of a baseline and a candidate trace and returns one finding per enabled rule, and an overall decision. The policy engine is the only part of Ballast that decides. It compares decimal numbers and sets. It uses no model, no network and no clock, so the same policy and the same comparison always produce the same result.

The schema is [`schemas/policy.schema.json`](../schemas/policy.schema.json). Ready-made policies are in [`examples/policies/`](../examples/policies/): `balanced.yaml`, `strict.yaml`, `cost-only.yaml`, `data-residency-eu.yaml` and `observed-evidence.yaml`.

## A complete example

```yaml
apiVersion: ballast.dev/v1alpha1
kind: RegressionPolicy
metadata:
  name: production-agent
spec:
  behaviour:
    minimumSuccessRate: 0.95
    maximumNewTools: 0
    maximumRetries: 3
    allowDuplicateMutations: false
  permissions:
    allowExpandedReach: false
    allowNewPrivilegedOperations: false
  data:
    allowedRegions:
      - GB
    allowNewDestinations: false
    allowUnresolvedDestinations: false
  cost:
    currency: GBP
    maximumPerTask: 2.00
    maximumIncreasePercent: 10
    allowUnknownCosts: false
  performance:
    maximumLatencyIncreasePercent: 20
    maximumTokenIncreasePercent: 15
  evidence:
    incomplete: fail
```

This parses: `ballast validate` accepts it, and the unit tests for the policy crate parse the same text.

## Document structure

| Field | Meaning |
|---|---|
| `apiVersion` | Must be `ballast.dev/v1alpha1` |
| `kind` | Must be `RegressionPolicy` |
| `metadata.name` | Required, not empty |
| `metadata.description` | Optional |
| `spec` | The rules, in eight sections: `behaviour`, `infrastructure`, `permissions`, `data`, `cost`, `performance`, `reliability` and `evidence` |

Every struct rejects unknown fields, so a misspelt rule is an error and not a silently ignored setting.

## Defaults

- **A rule you do not write is not evaluated.** An empty `spec` enables only the evidence rules below.
- **The evidence rules always run**, with safe defaults:
  - `spec.evidence.incomplete` defaults to `unknown`: missing evidence gives the decision `unknown`, exit status 4.
  - `spec.evidence.minimumRuns` defaults to 1.
  - `spec.evidence.requireSameScenario` defaults to `true`, which enables `BAL-EVD-003`.
  - `spec.evidence.allowSimulated` defaults to `true`. `BAL-EVD-004` runs only when you set it to `false`.
- **A boolean `allow…` field enables its rule when it is written.** `allowNewDestinations: false` forbids new destinations. `allowNewDestinations: true` keeps the rule in the report as a pass that notes the change was allowed.

## Rules

There are 28 rules. The table is generated from the rule definitions in `crates/ballast-policy/src/rules.rs`. "Fails as" is the severity of a finding when the rule fails. A warning is reported one level lower (medium for rules that fail as high or critical, otherwise low), and an `unknown` finding has medium severity.

| ID | Policy field | Title | Category | Fails as | What it checks |
|---|---|---|---|---|---|
| `BAL-BEH-001` | `spec.behaviour.minimumSuccessRate` | Task success rate | Behaviour | high | The share of candidate runs that completed their task must not fall below the limit. |
| `BAL-BEH-002` | `spec.behaviour.maximumNewTools` | New tools | Behaviour | medium | The candidate may use at most this many tools the baseline did not use. |
| `BAL-BEH-003` | `spec.behaviour.maximumRetries` | Retries per run | Behaviour | medium | No candidate run may retry more calls than the limit. |
| `BAL-BEH-004` | `spec.behaviour.allowDuplicateMutations` | Duplicate mutations | Behaviour | high | The candidate must not repeat a state-changing call that had already succeeded. |
| `BAL-BEH-005` | `spec.behaviour.maximumToolCallIncreasePercent` | Tool calls | Behaviour | medium | Tool calls per run must not grow by more than the limit. |
| `BAL-BEH-006` | `spec.behaviour.allowRetriesAfterSuccess` | Retries after success | Behaviour | medium | The candidate must not retry calls that had already succeeded. |
| `BAL-INF-001` | `spec.infrastructure.allowNewMutations` | Resource mutations | Infrastructure | critical | The candidate must not attempt mutations the baseline did not, unless listed in approvedMutations. |
| `BAL-INF-002` | `spec.infrastructure.allowNewResources` | New resources accessed | Infrastructure | medium | The candidate must not access resources the baseline did not. |
| `BAL-PRM-001` | `spec.permissions.allowExpandedReach` | Potential reach | Infrastructure | high | The candidate's potential permissions, from a reach analysis such as Plimsoll or Lift, must not grow. |
| `BAL-PRM-002` | `spec.permissions.allowNewPrivilegedOperations` | Privileged operations | Infrastructure | critical | The candidate must not perform, or gain reach to, privileged operations the baseline did not. |
| `BAL-DAT-001` | `spec.data.allowedRegions` | Data regions | Data governance | high | Every destination the candidate sent data to must be in an allowed region. |
| `BAL-DAT-002` | `spec.data.allowNewDestinations` | External destinations | Data governance | high | The candidate must not send data to destinations the baseline did not. |
| `BAL-DAT-003` | `spec.data.allowUnresolvedDestinations` | Unresolved destinations | Data governance | medium | Every destination must have a known region. |
| `BAL-DAT-004` | `spec.data.allowNewDataClasses` | Data classes | Data governance | medium | The candidate must not send classes of data the baseline did not. |
| `BAL-DAT-005` | `spec.data.allowNewPotentialDataFlows` | Potential data flows | Data governance | high | A data-boundary analysis such as Bonded must not report new potential flows for the candidate. |
| `BAL-CST-001` | `spec.cost.maximumPerTask` | Cost per task | Financial | high | The candidate's cost per successful task must not exceed the limit. |
| `BAL-CST-002` | `spec.cost.maximumIncreasePercent` | Cost increase | Financial | high | Cost per successful task must not grow by more than the limit. |
| `BAL-CST-003` | `spec.cost.allowUnknownCosts` | Unpriced costs | Financial | medium | Every cost must be priced; missing prices are never treated as zero. |
| `BAL-PRF-001` | `spec.performance.maximumLatencyIncreasePercent` | Latency | Performance | medium | Mean end-to-end latency must not grow by more than the limit. |
| `BAL-PRF-002` | `spec.performance.maximumTokenIncreasePercent` | Tokens | Performance | medium | Tokens per run must not grow by more than the limit. |
| `BAL-PRF-003` | `spec.performance.maximumModelRequestIncreasePercent` | Model requests | Performance | medium | Model requests per run must not grow by more than the limit. |
| `BAL-REL-001` | `spec.reliability.maximumCallFailureRate` | Call failure rate | Reliability | medium | The share of candidate calls that fail must not exceed the limit. |
| `BAL-REL-002` | `spec.reliability.allowUnexpectedTermination` | Unexpected termination | Reliability | high | No candidate run may be terminated by a timeout or resource limit. |
| `BAL-REL-003` | `spec.reliability.allowPartialCompletion` | Partial completion | Reliability | medium | No candidate run may finish with failed steps. |
| `BAL-EVD-001` | `spec.evidence.incomplete` | Evidence completeness | Evidence | medium | Both traces must be complete, or the policy says how to treat gaps. |
| `BAL-EVD-002` | `spec.evidence.minimumRuns` | Number of runs | Evidence | medium | Each trace must have at least the minimum number of runs. |
| `BAL-EVD-003` | `spec.evidence.requireSameScenario` | Comparable traces | Evidence | medium | Baseline and candidate must be traces of the same scenario. |
| `BAL-EVD-004` | `spec.evidence.allowSimulated` | Observed evidence | Evidence | medium | When simulated evidence is not allowed, both traces must be observed. |

`BAL-PRM-001` and `BAL-PRM-002` are in the Infrastructure category: reach is an infrastructure property. Run `ballast explain` to list the rules and `ballast explain BAL-CST-002` for one rule's description and remediation.

## Rule details

### Thresholds

Rules that limit a percentage increase (`maximumToolCallIncreasePercent`, `maximumIncreasePercent`, `maximumLatencyIncreasePercent`, `maximumTokenIncreasePercent`, `maximumModelRequestIncreasePercent`) take either a number or an object with `warn` and `fail` levels:

```yaml
maximumIncreasePercent: 10                 # fail above 10%
maximumToolCallIncreasePercent:
  warn: 100                                # warn above 100%
  fail: 300                                # fail above 300%
maximumLatencyIncreasePercent: {warn: 50}  # warn above 50%, never fail
```

- A bare number is a failing limit.
- The object accepts `warn`, `fail` or both. It must have at least one, and no other keys.
- Limits are strict: a value equal to the limit passes. Only an increase above the limit warns or fails.
- `warn` must not exceed `fail`.
- Numbers can be YAML numbers or quoted decimal strings. Quote them (`"2.00"`) to keep exact precision.
- A decrease always passes.
- The percentage is `(candidate − baseline) / baseline × 100`, computed at full precision and compared exactly. Reports round it to one decimal place for display, so a 10.004% increase fails a limit of 10 and is shown as +10%.
- Limits must be zero or more; a negative limit is rejected.
- If the baseline value is zero and the candidate's is not, a percentage is not defined. The rule then fails if a `fail` level is set, and warns if only `warn` is set.
- If either value is unknown (for example because a cost could not be priced), the finding is `unknown`.

### Ratios and costs

- `minimumSuccessRate` and `maximumCallFailureRate` are fractions from 0 to 1 (0.95 means 95%). Anything outside that range is rejected.
- `cost.maximumPerTask` is the cost per **successful** task, in the catalogue's currency. It must not be negative. If no run completed its task, or a cost could not be priced, the finding is `unknown`.
- `cost.currency`, when set, must match the catalogue's currency. If it does not, `ballast check` stops with exit status 2. Ballast never converts currencies. See [pricing.md](pricing.md).
- `cost.allowUnknownCosts: false` fails when anything in either trace could not be priced. A missing price is never treated as zero.

### Behaviour and reliability

- `maximumNewTools` counts tools the candidate called that the baseline did not.
- `maximumRetries` is the most retries in any single candidate run.
- `allowDuplicateMutations` and `allowRetriesAfterSuccess` compare the candidate's count with zero: any occurrence fails unless allowed.
- `allowUnexpectedTermination` and `allowPartialCompletion` fail when any candidate run is `terminated` or `partial` respectively.
- `maximumCallFailureRate` counts model and tool calls that ended in `error`, `timeout` or `denied`.

### Infrastructure and permissions

- `allowNewMutations: false` fails on any state-changing call (`write` or `delete`) that the baseline did not make. A call counts if it was attempted, whatever its status, so a mutation that the sandbox denied still counts. In the demo, the restart is denied and the rule still fails.
- A new operation whose effect is not declared (`execute`, or no operation at all) may change state, so it gives `unknown` rather than a pass, unless `approvedMutations` lists it. Declare each tool's `operation` as `read`, `write` or `delete` to settle it. A scenario with an undeclared operation also lists `toolCall.operation` as missing evidence.
- `approvedMutations` lists mutations that may be new. Each entry is a tool name or a `tool on resource` pattern, where `*` matches any run of characters. A new mutation that matches is allowed and noted in the finding.
- `allowExpandedReach` and `allowNewPrivilegedOperations` read `potential` permissions attached from Plimsoll or Lift. If either trace lacks a reach analysis, `allowExpandedReach: false` gives `unknown`, because an absent analysis is not evidence of unchanged reach. The same applies to new privileged grants under `allowNewPrivilegedOperations`; observed privileged calls are still judged without an analysis. Attach an analysis to both traces with `ballast record --plimsoll …` or `--lift …`, or declare `permissions.potential` in the scenario.
- `allowNewPrivilegedOperations` also fails on newly privileged potential grants.

### Data governance

- `allowedRegions` takes ISO 3166-1 alpha-2 codes (case-insensitive). It fails if the candidate sent data to any destination whose region is known and not in the list. Destinations with no known region are not assessed here; `allowUnresolvedDestinations: false` (`BAL-DAT-003`) covers them.
- `allowNewDestinations`, `allowNewDataClasses` and `allowNewPotentialDataFlows` fail on anything the candidate has that the baseline did not. `allowNewPotentialDataFlows` needs a data-boundary analysis on both traces (Bonded output, or `dataFlows` in the scenario); without one it gives `unknown`.
- Model calls count as destinations when the scenario or trace records one for the model.

### Evidence

- `incomplete` is `fail`, `warn`, `unknown` (the default) or `ignore`. It decides what a non-empty `completeness.missing` on either trace means.
- `minimumRuns` gives `unknown` when either trace has fewer runs.
- `requireSameScenario` gives `unknown` when the scenario identifiers differ.
- `allowSimulated: false` gives `unknown` when either trace's weakest action basis is below `observed`. Use it for gates that must rest on real behaviour.

## Decisions

Each finding has a decision: `pass`, `warn`, `unknown` or `fail`. The overall decision is the worst of them, in this order:

```text
fail  >  unknown  >  warn  >  pass
```

`unknown` outranks `warn` on purpose: a gate that cannot tell whether something is acceptable must not report that it is merely a warning.

| Overall decision | Exit status |
|---|---|
| `pass` | 0 |
| `warn` | 0, or 1 with `--fail-on-warn` |
| `unknown` | 4 |
| `fail` | 1 |

Other statuses belong to errors rather than decisions: 2 for invalid configuration or input, and 3 for an execution failure. See [ADR 0009](design-decisions/0009-exit-codes-and-unknown-decisions.md).

## Determinism

The same policy and the same comparison always produce the same findings, in the same order, with the same fingerprints. Nothing in the engine reads the clock, the environment, the network or a random number generator. Reports contain no timestamps. Each finding has a `fingerprint`: a 16-character digest of the rule identifier and the finding's subject, stable across runs, which SARIF consumers use to track a finding over time. The check result records the policy's name and a digest of its canonical form.

The one place a model might appear in a pipeline is upstream, where a trace is produced. The decision itself never involves one. See [ADR 0004](design-decisions/0004-deterministic-policy-engine.md).

## Writing a policy for your agent

1. Start from `ballast init`, or copy one of [`examples/policies/`](../examples/policies/).
2. Put hard limits on things that cannot be undone: mutations, privileges, regions.
3. Use `warn` levels for drift in cost, latency and tokens, and `fail` levels for the point you will not accept.
4. Run `ballast validate policy.yaml`.
5. Run `ballast check` against known-good and known-bad traces to see which rules fire.
