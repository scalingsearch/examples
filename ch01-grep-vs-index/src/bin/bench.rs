// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2026 scalingsearch

//! Benchmark the Chapter 1 inverted index against grep and ripgrep.
//!
//! ```text
//! bench <corpus.txt> [--queries FILE] [--runs N] [--rebuild]
//!       [--grep PATH] [--rg PATH] [--out DIR]
//! ```
//!
//! For every query it checks that all three tools agree on the number of
//! matching documents, then reports the median wall-clock time of each.
//!
//! How the comparison is set up, so the numbers can be read honestly:
//!
//! * grep and ripgrep are timed as processes, the way people run them. The
//!   index is timed in-process with the index already loaded, the way a
//!   search server runs. The one-time load cost is reported separately.
//! * Caches are warm: every tool gets one untimed run before measurement.
//! * grep runs with LC_ALL=C, its fastest mode and the same ASCII definition
//!   of a word the index tokenizer uses.
//! * Multi-word queries are AND queries. grep and ripgrep answer them with a
//!   two-stage pipeline (`grep -w a | grep -c -w b`).

use minisearch::{build_index, query_terms, Index};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{exit, Command, Stdio};
use std::time::{Duration, Instant};

struct Opts {
    corpus: PathBuf,
    queries: PathBuf,
    runs: usize,
    rebuild: bool,
    grep: String,
    rg: String,
    out: PathBuf,
}

/// Absolute path of a command, resolving bare names through PATH.
fn resolve(tool: &str) -> String {
    if tool.contains('/') {
        return tool.to_string();
    }
    Command::new("sh")
        .arg("-c")
        .arg(format!("command -v {tool}"))
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| tool.to_string())
}

/// CPU architecture a binary was built for ("arm64", "x86_64", ...), via
/// `file`. On Apple silicon an x86_64 tool runs under Rosetta emulation and
/// would be handicapped in a benchmark, so the harness reports and checks it.
fn binary_arch(path: &str) -> Option<String> {
    let out = Command::new("file").arg("-b").arg("-L").arg(path).output().ok()?;
    let desc = String::from_utf8_lossy(&out.stdout).to_string();
    ["arm64", "aarch64", "x86_64", "x86-64"]
        .iter()
        .find(|a| desc.contains(*a))
        .map(|a| match *a { "aarch64" => "arm64", "x86-64" => "x86_64", other => other }.to_string())
}

fn host_arch() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "arm64",
        other => other,
    }
}

fn find_tool(candidates: &[&str]) -> Option<String> {
    candidates
        .iter()
        .find(|c| Command::new(c).arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok())
        .map(|s| s.to_string())
}

fn parse_args() -> Opts {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let usage = || -> ! {
        eprintln!("usage: bench <corpus.txt> [--queries FILE] [--runs N] [--rebuild] [--grep PATH] [--rg PATH] [--out DIR]");
        exit(2)
    };
    let corpus = PathBuf::from(args.first().unwrap_or_else(|| usage()));
    let mut o = Opts {
        queries: PathBuf::from(format!("{}.queries", corpus.display())),
        corpus,
        runs: 5,
        rebuild: false,
        // Prefer GNU grep (installed as `ggrep` by Homebrew on macOS).
        grep: find_tool(&["ggrep", "/opt/homebrew/bin/ggrep", "/usr/local/bin/ggrep", "/usr/bin/grep", "grep"])
            .unwrap_or_else(|| "grep".into()),
        // Prefer native builds (cargo, Apple-silicon Homebrew) over /usr/local,
        // which on Apple silicon is often an Intel build running under Rosetta.
        rg: find_tool(&[
            &format!("{}/.cargo/bin/rg", std::env::var("HOME").unwrap_or_default()),
            "/opt/homebrew/bin/rg",
            "rg",
            "/usr/local/bin/rg",
        ])
        .unwrap_or_else(|| "rg".into()),
        out: PathBuf::from("results"),
    };
    let mut i = 1;
    while i < args.len() {
        let val = |i: usize| args.get(i + 1).cloned().unwrap_or_else(|| usage());
        match args[i].as_str() {
            "--queries" => { o.queries = val(i).into(); i += 1; }
            "--runs" => { o.runs = val(i).parse().unwrap_or_else(|_| usage()); i += 1; }
            "--grep" => { o.grep = val(i); i += 1; }
            "--rg" => { o.rg = val(i); i += 1; }
            "--out" => { o.out = val(i).into(); i += 1; }
            "--rebuild" => o.rebuild = true,
            _ => usage(),
        }
        i += 1;
    }
    o
}

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Build the shell command that counts lines containing every term as a word.
fn count_cmd(tool: &str, is_grep: bool, terms: &[String], corpus: &Path) -> String {
    let flags = if is_grep { "-w -i -F" } else { "--no-config -w -i -F" };
    let file = sh_quote(&corpus.display().to_string());
    let mut cmd = String::new();
    for (i, t) in terms.iter().enumerate() {
        let last = i + 1 == terms.len();
        let count = if last { " -c" } else { "" };
        let input = if i == 0 { format!(" {file}") } else { String::new() };
        if i > 0 {
            cmd.push_str(" | ");
        }
        cmd.push_str(&format!("{} {flags}{count} {}{input}", sh_quote(tool), sh_quote(t)));
    }
    cmd
}

