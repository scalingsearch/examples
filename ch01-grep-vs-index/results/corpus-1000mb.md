## corpus-1000mb.txt

- Corpus: 1000.0 MB, 1005418 docs, 500000 distinct terms
- Index: 312.9 MB (31% of corpus), load 105 ms, build 13.99 s (71 MB/s)
- Machine: Apple M3 Max, macos aarch64
- grep: ggrep (GNU grep) 3.12 (/opt/homebrew/bin/ggrep, arm64)
- ripgrep: ripgrep 16.0.0 (~/.cargo/bin/rg, arm64)
- Median of 3 runs (index: 60 runs), warm cache

| Query | Matching docs | Index (µs) | grep (ms) | ripgrep (ms) | Index vs grep | Index vs rg | Counts agree |
|---|---:|---:|---:|---:|---:|---:|:---:|
| rank-1 (most common) `kaka` | 999151 | 10214.1 | 496.8 | 246.3 | 49x | 24x | yes |
| rank-10 `kade` | 603143 | 6125.1 | 1254.9 | 415.3 | 205x | 68x | yes |
| rank-100 `tinu` | 97008 | 980.7 | 1670.7 | 336.4 | 1704x | 343x | yes |
| rank-1k `nupavo` | 10211 | 110.6 | 926.0 | 367.5 | 8371x | 3322x | yes |
| rank-10k `mivokazu` | 1064 | 12.1 | 763.3 | 395.1 | 62954x | 32583x | yes |
| rank-100k (rare) `lobatidezu` | 90 | 1.2 | 580.5 | 430.3 | 497400x | 368707x | yes |
| AND rank-10 + rank-1k `kade nupavo` | 6934 | 1618.4 | 1452.3 | 561.7 | 897x | 347x | yes |
| AND rank-100 + rank-10k `tinu mivokazu` | 116 | 193.9 | 1723.9 | 401.3 | 8892x | 2070x | yes |
| AND rank-1k + rank-100k `nupavo lobatidezu` | 1 | 28.0 | 937.0 | 694.9 | 33514x | 24855x | yes |

Average per query: index 2142.7 µs, grep 1089.5 ms, ripgrep 427.7 ms.

**Break-even:** building and loading the index costs 14.1 s, which pays for itself after about 13 queries versus grep and 34 versus ripgrep. Every query after that is nearly free.
