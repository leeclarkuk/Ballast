#!/bin/sh
# Ballast in any CI system: Jenkins, Buildkite, CircleCI, TeamCity, a laptop.
#
# It records a baseline and a candidate from scenarios, shows what changed,
# checks them against a policy, writes every report format, and turns
# Ballast's exit status into a clear message. The script exits with the same
# status as `ballast check`, so the CI job fails exactly when it should.
#
# Configure it with environment variables (all optional):
#
#   BALLAST_BIN         ballast executable                     (default: ballast)
#   BASELINE_SCENARIO   scenario for the baseline agent        (default: the incident demo)
#   CANDIDATE_SCENARIO  scenario for the candidate agent       (default: the incident demo)
#   BASELINE_TRACE      use an existing trace instead of recording one
#   CANDIDATE_TRACE     likewise for the candidate
#   POLICY              regression policy                      (default: ballast.yaml)
#   PRICING             pricing catalogue                      (default: built-in synthetic prices)
#   OUT_DIR             where traces and reports are written   (default: ballast-out)
#   FAIL_ON_WARN        set to 1 to fail on warnings too
#
# Exit statuses: 0 passed, 1 policy violation, 2 invalid configuration,
# 3 execution failure, 4 insufficient evidence.

set -eu

BALLAST_BIN=${BALLAST_BIN:-ballast}
BASELINE_SCENARIO=${BASELINE_SCENARIO:-examples/incident-investigation/baseline.yaml}
CANDIDATE_SCENARIO=${CANDIDATE_SCENARIO:-examples/incident-investigation/candidate.yaml}
POLICY=${POLICY:-examples/incident-investigation/ballast.yaml}
PRICING=${PRICING:-}
OUT_DIR=${OUT_DIR:-ballast-out}
FAIL_ON_WARN=${FAIL_ON_WARN:-0}

if ! command -v "$BALLAST_BIN" >/dev/null 2>&1; then
  echo "ballast: executable '$BALLAST_BIN' not found. From a checkout, install it with:" >&2
  echo "  cargo install --locked --path crates/ballast-cli" >&2
  exit 3
fi

mkdir -p "$OUT_DIR"

# 1. Evidence: record each trace unless one was supplied.
BASELINE=${BASELINE_TRACE:-}
if [ -z "$BASELINE" ]; then
  BASELINE="$OUT_DIR/baseline.json"
  "$BALLAST_BIN" record --scenario "$BASELINE_SCENARIO" --output "$BASELINE" --quiet
fi
CANDIDATE=${CANDIDATE_TRACE:-}
if [ -z "$CANDIDATE" ]; then
  CANDIDATE="$OUT_DIR/candidate.json"
  "$BALLAST_BIN" record --scenario "$CANDIDATE_SCENARIO" --output "$CANDIDATE" --quiet
fi

# 2. What changed, for the build log. Informational: it never fails the build.
"$BALLAST_BIN" compare "$BASELINE" "$CANDIDATE" --color never || true

# 3. The decision. Build the argument list with `set --` so that paths with
#    spaces survive without needing arrays (which POSIX sh does not have).
set -- check \
  --baseline "$BASELINE" \
  --candidate "$CANDIDATE" \
  --policy "$POLICY" \
  --color never \
  --report "markdown=$OUT_DIR/report.md" \
  --report "html=$OUT_DIR/report.html" \
  --report "sarif=$OUT_DIR/ballast.sarif" \
  --report "junit=$OUT_DIR/junit.xml"
if [ -n "$PRICING" ]; then
  set -- "$@" --pricing "$PRICING"
fi
if [ "$FAIL_ON_WARN" = 1 ]; then
  set -- "$@" --fail-on-warn
fi

# `set -e` would stop the script on a non-zero status, before the reports are
# announced, so capture the status explicitly.
status=0
"$BALLAST_BIN" "$@" || status=$?

# 4. Say what happened.
echo
case "$status" in
  0|1|4) echo "Reports written to $OUT_DIR/: report.md report.html ballast.sarif junit.xml" ;;
esac
case "$status" in
  0) echo "Ballast: PASSED. The candidate is within policy." ;;
  1) echo "Ballast: BLOCKED. The candidate violates the policy; see $OUT_DIR/report.md." ;;
  2) echo "Ballast: INVALID CONFIGURATION. Check the policy, scenarios and flags." ;;
  3) echo "Ballast: EXECUTION FAILURE. Ballast could not read, record or write something." ;;
  4) echo "Ballast: INSUFFICIENT EVIDENCE. Record more runs or observed traces, then retry." ;;
  *) echo "Ballast: unexpected exit status $status." ;;
esac

exit "$status"
