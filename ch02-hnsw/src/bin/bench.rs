// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2026 scalingsearch

//! Benchmark HNSW against exact brute-force search.
//!
//! ```text
//! bench [--n 100000] [--dim 128] [--queries 1000] [--k 10]
//!       [--m 8,16,32] [--ef-construction 200] [--ef 10,20,40,80,160,320]
//!       [--clusters 100] [--spread 0.2] [--seed 42]
//!       [--base FILE.fvecs --query FILE.fvecs] [--name NAME] [--out results]
//! ```
//!
//! For each M it builds an index, then sweeps ef and reports recall@k,
//! single-threaded queries per second, and distance computations per query.
//! Ground truth comes from brute force (spread across all cores, since it is
//! only the answer key); the brute-force *throughput* baseline is measured
//! single-threaded, the same way HNSW is.

use hnsw::{brute_force, clustered, read_fvecs, recall, sample_near, Hnsw, Params, Rng, Scratch, Vectors};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::exit;
use std::time::Instant;

struct Opts {
    n: usize,
    dim: usize,
    queries: usize,
    k: usize,
    ms: Vec<usize>,
    ef_construction: usize,
    efs: Vec<usize>,
    clusters: usize,
    spread: f32,
    seed: u64,
    base: Option<PathBuf>,
    query: Option<PathBuf>,
    name: Option<String>,
    out: PathBuf,
}

fn parse() -> Opts {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut o = Opts {
        n: 100_000,
        dim: 128,
        queries: 1_000,
        k: 10,
        ms: vec![8, 16, 32],
        ef_construction: 200,
        efs: vec![10, 20, 40, 80, 160, 320],
        clusters: 100,
        spread: 0.2,
        seed: 42,
        base: None,
        query: None,
        name: None,
        out: PathBuf::from("results"),
    };
    let usage = || -> ! {
        eprintln!("see the header of src/bin/bench.rs for options");
        exit(2)
    };
    let list = |s: &str| -> Vec<usize> { s.split(',').map(|x| x.trim().parse().unwrap_or_else(|_| usage())).collect() };
    let mut i = 0;
    while i < a.len() {
        let v = a.get(i + 1).cloned().unwrap_or_else(|| usage());
        match a[i].as_str() {
            "--n" => o.n = v.parse().unwrap_or_else(|_| usage()),
            "--dim" => o.dim = v.parse().unwrap_or_else(|_| usage()),
            "--queries" => o.queries = v.parse().unwrap_or_else(|_| usage()),
            "--k" => o.k = v.parse().unwrap_or_else(|_| usage()),
            "--m" => o.ms = list(&v),
            "--ef-construction" => o.ef_construction = v.parse().unwrap_or_else(|_| usage()),
            "--ef" => o.efs = list(&v),
            "--clusters" => o.clusters = v.parse().unwrap_or_else(|_| usage()),
            "--spread" => o.spread = v.parse().unwrap_or_else(|_| usage()),
            "--seed" => o.seed = v.parse().unwrap_or_else(|_| usage()),
            "--base" => o.base = Some(v.into()),
            "--query" => o.query = Some(v.into()),
            "--name" => o.name = Some(v),
            "--out" => o.out = v.into(),
            _ => usage(),
        }
        i += 2;
    }
    o
}

/// Exact top-k for every query, using all cores.
fn ground_truth(base: &Vectors, queries: &Vectors, k: usize) -> Vec<Vec<u32>> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let chunk = queries.len().div_ceil(threads);
    let mut out = vec![Vec::new(); queries.len()];
    std::thread::scope(|sc| {
        for (t, slot) in out.chunks_mut(chunk).enumerate() {
            sc.spawn(move || {
                for (j, s) in slot.iter_mut().enumerate() {
                    let q = queries.get(t * chunk + j);
                    *s = brute_force(base, q, k).iter().map(|n| n.id).collect();
                }
            });
        }
    });
    out
}

