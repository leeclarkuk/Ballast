# ADR 0004: Deterministic policy engine, no language model in the gate

Status: Accepted
Date: 2026-12-18

## Context

Ballast decides whether a candidate agent may be deployed. In a CI pipeline that decision blocks or releases a change, so it has to be explainable to the person blocked, reproducible when they re-run it, and impossible to argue the pipeline into.

One tempting design is to have a language model read the two traces and give a verdict, since agents are what is being judged. Several tools in the field use model judges for answer quality, and that is a reasonable use. The decision here is different in kind: it concerns cost limits, data regions and permitted mutations, which are not matters of opinion.

## Decision

The policy engine is a pure function. A policy is a YAML document of limits. Each rule compares decimal numbers or sets taken from the comparison with the policy's limits and returns pass, warn, fail or unknown, with evidence and a remediation. No model, network, clock, environment variable or random number is involved. The overall decision is the worst finding, in the order fail, unknown, warn, pass.

No language model decides pass or fail anywhere in Ballast. A model could be used upstream to produce a trace, but that trace then enters Ballast as evidence with a basis, and the decision about it remains arithmetic.

Policies reject unknown fields, so a misspelt rule is an error and never a silently disabled one. A rule that is not written is not evaluated, except the evidence rules, which run with safe defaults, so that a trace missing evidence is never quietly passed.

We considered a rule language (such as Rego or Cedar) and rejected it for now. The rules Ballast needs are few and fixed in shape, so a declarative YAML schema with typed fields, a JSON Schema for editors and clear errors is simpler and safer than a general language. A rule language remains possible later if users need rules we have not anticipated.

## Consequences

- A result can be reproduced exactly, in any environment, by anyone with the inputs.
- A finding can always say what was compared with what, and why it failed.
- Nobody can talk Ballast into a pass: there is nothing to prompt.
- Ballast cannot judge things that need judgement: whether an answer is good, whether a new tool is appropriate, whether a destination is acceptable. It can only report that they changed, and apply the limits a human wrote.
- Users who want custom rules must change the engine, because there is no rule language. Adding a rule is a code change with tests (see [CONTRIBUTING.md](../../CONTRIBUTING.md)).
- Rule identifiers (`BAL-CST-002` and the others) are a public interface. Reports, SARIF consumers, `ballast explain` and the documentation refer to them.
