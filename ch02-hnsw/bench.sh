#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Copyright (C) 2026 scalingsearch
#
# Benchmark HNSW against brute force and render the recall/throughput chart.
#
#   ./bench.sh                         # defaults: 100k x 128-d, M = 8,16,32
#   ./bench.sh --n 50000 --m 16        # any bench options pass through
#
# Requires: Rust (cargo).

set -euo pipefail
cd "$(dirname "$0")"

cargo build --release --quiet
mkdir -p results

out=$(./target/release/bench "$@" | tee /dev/stderr)
name=$(printf '%s\n' "$out" | sed -n 's/^## //p' | head -1)
machine=$(sed -n 's/^- Machine: //p' "results/${name}.md")

./target/release/chart "results/${name}.csv" \
  --title "Recall vs. throughput: HNSW on ${name}" \
  --note "${machine}. Single-threaded queries. Recall@10 measured against exact brute-force search."
