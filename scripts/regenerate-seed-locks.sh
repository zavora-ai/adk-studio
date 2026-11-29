#!/usr/bin/env bash
# Regenerate the lockfiles generated agents build from with `--locked`.
#
#   scripts/regenerate-seed-locks.sh            # both seeds, base from scratch
#   scripts/regenerate-seed-locks.sh --genui    # only the drawing seed, from the base lock
#
# crates/adk-studio/builder-seed        every generated agent
# crates/adk-studio/builder-seed-genui  an agent that draws: the base plus adk-surface with genui
#
# Cargo resolves with the repository's .cargo/config.toml, which patches every adk-* crate
# to the pinned adk-rust checkout, as generated builds do (native_target::adk_source_patch).
# The drawing seed starts from the base lock, so it only adds packages: every version the
# base pins stays the same. Run the tests afterwards; native_target checks both seeds.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
base="$root/crates/adk-studio/builder-seed"
genui="$root/crates/adk-studio/builder-seed-genui"

if [[ "${1:-}" != "--genui" ]]; then
  echo "Resolving the base seed..."
  (cd "$base" && rm -f Cargo.lock && cargo generate-lockfile)
fi

echo "Resolving the drawing seed from the base lock..."
cp "$base/Cargo.lock" "$genui/Cargo.lock"
(cd "$genui" && cargo metadata --format-version 1 > /dev/null)

added=$(comm -13 <(grep -A1 '^name = ' "$base/Cargo.lock" | paste - - - | sort) \
                 <(grep -A1 '^name = ' "$genui/Cargo.lock" | paste - - - | sort) | wc -l | tr -d ' ')
echo "The drawing seed adds $added packages to the base."

# The crate reads the locks from seeds/ at compile time: a folder with a
# Cargo.toml is left out of the published crate, so the seeds keep a copy.
cp "$base/Cargo.lock" "$root/crates/adk-studio/seeds/base.lock"
cp "$genui/Cargo.lock" "$root/crates/adk-studio/seeds/genui.lock"
echo "Copied both locks to crates/adk-studio/seeds/."
