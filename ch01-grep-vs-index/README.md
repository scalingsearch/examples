<!--
SPDX-License-Identifier: Apache-2.0
Copyright (C) 2026 scalingsearch
-->

# Chapter 1: grep vs. an inverted index

Companion code for Chapter 1 of *Scaling Search and Retrieval for Contextual AI*
(O'Reilly).

Chapter 1 traces search from `grep` to modern retrieval engines and describes
the three responsibilities every search engine shares. This example builds the
smallest engine that has all three, then races it against the tools it
replaced:

| Responsibility | Where it lives |
|---|---|
| **Ingest and index**: tokenize documents and build an inverted index (term → postings list) | [`build_index`](src/lib.rs) |
| **Query and score**: look up postings, intersect them for AND queries, score with BM25 | [`Index::search`](src/lib.rs) |
| **Rank and return**: keep the top-k results with a bounded heap | [`Index::search`](src/lib.rs) |

The library is about 500 lines of commented Rust with no dependencies outside the
standard library. It deliberately leaves out segments, skip lists, real
compression codecs, caching, and sharding; later chapters add those.

## Run it

You need Rust, GNU grep, and ripgrep. On macOS: `brew install grep ripgrep`
(GNU grep installs as `ggrep`).

```sh
./bench.sh            # generates 100 MB and 1 GB corpora, then benchmarks both
./bench.sh 50 500     # or pick your own sizes in MB
```

Or use the pieces directly:

```sh
cargo build --release
./target/release/gencorpus data/corpus.txt 100            # 100 MB corpus + queries
./target/release/minisearch index data/corpus.txt data/corpus.idx
./target/release/minisearch search data/corpus.idx data/corpus.txt "tinu mivokazu" 5
./target/release/bench data/corpus.txt --rebuild
./target/release/chart results/corpus.csv      # SVG dot plot, light + dark
cargo test --release
```

`bench` also works on any text file with one document per line. Write your own
queries file (`label<TAB>query` per line) and pass it with `--queries`.

## Results

Apple M3 Max, macOS, GNU grep 3.12, ripgrep 16.0.0 (both native arm64 builds),
warm cache. Full tables are in [`results/`](results/).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="results/corpus-1000mb-dark.svg">
  <img alt="Dot plot of query latency on a log scale. The inverted index answers in 1.2 microseconds to 10.2 milliseconds depending on how many documents match; GNU grep and ripgrep take 246 milliseconds to 1.7 seconds for every query." src="results/corpus-1000mb-light.svg" width="880">
</picture>

**1 GB corpus** (1,005,418 documents). Index: 313 MB, built in 14.0 s, loaded in 105 ms.

| Query | Matching docs | Index | grep | ripgrep |
|---|---:|---:|---:|---:|
| most common word | 999,151 | 10.2 ms | 497 ms | 246 ms |
| rank 100 | 97,008 | 0.98 ms | 1,671 ms | 336 ms |
| rank 10,000 | 1,064 | 12 µs | 763 ms | 395 ms |
| rank 100,000 (rare) | 90 | 1.2 µs | 581 ms | 430 ms |
| AND rank 100 + rank 10,000 | 116 | 194 µs | 1,724 ms | 401 ms |

What to take from it:

- **grep's cost tracks corpus size; the index's cost tracks the number of
  matches.** grep and ripgrep read every byte for every query, so a rare word
  costs as much as a common one. The index touches only the postings for the
  query's terms, so rare-word queries finish in microseconds.
- **The index is not free.** Building it took 14.0 s, and it takes about 31% of the
  corpus size on disk. It pays for itself after roughly 13 queries against grep
  and 34 against ripgrep, and that break-even point barely moves as the corpus
  grows, because both costs grow linearly with it.
- **Common terms are the index's weak spot.** The most common word matches
  every document, and decoding a million-entry postings list takes about 10 ms.
  Skip lists, block-max scoring, and better codecs (Chapters 4 and 5) exist to
  close that gap.
- **ripgrep is a very fast scanner.** It beats GNU grep on every query, by up
  to 5 times, and it still loses to the index by orders of magnitude, because no
  scanner can skip bytes it has not yet read.

## Keeping the comparison fair

- Every query is checked: `bench` exits non-zero unless the index, grep, and
  ripgrep report the same number of matching documents.
- The index tokenizer uses grep's definition of a word (`-w` in the C locale:
  ASCII letters, digits, underscore), and grep runs with `LC_ALL=C`, its fastest
  mode.
- grep and ripgrep are timed as processes, the way people run them. The index
  is timed in-process with the index already loaded, the way a search server
  runs; the one-time load cost is reported separately and included in the
  break-even figure.
- Both scanners are native builds for the machine they run on. `bench` prefers
  native installs (`~/.cargo/bin`, `/opt/homebrew/bin`) over `/usr/local/bin`,
  which on Apple silicon is often an Intel build running under Rosetta
  emulation. It records each tool's path and architecture in the results and
  warns if a tool would run emulated.
- Caches are warm: each tool gets an untimed run first. Multi-word queries are
  ANDs, which grep and ripgrep answer with a two-stage pipeline.
- The corpus is synthetic so anyone can regenerate it byte for byte
  (`gencorpus` with the same seed). Word frequencies follow Zipf's law, the
  long-tailed shape of real text; the words themselves are made up.

## License

Apache-2.0. See [LICENSE](../LICENSE).
