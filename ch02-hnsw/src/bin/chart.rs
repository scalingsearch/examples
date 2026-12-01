// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2026 scalingsearch

//! Render the recall-vs-throughput trade-off as SVG (light and dark).
//!
//! ```text
//! chart <results.csv> [--title TEXT] [--note TEXT]
//! ```
//!
//! One line per M; each point is one ef setting. Brute force appears as a
//! single neutral reference point at recall 1.0. Throughput spans orders of
//! magnitude, so the x-axis is logarithmic. Each series has its own color
//! and marker shape so the chart reads in grayscale and for color-vision
//! deficiencies.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::exit;

struct Point { m: usize, ef: usize, recall: f64, qps: f64 }

struct Theme {
    surface: &'static str,
    text: &'static str,
    text2: &'static str,
    grid: &'static str,
    axis: &'static str,
    neutral: &'static str,
    series: [&'static str; 3],
}

// Validated categorical slots 1-3 (blue, orange, aqua), stepped per mode.
const LIGHT: Theme = Theme {
    surface: "#ffffff", text: "#191919", text2: "#666666", grid: "#e7e7e7", axis: "#c2c2c2", neutral: "#8a8a8a",
    series: ["#257de0", "#f47230", "#00b894"],
};
const DARK: Theme = Theme {
    surface: "#191919", text: "#efefef", text2: "#9c9c9c", grid: "#303030", axis: "#474747", neutral: "#8a8a8a",
    series: ["#338ced", "#e76624", "#00a888"],
};

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn fmt_qps(q: f64) -> String {
    if q >= 1e6 { format!("{:.0}M", q / 1e6) } else if q >= 1e3 { format!("{:.0}k", q / 1e3) } else { format!("{q:.0}") }
}

fn marker(i: usize, x: f64, y: f64, fill: &str, ring: &str) -> String {
    let ringed = format!(r#"fill="{fill}" stroke="{ring}" stroke-width="2""#);
    match i % 3 {
        0 => format!(r#"<circle cx="{x:.1}" cy="{y:.1}" r="5.5" {ringed}/>"#),
        1 => format!(r#"<rect x="{:.1}" y="{:.1}" width="10" height="10" rx="1.5" {ringed}/>"#, x - 5.0, y - 5.0),
        _ => format!(r#"<path d="M{x:.1} {:.1} L{:.1} {y:.1} L{x:.1} {:.1} L{:.1} {y:.1} Z" {ringed}/>"#, y - 6.5, x + 6.5, y + 6.5, x - 6.5),
    }
}

fn render(points: &[Point], brute: Option<f64>, t: &Theme, title: &str, note: &str) -> String {
    const W: f64 = 880.0;
    const L: f64 = 84.0;
    const R: f64 = 120.0;
    const TOP: f64 = 128.0;
    const PH: f64 = 340.0;
    let bottom = TOP + PH;
    let h = bottom + 112.0;

    let mut ms: Vec<usize> = points.iter().map(|p| p.m).collect();
    ms.sort_unstable();
    ms.dedup();
    ms.truncate(3); // three validated series; more would need faceting

    let qs = points.iter().map(|p| p.qps).chain(brute);
    let lo = qs.clone().fold(f64::INFINITY, f64::min).log10().floor() as i32;
    let hi = qs.fold(0.0f64, f64::max).log10().ceil() as i32;
    let min_recall = points.iter().map(|p| p.recall).fold(1.0f64, f64::min);
    let y0 = ((min_recall * 10.0).floor() / 10.0).clamp(0.0, 0.9);
    let x = |q: f64| L + (q.log10() - lo as f64) / (hi - lo).max(1) as f64 * (W - L - R);
    let y = |r: f64| bottom - (r - y0) / (1.0 - y0) * PH;

    let font = r#"font-family="system-ui, -apple-system, 'Segoe UI', Helvetica, Arial, sans-serif""#;
    let mut s = String::new();
    let _ = write!(
        s,
        r#"<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- Copyright (C) 2026 scalingsearch -->
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {h}" width="{W}" height="{h}" role="img" aria-labelledby="t d" {font}>
<title id="t">{}</title>
<desc id="d">Line chart of recall at 10 versus queries per second on a log scale, one line per HNSW M setting, with exact brute-force search as a reference point. The numbers are in the table below the chart.</desc>
<rect width="{W}" height="{h}" rx="8" fill="{}"/>
"#,
        esc(title),
        t.surface
    );
    let _ = write!(s, r#"<text x="24" y="38" font-size="18" font-weight="600" fill="{}">{}</text>"#, t.text, esc(title));
    let _ = write!(
        s,
        r#"<text x="24" y="61" font-size="13" fill="{}">Up and to the right is better. Each point is one ef setting (labeled on the middle line).</text>"#,
        t.text2
    );

    // Legend.
    let mut lx = 24.0;
    for (i, m) in ms.iter().enumerate() {
        s += &marker(i, lx + 6.0, 88.0, t.series[i], t.surface);
        let label = format!("HNSW, M = {m}");
        let _ = write!(s, r#"<text x="{:.1}" y="92.5" font-size="13" fill="{}">{label}</text>"#, lx + 18.0, t.text);
        lx += 18.0 + label.len() as f64 * 6.3 + 28.0;
    }
    if brute.is_some() {
        let _ = write!(s, r#"<circle cx="{:.1}" cy="88" r="5" fill="none" stroke="{}" stroke-width="2"/>"#, lx + 6.0, t.neutral);
        let _ = write!(s, r#"<text x="{:.1}" y="92.5" font-size="13" fill="{}">Brute force (exact)</text>"#, lx + 18.0, t.text);
    }

    // Grid: decades on x, recall steps on y.
    for e in lo..=hi {
        let gx = x(10f64.powi(e));
        let _ = write!(s, r#"<line x1="{gx:.1}" y1="{TOP}" x2="{gx:.1}" y2="{bottom}" stroke="{}"/>"#, t.grid);
        let _ = write!(s, r#"<text x="{gx:.1}" y="{:.1}" font-size="12" fill="{}" text-anchor="middle" style="font-variant-numeric: tabular-nums">{}</text>"#, bottom + 20.0, t.text2, fmt_qps(10f64.powi(e)));
    }
    let step = if 1.0 - y0 > 0.35 { 0.1 } else { 0.05 };
    let mut r = y0;
    while r <= 1.0001 {
        let gy = y(r);
        let _ = write!(s, r#"<line x1="{L}" y1="{gy:.1}" x2="{:.1}" y2="{gy:.1}" stroke="{}"/>"#, W - R, t.grid);
        let _ = write!(s, r#"<text x="{:.1}" y="{:.1}" font-size="12" fill="{}" text-anchor="end" style="font-variant-numeric: tabular-nums">{:.0}%</text>"#, L - 10.0, gy + 4.0, t.text2, r * 100.0);
        r += step;
    }
    let _ = write!(s, r#"<line x1="{L}" y1="{bottom}" x2="{:.1}" y2="{bottom}" stroke="{}"/>"#, W - R, t.axis);
    let _ = write!(s, r#"<text x="{:.1}" y="{:.1}" font-size="12" fill="{}" text-anchor="middle">Queries per second, single thread (log scale)</text>"#, L + (W - L - R) / 2.0, bottom + 42.0, t.text2);
    let _ = write!(s, r#"<text x="18" y="{:.1}" font-size="12" fill="{}" text-anchor="middle" transform="rotate(-90 18 {:.1})">Recall@10</text>"#, TOP + PH / 2.0, t.text2, TOP + PH / 2.0);

    // Series: line, markers, end label. ef labels go below-left of each point on
    // the middle series: the curves fall to the right, so that corner is clear.
    let label_series = ms.len() / 2;
    for (i, m) in ms.iter().enumerate() {
        let mut pts: Vec<&Point> = points.iter().filter(|p| p.m == *m).collect();
        pts.sort_by_key(|p| p.ef);
        let path: Vec<String> = pts.iter().enumerate().map(|(j, p)| format!("{}{:.1} {:.1}", if j == 0 { "M" } else { "L" }, x(p.qps), y(p.recall))).collect();
        let _ = write!(s, r#"<path d="{}" fill="none" stroke="{}" stroke-width="2" stroke-linejoin="round"/>"#, path.join(" "), t.series[i]);
        for p in &pts {
            let _ = write!(s, "<g><title>M = {m}, ef = {}: recall {:.1}%, {:.0} QPS</title>{}</g>", p.ef, p.recall * 100.0, p.qps, marker(i, x(p.qps), y(p.recall), t.series[i], t.surface));
            if i == label_series {
                let _ = write!(s, r#"<text x="{:.1}" y="{:.1}" font-size="11" fill="{}" text-anchor="end">ef {}</text>"#, x(p.qps) - 9.0, y(p.recall) + 17.0, t.text2, p.ef);
            }
        }
        // The lowest-ef point is the fastest (rightmost); label the series there.
        if let Some(fast) = pts.first() {
            let _ = write!(s, r#"<text x="{:.1}" y="{:.1}" font-size="12" font-weight="600" fill="{}">M = {m}</text>"#, x(fast.qps) + 12.0, y(fast.recall) + 4.0, t.text);
        }
    }

    // Brute-force reference point.
    if let Some(b) = brute {
        let (bx, by) = (x(b), y(1.0));
        let _ = write!(s, r#"<g><title>Brute force: recall 100%, {b:.0} QPS</title><circle cx="{bx:.1}" cy="{by:.1}" r="5.5" fill="{}" stroke="{}" stroke-width="2"/></g>"#, t.surface, t.neutral);
        let _ = write!(s, r#"<text x="{:.1}" y="{:.1}" font-size="12" fill="{}">Brute force ({} QPS)</text>"#, bx + 12.0, by + 4.0, t.text2, fmt_qps(b));
    }

    // Footnote, wrapped at a sentence boundary.
    let split = note.char_indices().filter(|&(i, c)| c == ' ' && i < 110 && note[..i].ends_with('.')).map(|(i, _)| i).last();
    let lines: Vec<&str> = match split { Some(i) if note.len() > 110 => vec![&note[..i], note[i + 1..].trim()], _ => vec![note] };
    for (k, line) in lines.iter().enumerate() {
        let _ = write!(s, r#"<text x="24" y="{:.1}" font-size="11.5" fill="{}">{}</text>"#, h - 34.0 + 16.0 * k as f64, t.text2, esc(line));
    }
    s += "\n</svg>\n";
    s
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(csv_path) = args.first() else {
        eprintln!("usage: chart <results.csv> [--title TEXT] [--note TEXT]");
        exit(2);
    };
    let mut title = "Recall vs. throughput: HNSW vs. brute-force search".to_string();
    let mut note = "Single-threaded queries. Recall measured against exact brute-force search.".to_string();
    let mut i = 1;
    while i + 1 < args.len() {
        match args[i].as_str() {
            "--title" => title = args[i + 1].clone(),
            "--note" => note = args[i + 1].clone(),
            _ => {}
        }
        i += 2;
    }
    let text = fs::read_to_string(csv_path).unwrap_or_else(|e| { eprintln!("cannot read {csv_path}: {e}"); exit(1) });
    let mut points = Vec::new();
    let mut brute = None;
    for l in text.lines().skip(1).filter(|l| !l.trim().is_empty()) {
        let f: Vec<&str> = l.split(',').collect();
        let num = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok()).unwrap_or_else(|| { eprintln!("bad CSV line: {l}"); exit(1) });
        match f[0] {
            "brute" => brute = Some(num(4)),
            _ => points.push(Point { m: num(1) as usize, ef: num(2) as usize, recall: num(3), qps: num(4) }),
        }
    }
    if points.is_empty() {
        eprintln!("no HNSW rows in {csv_path}");
        exit(1);
    }
    let base = Path::new(csv_path).with_extension("");
    for (suffix, theme) in [("light", &LIGHT), ("dark", &DARK)] {
        let out = format!("{}-{suffix}.svg", base.display());
        fs::write(&out, render(&points, brute, theme, &title, &note)).unwrap();
        eprintln!("wrote {out}");
    }
}
