#!/usr/bin/env bash
# Prepare the crates for publishing and check what each would ship.
#
# A published crate cannot reach outside its own folder, so the built UI is
# copied into crates/adk-studio/ui-dist (git ignores it; the crate's `include`
# list carries it). The seed locks are already in crates/adk-studio/seeds.
# This script does not publish: it builds, copies, and lists.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"

echo "Building the UI..."
(cd "$root/ui" && npm ci && npm run build)

echo "Copying it into the crate..."
rm -rf "$root/crates/adk-studio/ui-dist"
cp -R "$root/ui/dist" "$root/crates/adk-studio/ui-dist"

echo "Checking the package contents..."
list="$(cd "$root" && cargo package -p adk-studio --list --allow-dirty 2>/dev/null)"
for required in build.rs src/main.rs ui-dist/index.html seeds/base.lock seeds/genui.lock library/README.md; do
  if ! grep -qx "$required" <<<"$list"; then
    echo "missing from the package: $required" >&2
    exit 1
  fi
done
templates=$(grep -c '^library/.*\.json$' <<<"$list")
echo "adk-studio would ship the UI, both seed locks and $templates library templates."
echo "Publish adk-studio-core first, then adk-studio:"
echo "  cargo publish -p adk-studio-core && cargo publish -p adk-studio --allow-dirty   # ui-dist is untracked"
