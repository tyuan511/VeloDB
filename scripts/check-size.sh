#!/usr/bin/env bash
# Fails when a built binary exceeds its size budget (in MiB), keeping the "tiny footprint"
# promise honest in CI. Budgets are raw release-binary sizes; see docs/ROADMAP.md §D2.
set -euo pipefail

if [[ $# -ne 2 ]]; then
  echo "Usage: $0 <binary> <budget-mib>" >&2
  exit 2
fi

binary=$1
budget_mib=$2

if [[ "$(uname)" == "Darwin" ]]; then
  size=$(stat -f%z "$binary")
else
  size=$(stat -c%s "$binary")
fi
size_mib=$((size / 1048576))
echo "$binary: ${size_mib} MiB (budget ${budget_mib} MiB)"

if ((size > budget_mib * 1048576)); then
  echo "::error::$(basename "$binary") is ${size_mib} MiB, over the ${budget_mib} MiB budget. See AGENTS.md › Size budget."
  exit 1
fi
