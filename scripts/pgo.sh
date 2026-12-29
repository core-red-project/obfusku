#!/usr/bin/env bash
# Builds `obfusku` for TARGET (default: this host) with profile-guided
# optimization: an instrumented build runs the benchmark programs, and the
# release build is laid out from what they did.
set -euo pipefail

cd "$(dirname "$0")/.."

host="$(rustc -vV | sed -n 's/^host: //p')"
target="${TARGET:-$host}"
profdata="$(rustc --print sysroot)/lib/rustlib/$host/bin/llvm-profdata"
if [ ! -x "$profdata" ] && [ ! -x "$profdata.exe" ]; then
  echo "llvm-profdata is missing: rustup component add llvm-tools" >&2
  exit 1
fi

# Git Bash on Windows needs `-W`: rustc does not read its `/c/...` paths.
work="$(pwd -W 2>/dev/null || pwd)/target/pgo"
rm -rf "$work"
mkdir -p "$work/raw"

build() {
  # One flag, passed whole: the repository path may contain spaces.
  CARGO_ENCODED_RUSTFLAGS="$1" cargo build --release --locked -p obfusku-cli --target "$target"
}

build "-Cprofile-generate=$work/raw"
binary="target/$target/release/obfusku"
for program in benches/compare/obfusku/*.obk; do
  "$binary" run "$program" >/dev/null
done

"$profdata" merge -o "$work/obfusku.profdata" "$work/raw"
build "-Cprofile-use=$work/obfusku.profdata"
echo "$binary"
