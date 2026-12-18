#!/bin/sh
# A deployment gate: run it as the step immediately before you deploy.
#
# Usage: deployment-gate.sh BASELINE_TRACE CANDIDATE_TRACE [POLICY]
#
# It exits 0 to let the deployment go ahead and 1 to stop it. It never
# retries: a failed check is a decision, not a flaky test.
#
#   exit 0 (passed)                 allow
#   exit 1 (policy violation)       block
#   exit 2 (invalid configuration)  block; fix the policy or the inputs
#   exit 3 (execution failure)      block; fix the pipeline, do not retry blindly
#   exit 4 (insufficient evidence)  depends on BALLAST_UNKNOWN
#
# BALLAST_UNKNOWN controls what happens when there is not enough evidence to
# decide, so a person has to look:
#   block  (default) stop the deployment until someone reviews it
#   allow            let it through, with a loud warning
#
# Other variables: BALLAST_BIN (default: ballast), BALLAST_PRICING (a pricing
# catalogue), BALLAST_REPORT_DIR (default: ballast-out).

set -eu

if [ "$#" -lt 2 ]; then
  echo "usage: $0 BASELINE_TRACE CANDIDATE_TRACE [POLICY]" >&2
  exit 64
fi

baseline=$1
candidate=$2
policy=${3:-ballast.yaml}
bin=${BALLAST_BIN:-ballast}
unknown=${BALLAST_UNKNOWN:-block}
report_dir=${BALLAST_REPORT_DIR:-ballast-out}

case "$unknown" in
  block|allow) ;;
  *) echo "gate: BALLAST_UNKNOWN must be 'block' or 'allow', not '$unknown'" >&2; exit 64 ;;
esac

mkdir -p "$report_dir"

set -- check --baseline "$baseline" --candidate "$candidate" --policy "$policy" \
  --color never --report "markdown=$report_dir/report.md"
if [ -n "${BALLAST_PRICING:-}" ]; then
  set -- "$@" --pricing "$BALLAST_PRICING"
fi

status=0
"$bin" "$@" || status=$?

case "$status" in
  0)
    echo "gate: ALLOW. Ballast passed."
    exit 0
    ;;
  1)
    echo "gate: BLOCK. The candidate violates the policy. See $report_dir/report.md." >&2
    exit 1
    ;;
  2)
    echo "gate: BLOCK. Ballast rejected its configuration (exit 2). Nothing was judged." >&2
    exit 1
    ;;
  3)
    echo "gate: BLOCK. Ballast could not run (exit 3). Not retrying; investigate the pipeline." >&2
    exit 1
    ;;
  4)
    if [ "$unknown" = allow ]; then
      echo "gate: ALLOW (BALLAST_UNKNOWN=allow). Evidence was insufficient (exit 4): a human should review $report_dir/report.md." >&2
      exit 0
    fi
    echo "gate: BLOCK. Evidence was insufficient (exit 4); needs human review. Set BALLAST_UNKNOWN=allow to let this through." >&2
    exit 1
    ;;
  *)
    echo "gate: BLOCK. Unexpected Ballast exit status $status." >&2
    exit 1
    ;;
esac
