<!--
SPDX-License-Identifier: Apache-2.0
Copyright (C) 2026 scalingsearch
-->

# Chapter 2: an HNSW vector index from scratch

Companion code for Chapter 2 of *Scaling Search and Retrieval for Contextual AI*
(O'Reilly).

Chapter 2 builds up from k-nearest-neighbor graphs to Hierarchical Navigable
Small World (HNSW) graphs, the structure behind vector search in Lucene,
OpenSearch, FAISS, and pgvector. This example implements HNSW in about 460
lines of commented Rust, with no dependencies outside the standard library,
and measures it against exact brute-force search.

| Idea from the chapter | Where it lives |
|---|---|
| Exact k-NN: compare against every vector | [`brute_force`](src/lib.rs) |
| Greedy walk on a navigable graph | [`Hnsw::search_layer`](src/lib.rs) |
| Layers as express lanes, assigned at random | [`Hnsw::insert`](src/lib.rs), `random_level` |
| Diversity-based neighbor selection | `Hnsw::select_neighbors` |
| The speed/recall knob | the `ef` argument to [`Hnsw::search`](src/lib.rs) |

## Run it

```sh
./bench.sh                       # 100,000 x 128-d clustered vectors, M = 8, 16, 32
cargo test --release
```

Options (see the top of [`src/bin/bench.rs`](src/bin/bench.rs)):

```sh
./target/release/bench --n 50000 --dim 64 --m 16 --ef 10,40,160
./target/release/bench --base sift_base.fvecs --query sift_query.fvecs --n 1000000
./target/release/chart results/<name>.csv
```

`--base` and `--query` read the `.fvecs` format used by the standard SIFT1M
and GIST1M benchmark sets, if you want real data instead of synthetic clusters.

## Results

Apple M3 Max, single-threaded queries, efConstruction 200. 100,000 clustered
vectors with 128 dimensions; 1,000 queries; recall@10 measured against exact
search. Full tables are in [`results/`](results/).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="results/clustered-100k-128d-dark.svg">
  <img alt="Line chart of recall@10 versus queries per second on a log scale. HNSW with M = 8, 16, and 32 trades recall for speed as ef shrinks: M = 16 reaches 95 percent recall at about 22,600 queries per second, versus about 1,070 for exact brute-force search." src="results/clustered-100k-128d-light.svg" width="880">
</picture>

| Setting | Recall@10 | QPS | Speedup | Vectors touched per query |
|---|---:|---:|---:|---:|
| Brute force (exact) | 100% | 1,072 | 1x | 100,000 (100%) |
| HNSW, M = 16, ef = 10 | 67.2% | 48,705 | 45x | 333 (0.33%) |
| HNSW, M = 16, ef = 40 | 95.3% | 22,618 | 21x | 661 (0.66%) |
| HNSW, M = 16, ef = 160 | 99.9% | 8,499 | 8x | 1,040 (1.04%) |

What to take from it:

- **"Approximate" is a dial, not a defect.** Raising `ef` widens the search's
  candidate list: recall climbs toward 100% while throughput falls. At
  `ef = 40`, HNSW finds 95% of the true nearest neighbors while computing
  distances to only 0.66% of the collection.
- **The layers really are a hierarchy.** With M = 16, the layers hold
  100,000 → 6,300 → 395 → 21 → 2 nodes. Each layer keeps about 1/M of the one
  below, so a search crosses the whole space in a handful of hops before it
  starts refining.
- **M buys recall with memory.** More links per node give the greedy walk
  more ways forward: M = 32 reaches 91% recall at `ef = 20` where M = 8 manages
  60%. The price is a bigger graph (10.2 MB of edges versus 4.8 MB here) and
  slower builds.
- **The gap grows with the collection.** Brute force is linear in the number
  of vectors; HNSW search grows roughly logarithmically. At 100,000 vectors
  the speedup ranges from 6x to 57x across these settings; at millions of
  vectors it becomes orders of magnitude.

## What's left out

Concurrent construction, deletes, vector quantization, and disk-resident
graphs. Those are storage and systems concerns that later chapters take up
(DiskANN's single-layer Vamana graph, for example, trades HNSW's layers for a
few long-range edges per node so it can live on SSD).

## License

Apache-2.0. See [LICENSE](../LICENSE).
