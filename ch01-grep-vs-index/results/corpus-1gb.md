## corpus-1gb.txt

- Corpus: 1000.0 MB, 1005418 docs, 500000 distinct terms
- Index: 312.9 MB (31% of corpus), load 186 ms, build 13.66 s (73 MB/s)
- Machine: Apple M3 Max, macos aarch64
- grep: ggrep (GNU grep) 3.12
- ripgrep: ripgrep 15.1.0
- Median of 3 runs (index: 60 runs), warm cache

| Query | Matching docs | Index (µs) | grep (ms) | ripgrep (ms) | Index vs grep | Index vs rg | Counts agree |
|---|---:|---:|---:|---:|---:|---:|:---:|
| rank-1 (most common) `kaka` | 999151 | 10580.4 | 495.7 | 359.8 | 47x | 34x | yes |
| rank-10 `kade` | 603143 | 6110.8 | 1295.9 | 649.6 | 212x | 106x | yes |
| rank-100 `tinu` | 97008 | 984.9 | 1628.6 | 632.3 | 1654x | 642x | yes |
| rank-1k `nupavo` | 10211 | 107.9 | 930.1 | 657.0 | 8619x | 6088x | yes |
| rank-10k `mivokazu` | 1064 | 12.0 | 706.1 | 684.1 | 58843x | 57006x | yes |
| rank-100k (rare) `lobatidezu` | 90 | 1.2 | 569.9 | 734.3 | 471809x | 607866x | yes |
| AND rank-10 + rank-1k `kade nupavo` | 6934 | 1538.2 | 1429.3 | 867.0 | 929x | 564x | yes |
| AND rank-100 + rank-10k `tinu mivokazu` | 116 | 195.8 | 1697.4 | 734.4 | 8670x | 3751x | yes |
| AND rank-1k + rank-100k `nupavo lobatidezu` | 1 | 22.9 | 927.9 | 709.2 | 40490x | 30949x | yes |

Average per query: index 2172.7 µs, grep 1075.7 ms, ripgrep 669.8 ms.

**Break-even:** building and loading the index costs 13.9 s, which pays for itself after about 13 queries versus grep and 21 versus ripgrep. Every query after that is nearly free.
