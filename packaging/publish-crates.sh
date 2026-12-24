#!/usr/bin/env bash
# Publishes all crates to crates.io, dependencies first, with the token in CARGO_REGISTRY_TOKEN.
#   packaging/publish-crates.sh [--dry-run]
# Versions that are already there are skipped, so a run that stopped halfway can be repeated.
set -euo pipefail
cd "$(dirname "$0")/.."

# The dry run packages and builds every crate and lists the uploads in a valid order.
log=$(mktemp)
trap 'rm -f "$log"' EXIT
env -u CARGO_REGISTRY_TOKEN cargo publish --workspace --locked --dry-run 2>&1 | tee "$log"
crates=$(awk '$1 == "Uploading" { print $2 "@" substr($3, 2) }' "$log")
test -n "$crates"
echo "Order:" $crates
[[ ${1:-} == --dry-run ]] && exit

for crate in $crates; do
	name=${crate%@*}
	status=$(curl -sS --retry 3 -o /dev/null -w '%{http_code}' "https://static.crates.io/crates/$name/$name-${crate#*@}.crate")
	if [[ $status == 200 ]]; then
		echo "$crate is already published"
		continue
	fi
	# crates.io accepts five new crates at once and then one every ten minutes.
	until cargo publish --locked --no-verify -p "$name" 2>&1 | tee "$log"; do
		grep -q ' 429' "$log" || exit 1
		echo "Waiting for the limit on new crates"
		sleep 610
	done
done
