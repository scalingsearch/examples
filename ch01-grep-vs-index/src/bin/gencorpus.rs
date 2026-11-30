// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2026 scalingsearch

//! Generate a reproducible benchmark corpus, one document per line.
//!
//! ```text
//! gencorpus <out.txt> <size_mb> [seed]
//! ```
//!
//! Word frequencies follow Zipf's law, the same long-tailed distribution real
//! text has: a few words appear everywhere, most words are rare. That shape is
//! what makes an inverted index pay off, because a query for a rare word only
//! touches a tiny postings list while grep still reads every byte.
//!
//! Alongside the corpus it writes `<out.txt>.queries`: queries chosen by word
//! rank, from the most common word down to rare ones, plus two-word ANDs.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::process::exit;

const VOCAB: usize = 500_000;
const ZIPF_S: f64 = 1.0;
const MIN_WORDS: u64 = 30;
const MAX_WORDS: u64 = 250;

/// SplitMix64: a tiny, high-quality, seedable PRNG (std has none).
struct Rng(u64);
impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// The word for a frequency rank: its base-16 digits spelled as syllables.
/// Every rank gets a distinct, pronounceable, lowercase ASCII word.
fn word(rank: usize) -> String {
    const SYL: [&str; 16] = [
        "ka", "lo", "mi", "nu", "re", "sa", "ti", "vo", "ba", "de", "fi", "go", "hu", "je", "pa", "zu",
    ];
    let mut digits = Vec::new();
    let mut r = rank;
    loop {
        digits.push(r % 16);
        r /= 16;
        if r == 0 {
            break;
        }
    }
    if digits.len() < 2 {
        digits.push(0);
    }
    digits.iter().rev().map(|&d| SYL[d]).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 || args.len() > 3 {
        eprintln!("usage: gencorpus <out.txt> <size_mb> [seed]");
        exit(2);
    }
    let out = &args[0];
    let target: u64 = args[1].parse::<u64>().unwrap_or_else(|_| {
        eprintln!("size_mb must be an integer");
        exit(2)
    }) * 1_000_000;
    let seed: u64 = args.get(2).map(|s| s.parse().expect("seed must be an integer")).unwrap_or(42);

    // Cumulative Zipf distribution over the vocabulary; sample by binary search.
    let words: Vec<String> = (0..VOCAB).map(word).collect();
    let mut cdf = Vec::with_capacity(VOCAB);
    let mut sum = 0.0;
    for r in 1..=VOCAB {
        sum += 1.0 / (r as f64).powf(ZIPF_S);
        cdf.push(sum);
    }
    for c in &mut cdf {
        *c /= sum;
    }

    let mut rng = Rng(seed);
    let mut w = BufWriter::with_capacity(1 << 20, File::create(out).expect("cannot create corpus"));
    let (mut written, mut docs) = (0u64, 0u64);
    let mut line = String::with_capacity(4096);
    while written < target {
        line.clear();
        let n = MIN_WORDS + rng.next_u64() % (MAX_WORDS - MIN_WORDS + 1);
        for i in 0..n {
            let u = rng.next_f64();
            let rank = cdf.partition_point(|&c| c < u).min(VOCAB - 1);
            if i > 0 {
                line.push(' ');
            }
            line.push_str(&words[rank]);
        }
        line.push('\n');
        w.write_all(line.as_bytes()).unwrap();
        written += line.len() as u64;
        docs += 1;
    }
    w.flush().unwrap();

    // Queries by frequency rank: label <TAB> query.
    let mut q = BufWriter::new(File::create(format!("{out}.queries")).unwrap());
    let singles = [(0, "rank-1 (most common)"), (9, "rank-10"), (99, "rank-100"), (999, "rank-1k"), (9_999, "rank-10k"), (99_999, "rank-100k (rare)")];
    for (rank, label) in singles {
        writeln!(q, "{label}\t{}", words[rank]).unwrap();
    }
    let pairs = [(9, 999, "AND rank-10 + rank-1k"), (99, 9_999, "AND rank-100 + rank-10k"), (999, 99_999, "AND rank-1k + rank-100k")];
    for (a, b, label) in pairs {
        writeln!(q, "{label}\t{} {}", words[a], words[b]).unwrap();
    }
    q.flush().unwrap();

    println!("wrote {out}: {docs} docs, {:.1} MB (seed {seed}); queries in {out}.queries", written as f64 / 1e6);
}
