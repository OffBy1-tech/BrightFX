#!/usr/bin/env bash
# Runs every BrightFX check: Rust tests, then each FFI smoke harness.
# This is the verification entry point for the FFI boundary. CI runs it on
# every push to main and every pull request: .github/workflows/smoke.yml.
set -euo pipefail
# cargo-installed tools (cbindgen, wasm-pack) live here; some shells don't
# have it on PATH.
export PATH="$HOME/.cargo/bin:$PATH"
core="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# The harnesses' release-verification knobs point them at prebuilt artifacts.
# This script verifies the source tree, so never inherit them.
unset BRIGHTFX_WASM_PKG BRIGHTFX_LIB_DIR BRIGHTFX_HEADERS_DIR BRIGHTFX_SWIFT_ARCH
# Every fixture, golden, and preset with its content hash, so that a run which
# rewrites, adds, or removes one shows, whatever is uncommitted already.
recorded() {
  (cd "$core/.." && git ls-files --cached --others --exclude-standard -- \
    core/fixtures core/brightfx-core/tests/fixtures presets | sort | while IFS= read -r file; do
    if [ -f "$file" ]; then echo "$(git hash-object "$file") $file"; fi
  done)
}
before="$(recorded)"

echo "==> versions are lockstep"
"$core/scripts/check-version.sh" >/dev/null

echo "==> Rust tests"
cargo test --manifest-path "$core/Cargo.toml"

echo "==> C header is up to date"
"$core/scripts/gen-header.sh" >/dev/null
if ! git -C "$core" diff --quiet -- brightfx-ffi/include/brightfx.h; then
  echo "ERROR: brightfx.h is stale. Commit the regenerated header." >&2
  git -C "$core" --no-pager diff -- brightfx-ffi/include/brightfx.h >&2
  exit 1
fi

echo "==> fixtures and presets are not rewritten by a verify run"
after="$(recorded)"
if [ "$before" != "$after" ]; then
  echo "ERROR: running the tests changed the fixtures or presets." >&2
  echo "BRIGHTFX_REGENERATE=1 is probably set in this environment, which turns" >&2
  echo "the fixture tests into a no-op that re-baselines instead of verifying." >&2
  diff <(echo "$before") <(echo "$after") >&2 || true
  exit 1
fi

echo "==> WASM build + Node harness"
wasm-pack build "$core/brightfx-wasm" --target nodejs --out-dir pkg-node
node "$core/harnesses/node/smoke.mjs"

echo "==> Swift harness"
"$core/harnesses/swift/run.sh"

echo "==> C# harness"
"$core/harnesses/csharp/run.sh"

echo "==> WASM web build + packages"
wasm-pack build "$core/brightfx-wasm" --target web --out-dir pkg-web
# brightfx-remotion imports brightfx-js's built dist; `--workspaces` runs in
# package.json array order, which is not a dependency order, so build the
# wrapper explicitly first rather than relying on the array.
# `npm ci` empties every node_modules, and Remotion keeps the Chrome it
# downloads in one, so carry that across. CI restores it from a cache.
chrome="$core/../packages/brightfx-remotion/node_modules/.remotion"
kept="$(mktemp -d)"
if [ -d "$chrome" ]; then mv "$chrome" "$kept/"; fi
(cd "$core/../packages" && npm ci)
if [ -d "$kept/.remotion" ]; then
  mkdir -p "$(dirname "$chrome")"
  mv "$kept/.remotion" "$chrome"
fi
rmdir "$kept"
(cd "$core/../packages" && npm run build -w brightfx-js && npm test --workspaces)

echo
echo "all BrightFX checks passed"
