#!/usr/bin/env bash
# Checks that the working tree produces exactly the same particles and
# frames as another commit, bit for bit, by building and running both on
# this machine. For refactors that must not change output. An intended
# change in look or motion will fail here, so CI does not run it.
#
# Usage: core/scripts/compare-baseline.sh [base-ref]   (default: origin/main)
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
base="$(git -C "$root" rev-parse --verify "${1:-origin/main}^{commit}")"
example=core/brightfx-core/examples/baseline.rs

# Both sides must print the same scenes, or the comparison means nothing.
if ! git -C "$root" cat-file -e "$base:$example" 2>/dev/null; then
  echo "ERROR: ${base:0:7} has no $example; pick a base that includes it." >&2
  exit 1
fi
if ! git -C "$root" diff --quiet "$base" -- "$example"; then
  echo "ERROR: $example differs from ${base:0:7}." >&2
  exit 1
fi

work="$(mktemp -d)"
cleanup() {
  git -C "$root" worktree remove --force "$work/base" 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT
git -C "$root" worktree add --quiet --detach "$work/base" "$base"

# cd first: rustup picks the toolchain, and cargo its config, from the
# current directory. Each side has its own target dir, so they build and
# run at the same time; the base's is kept for reuse.
run() { (cd "$1" && cargo run --quiet --locked --release --manifest-path core/Cargo.toml --target-dir "$2" -p brightfx-core --example baseline); }
run "$work/base" "$root/core/target/compare-base" > "$work/base.txt" &
base_pid=$!
head_status=0
run "$root" "$root/core/target" > "$work/head.txt" || head_status=$?
wait "$base_pid"
[ "$head_status" -eq 0 ] || exit "$head_status"
[ -s "$work/head.txt" ] || { echo "ERROR: no scenes ran" >&2; exit 1; }

if ! diff "$work/base.txt" "$work/head.txt" > "$work/diff.txt"; then
  echo "ERROR: output differs from ${base:0:7}. First differences:" >&2
  head -n 20 "$work/diff.txt" >&2
  exit 1
fi
echo "identical to ${base:0:7}: $(wc -l < "$work/head.txt" | tr -d ' ') scenes"
