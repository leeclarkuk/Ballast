# Pricing and cost

Ballast estimates what each trace would cost, so a policy can limit the cost of a candidate and its increase over the baseline. The estimate is a calculation from quantities in the trace and prices in a catalogue. It is not a bill.

## Principles

- **Decimal arithmetic.** Money is never a floating-point number. Amounts are `Decimal` values (a 96-bit integer with a decimal scale), written as strings in JSON and YAML. Nothing is rounded during calculation. See [ADR 0002](design-decisions/0002-decimal-money-no-floating-point.md).
- **A missing price is never zero.** An item without a price is reported as unpriced, the report's total is left empty, and rules that depend on the total return `unknown` or fail, as the policy says.
- **No currency conversion.** Every price in a catalogue is in one currency. A measured cost in a different currency is reported as unpriced, not converted. If a policy's `spec.cost.currency` differs from the catalogue's, `ballast check` stops with an error (exit status 2).
- **The built-in prices are synthetic.** They are invented for the offline demo and are not any provider's prices. Do not budget with them.
- **Provenance.** Each cost line says which catalogue entry priced it (`priceRef`) and how the amount was calculated (`method`). The report names the catalogue, its version, and a digest of its content.

## The catalogue format

A catalogue is a YAML document with `kind: PricingCatalogue`. The schema is [`schemas/pricing.schema.json`](../schemas/pricing.schema.json). The built-in catalogue is `crates/ballast-cost/data/synthetic.yaml`, and `ballast init` writes a copy as `pricing.yaml`. A second example in USD is in `fixtures/pricing/example-usd.yaml`.

```yaml
apiVersion: ballast.dev/v1alpha1
kind: PricingCatalogue
metadata:
  name: synthetic
  version: "2026-12"
  source: "Synthetic prices for offline demonstration. These are not any provider's real prices."
  synthetic: true
  effectiveDate: "2026-12-01"
currency: GBP
models:
  - provider: synthetic
    model: synthetic-large
    inputPerMillion: "2.40"
    outputPerMillion: "12.00"
    cachedInputPerMillion: "0.24"
embeddings:
  - provider: synthetic
    model: synthetic-embed
    perMillion: "0.10"
tools:
  - name: get_service_health
    perCall: "0.0010"
  - name: "*"            # an explicit default; it applies only because it is listed
    perCall: "0.0020"
compute:
  perVcpuSecond: "0.000012"
databaseQueries:
  perQuery: "0.000004"
storageOperations:
  perThousandRequests: "0.0004"
networkTransfer:
  perGigabyte: "0.07"
```

| Field | Meaning |
|---|---|
| `metadata.name`, `metadata.version` | Required and not empty. They appear in every cost report |
| `metadata.source` | Where the prices came from |
| `metadata.synthetic` | `true` if the prices are invented. Reports then carry a caveat saying so |
| `metadata.effectiveDate` | Optional |
| `currency` | A three-letter upper-case ISO 4217 code. Every price is in this currency |
| `models[]` | `provider`, `model`, `inputPerMillion`, `outputPerMillion`, and optionally `cachedInputPerMillion`. Prices are per million tokens |
| `embeddings[]` | `provider`, `model`, `perMillion` (per million tokens) |
| `tools[]` | `name` and `perCall`. A tool named `*` is an explicit default for tools not listed |
| `compute` | `perVcpuSecond` |
| `databaseQueries` | `perQuery` |
| `storageOperations` | `perThousandRequests` |
| `networkTransfer` | `perGigabyte` |

Every section except `currency` and `metadata` is optional. Prices must not be negative, and a model, embedding or tool may appear only once. Quote prices (`"2.40"`) so YAML does not turn them into floating-point numbers first.

Pass a catalogue with `--pricing`:

```sh
ballast check --baseline baseline.json --candidate candidate.json --policy ballast.yaml --pricing my-prices.yaml
```

When `--pricing` is omitted, Ballast uses the built-in synthetic catalogue and prints a note on standard error. If the embedded catalogue ever failed to parse, Ballast would fall back to an empty catalogue that prices nothing. Every item would then be reported as unpriced: wrong prices are never invented.

## Units and price sizes

A price applies to a quantity in a unit. The *price unit size* says how many units one price buys.

| Component | Quantity | Price field | Price unit size |
|---|---|---|---|
| Input tokens | tokens | `inputPerMillion` | 1,000,000 |
| Output tokens | tokens | `outputPerMillion` | 1,000,000 |
| Cached input tokens | tokens | `cachedInputPerMillion` | 1,000,000 |
| Embeddings | tokens | `perMillion` | 1,000,000 |
| Tool invocations | calls | `perCall` | 1 |
| Compute | vCPU-seconds | `perVcpuSecond` | 1 |
| Database queries | queries | `perQuery` | 1 |
| Storage operations | requests | `perThousandRequests` | 1,000 |
| Network transfer | GB | `perGigabyte` | 1 |

