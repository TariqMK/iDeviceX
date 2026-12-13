#!/usr/bin/env bash
# Decides whether a failed Release run failed only because GitHub found no runner for a job,
# and if so re-runs its failed jobs. Used by .github/workflows/retry-release.yml.
# Inputs (environment): REPO (owner/name), RUN (run ID), ATTEMPT (attempt number),
# DRY_RUN ("true" prints the decision without re-running). Needs the gh CLI and GH_TOKEN.
set -euo pipefail

NO_RUNNER="not acquired by Runner"

# Failed or cancelled jobs of this attempt: "id conclusion name".
jobs=$(gh api --paginate "repos/$REPO/actions/runs/$RUN/attempts/$ATTEMPT/jobs" \
  --jq '.jobs[] | select(.conclusion == "failure" or .conclusion == "cancelled") | "\(.id) \(.conclusion) \(.name)"')

if [ -z "$jobs" ]; then
  echo "No failed jobs. Nothing to retry."
  exit 0
fi

no_runner=0
while read -r id conclusion name; do
  messages=$(gh api "repos/$REPO/check-runs/$id/annotations" --jq '.[].message' || true)
  if grep -q "$NO_RUNNER" <<<"$messages"; then
    echo "No runner: $name"
    no_runner=$((no_runner + 1))
  elif [ "$conclusion" = failure ]; then
    # A real failure (tests, build, self-test): a re-run would fail the same way.
    echo "Failed for another reason: $name. Not retrying."
    exit 0
  else
    # Cancelled for another reason, for example when the other builds stop after a failure.
    echo "Cancelled: $name"
  fi
done <<<"$jobs"

if [ "$no_runner" -eq 0 ]; then
  echo "No job was missing a runner. Not retrying."
  exit 0
fi

if [ "${DRY_RUN:-false}" = true ]; then
  echo "Would re-run the failed jobs of run $RUN (attempt $ATTEMPT)."
  exit 0
fi
echo "Re-running the failed jobs of run $RUN (attempt $ATTEMPT)."
gh run rerun "$RUN" --failed --repo "$REPO"
