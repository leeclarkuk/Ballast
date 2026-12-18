# Ballast in CI

Ballast compares a baseline trace with a candidate trace under a policy and
decides whether the candidate may be deployed. Everything runs offline and
deterministically, so it fits any CI system. This page gets you from nothing to
a blocking check in a few minutes.

Working examples live in `examples/ci/`; ready-made policies live in
`examples/policies/`.

## Exit statuses

`ballast check` communicates its decision through its exit status. Every CI
integration should treat anything other than 0 as "do not deploy".

| Status | Meaning                | What to do                                                        |
| ------ | ---------------------- | ----------------------------------------------------------------- |
| 0      | Passed                 | Deploy.                                                           |
| 1      | Policy violation       | Block. Read the report; fix the agent or change the policy.       |
| 2      | Invalid configuration  | Block. A policy, scenario or flag is wrong. Run `ballast validate`.|
| 3      | Execution failure      | Block. Ballast could not read, record or write something. Do not retry blindly. |
| 4      | Insufficient evidence  | A person decides. Record more runs or use observed traces.        |

Warnings (decision `warn`) exit 0 unless you pass `--fail-on-warn`, which
makes them exit 1.

## Output formats

Choose one main format with `--format` (`terminal`, `json`, `markdown`,
`sarif`, `junit`, `html`) and write any number of extra reports in the same
run with `--report FORMAT=PATH`:

```sh
ballast check --baseline baseline.json --candidate candidate.json --policy ballast.yaml \
  --report markdown=report.md \
  --report sarif=ballast.sarif \
  --report junit=junit.xml \
  --report html=report.html
```

| Format     | Use it for                                                              |
| ---------- | ----------------------------------------------------------------------- |
| `terminal` | The build log.                                                          |
| `markdown` | The GitHub job summary, pull request comments, GitLab notes.            |
| `sarif`    | GitHub code scanning: findings appear as alerts on the pull request.    |
| `junit`    | GitLab, Jenkins, Buildkite and CircleCI test tabs.                      |
| `html`     | A self-contained report to attach as a build artefact; works offline.   |
| `json`     | Scripts, dashboards, `ballast explain`.                                 |

Reports are written even when the check fails, which is when you need them.

## GitHub Actions

The repository ships a composite action, `action.yml`. A complete workflow,
including recording the traces, is in `examples/ci/github-actions.yml`. The
core of it is:

```yaml
permissions:
  contents: read
  security-events: write   # only for the SARIF upload below

steps:
  - uses: actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4.4.0
  - uses: leeclarkuk/Ballast@22e021ebf663306f9d5a52ab77db1c8f2fc05c7a # v0.1.0
    with:
      baseline: traces/baseline.json
      candidate: traces/candidate.json
      policy: ballast.yaml
  - uses: github/codeql-action/upload-sarif@107d1bed955603d0450c957e04541fd3660ec063 # v3.39.7
    if: always()
    with:
      sarif_file: ballast.sarif
```

### Inputs

| Input              | Default        | Meaning                                              |
| ------------------ | -------------- | ---------------------------------------------------- |
| `baseline`         | required       | Baseline trace.                                      |
| `candidate`        | required       | Candidate trace.                                     |
| `policy`           | `ballast.yaml` | Regression policy.                                   |
| `pricing`          | none           | Pricing catalogue. Omit for the built-in synthetic prices. |
| `fail-on-warn`     | `false`        | Fail the job on warnings too.                        |
| `sarif`            | `true`         | Write `ballast.sarif`.                               |
| `markdown-summary` | `true`         | Append the Markdown report to the job summary.       |
| `html-report`      | none           | Path to write a standalone HTML report to.           |
| `cache`            | `true`         | Cache the built binary (see below).                  |

### Outputs