The amount of a line is `quantity ÷ price unit size × unit price`. In the demo, 5,372,050 candidate input tokens are `5,372,050 tokens ÷ 1,000,000 × £2.40 = £12.89292`. Each line records `quantity`, `unitPrice`, `priceUnitSize`, `amount`, `priceRef` and `method`, so a figure can be checked by hand.

Effects must be recorded in the unit their price uses. A compute effect recorded in seconds rather than vCPU-seconds is reported as unpriced, with the reason, instead of being guessed at.

## What gets priced

- Every model call, whatever its status. Failed, timed-out and denied calls are assumed to be billed. This is the conservative assumption and it may overstate cost for providers that do not bill failures.
- Every tool call, at its `perCall` price, or at the `*` entry if the tool is not listed. Without a `*` entry, an unlisted tool is unpriced.
- Every effect on a tool call, whatever the call's status.
- Embedding effects use the catalogue's only embedding entry, or, if there are several, the entry named by the effect's `description` (either `model` or `provider/model`). Otherwise they are unpriced.
- Cached input tokens need `cachedInputPerMillion`. They are never priced at the input rate by default; without that price they are unpriced.
- Measured costs from a trace's `measuredCosts` are used as given, if their currency equals the catalogue's.
- Zero quantities produce no line.

Lines are aggregated across runs by component, item, retry flag, basis and unit, and sorted by that key, so the output is deterministic. A line is flagged as a retry when its event's `attempt` is above 1, and the report totals the cost of retries separately.

## Unpriced items

When anything cannot be priced:

- The line has no `unitPrice` or `amount`, and its `method` begins `unpriced:` and says why.
- The item is added to the report's `unpriced` list.
- `knownTotal` still sums every priced line, but `total` is left empty. The evidence on cost findings shows the known part as "at least" that amount.
- `BAL-CST-001` and `BAL-CST-002` give `unknown` when the figure they need is missing.
- `BAL-CST-003` (`allowUnknownCosts: false`) fails.

An unknown cost therefore never passes quietly. Either add the missing price, or set `allowUnknownCosts: true` and accept partial totals.

## Measured, estimated and simulated

A cost line's `basis` is the basis of its **quantity**:

| Basis | Where the quantity comes from |
|---|---|
| `simulated` | The simulator or replay engine. The quantities were written in a scenario or reproduced from a recording |
| `observed` | Token counts in imported OpenTelemetry spans |
| `confirmed` | A cost reported by the system that incurred it (`measuredCosts`) |

The amount itself is always a calculation, so the evidence a cost finding cites is labelled `estimated`. It is labelled `confirmed` only if every line comes from measured costs. A cost finding is never stronger than its weakest input. In the demo the figures are simulated quantities multiplied by synthetic prices: they show how the arithmetic and the policy behave, not what the agent would cost.

## Cost per task

- `perRun` is the total cost divided by the number of runs.
- `perSuccessfulTask` is the total cost of **all** runs divided by the number of runs whose task completed. Failed runs still cost money, and their cost is counted. It is empty if no run completed its task.
- Both are rounded to ten decimal places. Nothing else is rounded in calculation.

Policies limit cost per successful task (`maximumPerTask`, `maximumIncreasePercent`).

## Display rounding

Rounding happens only when an amount is formatted for display. Stored amounts keep full precision.

- Amounts show two decimal places: `£3.30`. Ties round away from zero.
- If a non-zero amount would show as zero at two places, four places are used, so a small cost never displays as nothing: `$0.0005`.
- Percentages show one decimal place, with trailing zeros dropped: `1800%`, `653.7%`.
- Symbols are known for GBP (`£`), USD (`$`), EUR (`€`) and JPY (`¥`). Other currencies show their code, such as `CHF 1.00`.

For example, the demo's unrounded figures are £0.17380750 and £3.30234222 per successful task, shown as £0.17 and £3.30. The increase is computed from the unrounded values.

## Keeping prices honest

- Copy the catalogue, set `synthetic: false`, give it your own `name` and `version`, and fill in prices from your contract.
- Change `version` whenever prices change. Reports record the version and a content digest, so an old result stays traceable to the prices that produced it.
- Prices in a trace are not stored: the same trace priced with a new catalogue gives a new estimate. Keep your catalogues in version control.
