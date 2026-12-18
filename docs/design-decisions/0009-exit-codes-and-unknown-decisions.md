# ADR 0009: Exit codes and unknown decisions

Status: Accepted
Date: 2026-12-18

## Context

In a pipeline, the exit status is the interface. A gate must let pipelines tell apart: the candidate is fine, the candidate is not fine, Ballast was misconfigured, Ballast broke, and Ballast could not tell. Collapsing these into "non-zero" makes a broken gate look like a failing candidate, and teaches people to ignore it, or to retry until it goes green.

The last case is the subtle one. Evidence can be missing: a cost cannot be priced, a trace lacks destinations, there are too few runs. Treating that as a pass hides risk. Treating it as a failure blames the candidate for a problem with the evidence.

## Decision

Ballast uses five exit statuses, and they are a stable public interface:

| Code | Name | Meaning |
|---|---|---|
| 0 | Passed | Every policy passed. Warnings are allowed unless `--fail-on-warn` is given |
| 1 | Policy violation | At least one policy failed, or the decision was `warn` with `--fail-on-warn` |
| 2 | Invalid configuration | An input could not be read or parsed, failed validation, or exceeded a limit. Usage errors from the command line are also 2 |
| 3 | Execution failure | Ballast could not complete its work or write its output. `ballast replay --expect-identical` also returns 3 when the replay diverges |
| 4 | Insufficient evidence | The evidence cannot support a decision: the overall decision is `unknown` |

Policy decisions have four values, ordered `pass < warn < unknown < fail`, and the overall decision is the maximum. A single `fail` makes the check fail. If none fails but some are `unknown`, the check is `unknown` and exits 4, even if there are also warnings. `unknown` outranks `warn` because a gate that cannot tell whether something is acceptable must not report that it is merely worth a look.

Three further choices follow:

- The evidence rules always run, with safe defaults, and the default for incomplete evidence is `unknown`. A policy may say `fail`, `warn` or `ignore` instead, and the decision is then the author's explicit choice.
- Warnings do not block by default. `--fail-on-warn` makes them exit 1.
- `ballast demo` exits 0 whatever the decisions, because it is a demonstration and its job is to show a block, not to be one. `ballast check` is the command that gates.

## Consequences

- A pipeline can handle each case: block on 1, alert the maintainers on 2 and 3, and route 4 to whoever can supply evidence.
- Users who want only pass and fail can treat 4 as a failure. We do not treat it as a pass, because that decision should be theirs.
- A new user's first import from plain OpenTelemetry spans will probably exit 4. That is accurate, and the report says what is missing.
- Four decisions are harder to explain than two. The documentation spends time on it.
- Exit codes cannot be changed without breaking pipelines. Adding a new meaning means a new number, and the existing ones keep theirs.