| Output          | Meaning                                                       |
| --------------- | ------------------------------------------------------------- |
| `decision`      | `pass`, `warn`, `fail`, `unknown`, or `error` if no result was written. |
| `exit-code`     | Ballast's exit status (table above).                          |
| `sarif-path`    | `ballast.sarif`, when written.                                |
| `markdown-path` | `ballast-report.md`, when written. Useful for PR comments.    |
| `json-path`     | `ballast-result.json`.                                        |

The action writes all reports first, sets the outputs, and only then fails the
job with Ballast's exit status. Steps that consume the reports must use
`if: always()`, or they will be skipped exactly when the check fails.

### Uploading SARIF

Uploading to code scanning needs `security-events: write`, which this action
deliberately does not request for you. Add the permission to the job and use
`github/codeql-action/upload-sarif` as shown above. Code scanning is free on
public repositories; private repositories need GitHub Advanced Security.
Pull requests from forks receive a read-only token, so skip the upload for
them (see the guard in the example).

### Sticky pull request comment (optional)

`examples/ci/github-actions.yml` posts `ballast-report.md` with
`marocchino/sticky-pull-request-comment`. It needs `pull-requests: write`, so
it is optional and skipped for forks. The job summary already shows the same
Markdown without any extra permission.

### Installing ballast

The action looks for `ballast` on `PATH` first. If there is none, it builds
one from its own source with `cargo install --locked --path
"$action_path/crates/ballast-cli"`, so the version that checks your agent is
exactly the version of the action you pinned. This needs a Rust toolchain of
1.88 or newer; GitHub-hosted runners provide one. On self-hosted runners, add
`dtolnay/rust-toolchain@stable` first.

## GitLab CI

`examples/ci/gitlab-ci.yml` builds ballast, records both traces, runs the
check, and has a `deploy` job that `needs` the check. The relevant parts:

```yaml
ballast-check:
  script:
    - ballast check --baseline b.json --candidate c.json --policy ballast.yaml
        --color never --report junit=junit.xml --report markdown=report.md --report html=report.html
  artifacts:
    when: always
    paths: [report.md, report.html]
    reports:
      junit: junit.xml

deploy:
  needs: [ballast-check]
```

The JUnit report appears in the merge request's Tests tab; Markdown and HTML
are downloadable artefacts. `when: always` keeps them when the job fails.

## Any other CI system

`examples/ci/generic.sh` is a POSIX `sh` script for Jenkins, Buildkite,
CircleCI, TeamCity or a laptop. It records both traces, compares them, runs the
check, writes Markdown, HTML, SARIF and JUnit, prints a plain-English message
for each exit status, and exits with Ballast's status. Configure it with
environment variables such as `POLICY`, `BASELINE_SCENARIO`,
`CANDIDATE_SCENARIO` and `OUT_DIR`; its header lists them all.

From a checkout of this repository it runs on the example agent as it is:

```sh
OUT_DIR=ballast-out sh examples/ci/generic.sh
```

In your own project, created with `ballast init`, point it at your files:

```sh
POLICY=ballast.yaml BASELINE_SCENARIO=scenarios/baseline.yaml \
CANDIDATE_SCENARIO=scenarios/candidate.yaml OUT_DIR=ballast-out \
sh path/to/generic.sh
```

Then publish `ballast-out/junit.xml` with your system's JUnit plugin and keep
`ballast-out/report.html` as an artefact.

### Deployment gate

`examples/ci/deployment-gate.sh BASELINE CANDIDATE [POLICY]` is the last step
before a deploy. It exits 0 to proceed and 1 to stop, and never retries: a
failed check is a decision, not a flaky test. Statuses 1, 2 and 3 always block.
Status 4 (insufficient evidence) is yours to choose:

```sh
BALLAST_UNKNOWN=block sh examples/ci/deployment-gate.sh b.json c.json   # default: a person must review
BALLAST_UNKNOWN=allow sh examples/ci/deployment-gate.sh b.json c.json   # proceed, with a loud warning
```

## Choosing a policy

Start with one from `examples/policies/` and edit it. Each file explains its
choices and what it does to the demo traces.

