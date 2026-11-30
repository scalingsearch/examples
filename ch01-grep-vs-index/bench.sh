#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Copyright (C) 2026 scalingsearch
#
# Generate corpora and benchmark the Chapter 1 index against grep and ripgrep.
#
#   ./bench.sh            # 100 MB and 1 GB corpora
#   ./bench.sh 50 500     # any sizes, in MB
#
# Requires: Rust (cargo), GNU grep (`ggrep` via Homebrew on macOS), ripgrep.

set -euo pipefail
cd "$(dirname "$0")"

sizes=("$@")
[ ${#sizes[@]} -eq 0 ] && sizes=(100 1000)

cargo build --release --quiet
mkdir -p data results

for mb in "${sizes[@]}"; do
  corpus="data/corpus-${mb}mb.txt"
  [ -f "$corpus" ] || ./target/release/gencorpus "$corpus" "$mb"
  ./target/release/bench "$corpus" --rebuild --runs 3
done
