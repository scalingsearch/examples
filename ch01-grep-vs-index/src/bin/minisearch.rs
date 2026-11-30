// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2026 scalingsearch

//! Command-line front end for the Chapter 1 search engine.
//!
//! ```text
//! minisearch index  <corpus.txt> <corpus.idx>
//! minisearch search <corpus.idx> <corpus.txt> "<query>" [k]
//! ```

use minisearch::{build_index, Index};
use std::fs::File;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::Path;
use std::process::exit;
use std::time::Instant;

fn usage() -> ! {
    eprintln!("usage:\n  minisearch index  <corpus.txt> <corpus.idx>\n  minisearch search <corpus.idx> <corpus.txt> \"<query>\" [k]");
    exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("index") if args.len() == 3 => index(&args[1], &args[2]),
        Some("search") if args.len() == 4 || args.len() == 5 => {
            let k = args.get(4).map(|s| s.parse().unwrap_or_else(|_| usage())).unwrap_or(10);
            search(&args[1], &args[2], &args[3], k)
        }
        _ => usage(),
    }
}

fn index(corpus: &str, out: &str) {
    let t = Instant::now();
    let s = build_index(Path::new(corpus), Path::new(out)).unwrap_or_else(|e| {
        eprintln!("index failed: {e}");
        exit(1)
    });
    let secs = t.elapsed().as_secs_f64();
    println!(
        "indexed {} docs, {} terms, {} tokens in {:.2}s ({:.1} MB/s)",
        s.docs,
        s.terms,
        s.tokens,
        secs,
        s.corpus_bytes as f64 / 1e6 / secs
    );
    println!(
        "corpus {:.1} MB -> index {:.1} MB ({:.0}% of corpus)",
        s.corpus_bytes as f64 / 1e6,
        s.index_bytes as f64 / 1e6,
        100.0 * s.index_bytes as f64 / s.corpus_bytes.max(1) as f64
    );
}

fn search(index: &str, corpus: &str, query: &str, k: usize) {
    let t = Instant::now();
    let idx = Index::load(Path::new(index)).unwrap_or_else(|e| {
        eprintln!("cannot load index: {e}");
        exit(1)
    });
    let load = t.elapsed();

    let t = Instant::now();
    let r = idx.search(query, k);
    let query_time = t.elapsed();

    println!(
        "{} matching docs (index load {:.1} ms, query {:.3} ms)",
        r.total_hits,
        load.as_secs_f64() * 1e3,
        query_time.as_secs_f64() * 1e3
    );

    let mut f = BufReader::new(File::open(corpus).unwrap_or_else(|e| {
        eprintln!("cannot open corpus: {e}");
        exit(1)
    }));
    let mut line = String::new();
    for (rank, hit) in r.top.iter().enumerate() {
        f.seek(SeekFrom::Start(idx.doc_offset(hit.doc))).unwrap();
        line.clear();
        f.read_line(&mut line).unwrap();
        let snippet: String = line.trim_end().chars().take(90).collect();
        println!("{:>3}. doc {:<9} score {:>7.3}  {}", rank + 1, hit.doc, hit.score, snippet);
    }
}