/// Run a shell pipeline `runs` times (after one warm-up) and return
/// (count, median time).
fn time_external(cmd: &str, runs: usize, c_locale: bool) -> (u64, Duration) {
    let run = || {
        let mut c = Command::new("sh");
        c.arg("-c").arg(cmd);
        if c_locale {
            c.env("LC_ALL", "C");
        }
        let t = Instant::now();
        let out = c.output().unwrap_or_else(|e| {
            eprintln!("failed to run `{cmd}`: {e}");
            exit(1)
        });
        let el = t.elapsed();
        // No matches: grep prints 0, ripgrep prints nothing. Both exit 1.
        let n = String::from_utf8_lossy(&out.stdout).trim().parse().unwrap_or(0);
        (n, el)
    };
    let (n, _) = run();
    let times = (0..runs).map(|_| run().1).collect();
    (n, median(times))
}

fn main() {
    let o = parse_args();
    let idx_path = o.corpus.with_extension("idx");
    let corpus_bytes = fs::metadata(&o.corpus).unwrap_or_else(|e| {
        eprintln!("cannot read corpus {}: {e}", o.corpus.display());
        exit(1)
    }).len();

    // 1. Ingest and index (once).
    let build_secs = if o.rebuild || !idx_path.exists() {
        eprintln!("building index {} ...", idx_path.display());
        let t = Instant::now();
        build_index(&o.corpus, &idx_path).expect("index build failed");
        Some(t.elapsed().as_secs_f64())
    } else {
        eprintln!("reusing existing index (pass --rebuild to time the build)");
        None
    };
    let index_bytes = fs::metadata(&idx_path).unwrap().len();

    let t = Instant::now();
    let idx = Index::load(&idx_path).expect("index load failed");
    let load_ms = ms(t.elapsed());

    let grep_ver = Command::new(&o.grep).arg("--version").output().map(|o| String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("").to_string()).unwrap_or_default();
    let rg_ver = Command::new(&o.rg).arg("--version").output().map(|o| String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("").to_string()).unwrap_or_default();
    let describe = |tool: &str, ver: &str| -> String {
        let path = resolve(tool);
        let arch = binary_arch(&path).unwrap_or_else(|| "unknown arch".into());
        if arch != host_arch() && arch != "unknown arch" {
            eprintln!("WARNING: {path} is built for {arch} but this machine is {}; it will run emulated and the comparison is unfair.", host_arch());
        }
        let home = std::env::var("HOME").unwrap_or_default();
        let shown = if !home.is_empty() && path.starts_with(&home) { path.replacen(&home, "~", 1) } else { path.clone() };
        format!("{ver} ({shown}, {arch})")
    };
    let grep_ver = describe(&o.grep, &grep_ver);
    let rg_ver = describe(&o.rg, &rg_ver);

    let machine = Command::new("sysctl").args(["-n", "machdep.cpu.brand_string"]).output().ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .or_else(|| fs::read_to_string("/proc/cpuinfo").ok().and_then(|c| c.lines().find(|l| l.starts_with("model name")).map(|l| l.split(':').nth(1).unwrap_or("").trim().to_string())))
        .unwrap_or_else(|| "unknown CPU".into());
    let machine = format!("{machine}, {} {}", std::env::consts::OS, std::env::consts::ARCH);

    let queries: Vec<(String, String)> = fs::read_to_string(&o.queries)
        .unwrap_or_else(|e| { eprintln!("cannot read queries {}: {e}", o.queries.display()); exit(1) })
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| match l.split_once('\t') {
            Some((label, q)) => (label.to_string(), q.to_string()),
            None => (l.to_string(), l.to_string()),
        })
        .collect();

    // 2 + 3. Query, score, rank: time every tool on every query.
    struct Row { label: String, query: String, hits: u64, index: Duration, grep: Duration, rg: Duration, agree: bool }
    let mut rows = Vec::new();
    for (label, q) in &queries {
        let terms: Vec<String> = query_terms(q).into_iter().map(|t| String::from_utf8(t).unwrap()).collect();
        eprintln!("  {label}: {q}");

        let _ = idx.search(q, 10); // warm-up
        let times: Vec<Duration> = (0..o.runs.max(1) * 20)
            .map(|_| { let t = Instant::now(); std::hint::black_box(idx.search(q, 10)); t.elapsed() })
            .collect();
        let hits = idx.search(q, 10).total_hits as u64;

        let (gn, gt) = time_external(&count_cmd(&o.grep, true, &terms, &o.corpus), o.runs, true);
        let (rn, rt) = time_external(&count_cmd(&o.rg, false, &terms, &o.corpus), o.runs, false);
        rows.push(Row { label: label.clone(), query: q.clone(), hits, index: median(times), grep: gt, rg: rt, agree: gn == hits && rn == hits });
        if gn != hits || rn != hits {
            eprintln!("    MISMATCH: index={hits} grep={gn} rg={rn}");
        }
    }

    // Report.
    let mb = |b: u64| b as f64 / 1e6;
    let avg = |f: &dyn Fn(&Row) -> f64| rows.iter().map(f).sum::<f64>() / rows.len().max(1) as f64;
    let (ai, ag, ar) = (avg(&|r| ms(r.index)), avg(&|r| ms(r.grep)), avg(&|r| ms(r.rg)));

    let mut md = String::new();
    md += &format!("## {}\n\n", o.corpus.file_name().unwrap().to_string_lossy());
    md += &format!("- Corpus: {:.1} MB, {} docs, {} distinct terms\n", mb(corpus_bytes), idx.num_docs(), idx.num_terms());
    md += &format!("- Index: {:.1} MB ({:.0}% of corpus), load {:.0} ms", mb(index_bytes), 100.0 * index_bytes as f64 / corpus_bytes as f64, load_ms);
    if let Some(b) = build_secs {
        md += &format!(", build {:.2} s ({:.0} MB/s)", b, mb(corpus_bytes) / b);
    }
    md += &format!("\n- Machine: {machine}");
    md += &format!("\n- grep: {grep_ver}\n- ripgrep: {rg_ver}\n- Median of {} runs (index: {} runs), warm cache\n\n", o.runs, o.runs.max(1) * 20);
    md += "| Query | Matching docs | Index (µs) | grep (ms) | ripgrep (ms) | Index vs grep | Index vs rg | Counts agree |\n";
    md += "|---|---:|---:|---:|---:|---:|---:|:---:|\n";
    for r in &rows {
        md += &format!(
            "| {} `{}` | {} | {:.1} | {:.1} | {:.1} | {:.0}x | {:.0}x | {} |\n",
            r.label, r.query, r.hits, ms(r.index) * 1e3, ms(r.grep), ms(r.rg),
            ms(r.grep) / ms(r.index).max(1e-6), ms(r.rg) / ms(r.index).max(1e-6),
            if r.agree { "yes" } else { "**NO**" }
        );
    }
    md += &format!("\nAverage per query: index {:.1} µs, grep {ag:.1} ms, ripgrep {ar:.1} ms.\n", ai * 1e3);
    if let Some(b) = build_secs {
        let be = |scan: f64| (b * 1e3 + load_ms) / (scan - ai);
        md += &format!(
            "\n**Break-even:** building and loading the index costs {:.1} s, which pays for itself after about {:.0} queries versus grep and {:.0} versus ripgrep. Every query after that is nearly free.\n",
            b + load_ms / 1e3, be(ag).ceil(), be(ar).ceil()
        );
    }
    println!("{md}");

    fs::create_dir_all(&o.out).unwrap();
    let stem = o.corpus.file_stem().unwrap().to_string_lossy().to_string();
    fs::write(o.out.join(format!("{stem}.md")), &md).unwrap();
    let mut csv = String::from("label,query,matching_docs,index_ms,grep_ms,rg_ms,counts_agree\n");
    for r in &rows {
        csv += &format!("{},{},{},{:.4},{:.2},{:.2},{}\n", r.label, r.query, r.hits, ms(r.index), ms(r.grep), ms(r.rg), r.agree);
    }
    fs::write(o.out.join(format!("{stem}.csv")), csv).unwrap();
    eprintln!("results written to {}/{stem}.{{md,csv}}", o.out.display());

    if rows.iter().any(|r| !r.agree) {
        exit(1);
    }
}