| Policy                    | Use when                                                          |
| ------------------------- | ----------------------------------------------------------------- |
| `balanced.yaml`           | You want a sensible default: block the irreversible, warn on drift. |
| `strict.yaml`             | The agent touches production, money or personal data.             |
| `cost-only.yaml`          | You want a spending guard and nothing else.                       |
| `data-residency-eu.yaml`  | Data must stay in an approved list of regions.                    |
| `observed-evidence.yaml`  | A release gate must rest on observed behaviour, over at least 20 runs. |

Check any policy with `ballast validate path/to/policy.yaml`. Add this line to
the top of a policy for completion and inline errors in editors that support
the YAML language server (adjust the relative path):

```yaml
# yaml-language-server: $schema=../../schemas/policy.schema.json
```

## Caching

- **The ballast binary.** The GitHub Action caches its build with
  `actions/cache`, keyed on the runner OS, architecture and the ref of the
  action you use, so a new release of the action rebuilds once and then hits
  the cache. Set `cache: "false"` when using the action from a local path
  (`uses: ./`), where there is no ref to key on.
- **Cargo dependencies.** For your own Rust builds, `Swatinem/rust-cache`
  (GitHub) or a `cache:` block over `.cargo` and `target` (GitLab) removes most
  of the compile time.
- **Skipping the build entirely.** Install a release binary (from the [releases page](https://github.com/leeclarkuk/Ballast/releases)) with a pinned
  checksum onto `PATH`; the action then uses it.

Ballast never uses the network. `--offline` records that intent in your
pipeline definition.

## Security notes

- **Pass inputs through environment variables, never by interpolating into a
  script.** Writing `run: ballast check --policy ${{ inputs.policy }}` lets a
  crafted input run arbitrary commands. The action passes every input via
  `env:` and expands it as a quoted shell variable, and uses the
  `--option=value` form so a value beginning with a dash cannot become a flag.
  Do the same in your workflows for anything from branch names, pull request
  titles or other attacker-influenced context.
- **Least privilege.** Set `permissions: contents: read` at the top of
  workflows and grant `security-events: write` or `pull-requests: write` only
  to the job that needs it. The action itself needs neither.
- **Pin third-party actions to full commit SHAs**, not tags, and keep them
  current with Dependabot or Renovate. Tags can be moved; SHAs cannot. The
  workflows and examples in this repository pin every action this way, with
  the version in a comment.
- **Pull requests from forks** receive a read-only token and no secrets. Skip
  the SARIF upload and the PR comment for them, as the example does. Do not use
  `pull_request_target` to work around this while checking out untrusted code.
- **Traces are evidence, not code.** Ballast only reads them; but treat them
  like other build inputs and do not take baselines from an untrusted source.
- **Simulated traces are labelled as such.** The decision rests on the
  recorded or scripted behaviour. For gates that must rest on real behaviour,
  import telemetry and use a policy with `evidence.allowSimulated: false`
  (`examples/policies/observed-evidence.yaml`).

## Ballast's own pull requests

This repository gates its own pull requests with
[`.github/workflows/pull-request.yml`](../.github/workflows/pull-request.yml):
it records the example agent's baseline and corrected candidate, runs the
action on them, posts the Markdown report as a sticky pull-request comment,
uploads SARIF to code scanning and keeps the HTML report as an artefact. It is
a working example of everything above in a real pull request.

## How the examples are verified

- **GitHub Actions:** the action runs in this repository's CI self-test, and was exercised in a real pull request, passing and failing, with the sticky comment, SARIF upload and HTML artefact.
- **GitLab CI:** the job scripts in [`examples/ci/gitlab-ci.yml`](../examples/ci/gitlab-ci.yml) were run in order in a fresh `ballast init` project. The check exits 1 on the regressed starter candidate and writes every declared artefact, including the JUnit report. GitLab's own handling of `needs` and `artifacts:reports` has not been exercised, because the example has not run on GitLab.
- **Generic and gate scripts:** run locally against the demo traces, passing and failing.