fn machine() -> String {
    let cpu = std::process::Command::new("sysctl")
        .args(["-n", "machdep.cpu.brand_string"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .or_else(|| {
            std::fs::read_to_string("/proc/cpuinfo")
                .ok()
                .and_then(|c| c.lines().find(|l| l.starts_with("model name")).map(|l| l.split(':').nth(1).unwrap_or("").trim().to_string()))
        })
        .unwrap_or_else(|| "unknown CPU".into());
    format!("{cpu}, {} {}", std::env::consts::OS, std::env::consts::ARCH)
}

fn main() {
    let o = parse();
    let mut rng = Rng(o.seed);

    let (base, queries, dataset) = match (&o.base, &o.query) {
        (Some(b), Some(q)) => {
            let base = read_fvecs(b, Some(o.n)).unwrap_or_else(|e| { eprintln!("cannot read {}: {e}", b.display()); exit(1) });
            let queries = read_fvecs(q, Some(o.queries)).unwrap_or_else(|e| { eprintln!("cannot read {}: {e}", q.display()); exit(1) });
            let name = o.name.clone().unwrap_or_else(|| b.file_stem().unwrap().to_string_lossy().to_string());
            (base, queries, name)
        }
        (None, None) => {
            let (base, centers) = clustered(o.n, o.dim, o.clusters, o.spread, &mut rng);
            let queries = sample_near(&centers, o.dim, o.queries, o.spread, &mut rng);
            let name = o.name.clone().unwrap_or_else(|| format!("clustered-{}k-{}d", o.n / 1000, o.dim));
            (base, queries, name)
        }
        _ => {
            eprintln!("--base and --query must be given together");
            exit(2)
        }
    };
    let (n, dim, nq, k) = (base.len(), base.dim, queries.len(), o.k);
    eprintln!("dataset {dataset}: {n} vectors x {dim} dims, {nq} queries, k={k}");

    eprintln!("computing exact ground truth (all cores) ...");
    let t = Instant::now();
    let truth = ground_truth(&base, &queries, k);
    eprintln!("  done in {:.1} s", t.elapsed().as_secs_f64());

    // Single-threaded brute-force throughput, on a sample of queries.
    let sample = nq.min(100);
    let t = Instant::now();
    for q in 0..sample {
        std::hint::black_box(brute_force(&base, queries.get(q), k));
    }
    let brute_qps = sample as f64 / t.elapsed().as_secs_f64();

    struct Row { m: usize, ef: usize, recall: f64, qps: f64, dists: f64 }
    struct Build { m: usize, secs: f64, vec_mb: f64, edge_mb: f64, layers: Vec<usize> }
    let mut rows = Vec::new();
    let mut builds = Vec::new();

    for &m in &o.ms {
        eprintln!("building HNSW M={m} efConstruction={} ...", o.ef_construction);
        let t = Instant::now();
        let h = Hnsw::build(base.clone(), Params { m, ef_construction: o.ef_construction, seed: o.seed });
        let secs = t.elapsed().as_secs_f64();
        let (vb, eb) = h.memory_bytes();
        builds.push(Build { m, secs, vec_mb: vb as f64 / 1e6, edge_mb: eb as f64 / 1e6, layers: h.layer_sizes() });
        eprintln!("  built in {secs:.1} s, {} layers", h.max_level() + 1);

        let mut s = Scratch::new(n);
        for &ef in &o.efs {
            // Warm-up pass, then the timed pass.
            for q in 0..nq.min(50) {
                std::hint::black_box(h.search(queries.get(q), k, ef, &mut s));
            }
            s.distances = 0;
            let mut total_recall = 0.0;
            let t = Instant::now();
            let mut results = Vec::with_capacity(nq);
            for q in 0..nq {
                results.push(h.search(queries.get(q), k, ef, &mut s));
            }
            let secs = t.elapsed().as_secs_f64();
            for (q, r) in results.iter().enumerate() {
                let ids: Vec<u32> = r.iter().map(|x| x.id).collect();
                total_recall += recall(&truth[q], &ids);
            }
            let row = Row { m, ef, recall: total_recall / nq as f64, qps: nq as f64 / secs, dists: s.distances as f64 / nq as f64 };
            eprintln!("  ef={ef:<4} recall@{k}={:.3}  {:>8.0} QPS  {:>6.0} distances/query", row.recall, row.qps, row.dists);
            rows.push(row);
        }
    }

    // Report.
    let mut md = String::new();
    let _ = writeln!(md, "## {dataset}\n");
    let _ = writeln!(md, "- Data: {n} vectors x {dim} dimensions, {nq} queries, recall@{k} against exact search");
    let _ = writeln!(md, "- Machine: {}", machine());
    let _ = writeln!(md, "- efConstruction: {}; all query timings single-threaded", o.ef_construction);
    let _ = writeln!(
        md,
        "- Brute force (exact): {:.0} QPS, {} distances/query, recall 1.000\n",
        brute_qps, n
    );
    let _ = writeln!(md, "| M | Build (s) | Vectors (MB) | Graph edges (MB) | Nodes per layer (bottom up) |");
    let _ = writeln!(md, "|---:|---:|---:|---:|---|");
    for b in &builds {
        let layers: Vec<String> = b.layers.iter().map(|x| x.to_string()).collect();
        let _ = writeln!(md, "| {} | {:.1} | {:.1} | {:.1} | {} |", b.m, b.secs, b.vec_mb, b.edge_mb, layers.join(" / "));
    }
    let _ = writeln!(md, "\n| M | ef | Recall@{k} | QPS | Speedup vs brute force | Distances/query | % of collection touched |");
    let _ = writeln!(md, "|---:|---:|---:|---:|---:|---:|---:|");
    for r in &rows {
        let _ = writeln!(
            md,
            "| {} | {} | {:.3} | {:.0} | {:.0}x | {:.0} | {:.2}% |",
            r.m, r.ef, r.recall, r.qps, r.qps / brute_qps, r.dists, 100.0 * r.dists / n as f64
        );
    }
    println!("{md}");

    std::fs::create_dir_all(&o.out).unwrap();
    std::fs::write(o.out.join(format!("{dataset}.md")), &md).unwrap();
    let mut csv = String::from("index,m,ef,recall,qps,distances_per_query\n");
    let _ = writeln!(csv, "brute,0,0,1.0,{brute_qps:.2},{n}");
    for r in &rows {
        let _ = writeln!(csv, "hnsw,{},{},{:.4},{:.2},{:.1}", r.m, r.ef, r.recall, r.qps, r.dists);
    }
    std::fs::write(o.out.join(format!("{dataset}.csv")), csv).unwrap();
    eprintln!("results written to {}/{dataset}.{{md,csv}}", o.out.display());
}
