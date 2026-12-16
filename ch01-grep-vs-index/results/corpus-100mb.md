## corpus-100mb.txt

- Corpus: 100.0 MB, 100568 docs, 482446 distinct terms
- Index: 39.7 MB (40% of corpus), load 59 ms, build 1.93 s (52 MB/s)
- Machine: Apple M3 Max, macos aarch64
- grep: ggrep (GNU grep) 3.12 (/opt/homebrew/bin/ggrep, arm64)
- ripgrep: ripgrep 16.0.0 (~/.cargo/bin/rg, arm64)
- Median of 5 runs (index: 100 runs), warm cache

| Query | Matching docs | Index (µs) | grep (ms) | ripgrep (ms) | Index vs grep | Index vs rg | Counts agree |
|---|---:|---:|---:|---:|---:|---:|:---:|
| rank-1 (most common) `kaka` | 99962 | 1037.2 | 66.1 | 40.6 | 64x | 39x | yes |
| rank-10 `kade` | 60232 | 619.3 | 142.6 | 56.4 | 230x | 91x | yes |
| rank-100 `tinu` | 9627 | 100.5 | 182.6 | 48.7 | 1818x | 485x | yes |
| rank-1k `nupavo` | 1065 | 11.9 | 105.9 | 50.0 | 8917x | 4213x | yes |
| rank-10k `mivokazu` | 107 | 1.4 | 84.7 | 54.5 | 61621x | 39660x | yes |
| rank-100k (rare) `lobatidezu` | 9 | 0.2 | 72.4 | 58.2 | 347864x | 280015x | yes |
| AND rank-10 + rank-1k `kade nupavo` | 725 | 130.2 | 165.2 | 76.0 | 1269x | 584x | yes |
| AND rank-100 + rank-10k `tinu mivokazu` | 13 | 19.8 | 191.5 | 60.1 | 9655x | 3032x | yes |
| AND rank-1k + rank-100k `nupavo lobatidezu` | 0 | 2.5 | 111.1 | 59.4 | 45190x | 24139x | yes |

Average per query: index 213.7 µs, grep 124.7 ms, ripgrep 56.0 ms.

**Break-even:** building and loading the index costs 2.0 s, which pays for itself after about 17 queries versus grep and 36 versus ripgrep. Every query after that is nearly free.
