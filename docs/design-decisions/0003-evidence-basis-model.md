# ADR 0003: Evidence basis model

Status: Accepted
Date: 2026-12-18

## Context

A regression gate is only as trustworthy as its evidence, and the evidence comes in very different strengths. An imported trace of a real execution shows what happened. A simulated trace shows what a scenario author wrote. A permission analysis shows what an identity could do, not what it did. A cost is a quantity multiplied by a price, not a bill. A tool that reported all of these in one undifferentiated stream of "findings" would invite the worst mistake in this field: treating an inference as an observation, and a possibility as an event.

Ballast also has to decide what to do when it does not know. Many tools treat the absence of a problem as a pass.

## Decision

Every action, consequence, permission and flow in a trace carries a `Basis`:

| Basis | Meaning |
|---|---|
| `confirmed` | Measured by the system that incurred it |
| `observed` | Seen in a real execution |
| `simulated` | Produced by Ballast's simulator or replay engine |
| `estimated` | Calculated from other facts |
| `potential` | What an identity could do, per an analysis: an upper bound |
| `declared` | What the owner says it may do |
| `unknown` | Not known |

They are ordered by strength, in the order above. A finding reports the **weakest** basis among its evidence, so a conclusion is never labelled stronger than its weakest input. Each piece of evidence also records its provenance, including the limitations the producer documents, and those travel with the trace into the report.

We add a fourth policy decision, `unknown`, besides pass, warn and fail. It means the evidence cannot support a decision, for example because a cost could not be priced, a trace is missing evidence, or there are too few runs. It is reported distinctly and has its own exit status ([ADR 0009](0009-exit-codes-and-unknown-decisions.md)).

Importers never guess. A fact a source does not state is recorded as missing in the trace's `completeness`, not filled in. A replay of observed behaviour is labelled `simulated`, because it no longer is observed.

We considered a single numeric confidence score. It would suggest a precision that the evidence does not have, and it would hide which kind of evidence was missing.

## Consequences

- Reports can say, truthfully, "evidence: simulated (no real model or tool was called)". A reader sees at once how much weight a result bears.
- Policies can demand real evidence (`allowSimulated: false`).
- Imports from plain OpenTelemetry spans produce `unknown` decisions by default, because spans do not carry tool operations, privileges or regions. This is correct and sometimes annoying. The remedy is better instrumentation, or a policy that says what to do about gaps.
- Every type that carries a fact needs a `basis` field. That is more to write, and a reviewer must check that new code assigns the right one.
- The ordering of bases is a judgement. In particular `potential` ranks below `estimated` and above `declared`. It is documented and can be argued with.
