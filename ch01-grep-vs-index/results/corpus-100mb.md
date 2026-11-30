## corpus-100mb.txt

- Corpus: 100.0 MB, 100568 docs, 482446 distinct terms
- Index: 39.7 MB (40% of corpus), load 54 ms, build 1.75 s (57 MB/s)
- Machine: Apple M3 Max, macos aarch64
- grep: ggrep (GNU grep) 3.12
- ripgrep: ripgrep 15.1.0
- Median of 3 runs (index: 60 runs), warm cache

| Query | Matching docs | Index (µs) | grep (ms) | ripgrep (ms) | Index vs grep | Index vs rg | Counts agree |
|---|---:|---:|---:|---:|---:|---:|:---:|
| rank-1 (most common) `kaka` | 99962 | 1003.4 | 64.4 | 61.1 | 64x | 61x | yes |
| rank-10 `kade` | 60232 | 611.1 | 139.3 | 86.5 | 228x | 142x | yes |
| rank-100 `tinu` | 9627 | 96.0 | 173.9 | 87.6 | 1811x | 912x | yes |
| rank-1k `nupavo` | 1065 | 12.0 | 109.3 | 90.5 | 9112x | 7538x | yes |
| rank-10k `mivokazu` | 107 | 1.4 | 87.9 | 94.5 | 63948x | 68709x | yes |
| rank-100k (rare) `lobatidezu` | 9 | 0.2 | 74.3 | 102.9 | 445161x | 615978x | yes |
| AND rank-10 + rank-1k `kade nupavo` | 725 | 131.0 | 166.2 | 112.4 | 1269x | 859x | yes |
| AND rank-100 + rank-10k `tinu mivokazu` | 13 | 20.2 | 193.7 | 96.3 | 9566x | 4758x | yes |
| AND rank-1k + rank-100k `nupavo lobatidezu` | 0 | 2.5 | 114.9 | 96.3 | 45235x | 37911x | yes |

Average per query: index 208.6 µs, grep 124.9 ms, ripgrep 92.0 ms.

**Break-even:** building and loading the index costs 1.8 s, which pays for itself after about 15 queries versus grep and 20 versus ripgrep. Every query after that is nearly free.
