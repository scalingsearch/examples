// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2026 scalingsearch

//! Render benchmark results as a dot plot (SVG, light and dark variants).
//!
//! ```text
//! chart <results.csv> [--title TEXT] [--note TEXT]
//! ```
//!
//! Writes `<results>-light.svg` and `<results>-dark.svg` next to the CSV.
//! Latencies span six orders of magnitude, so the x-axis is logarithmic and
//! the marks are dots, not bars (a bar's length on a log axis depends on an
//! arbitrary baseline). Each tool has its own color *and* shape, so the chart
//! still reads in grayscale print and for color-vision deficiencies.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::exit;

struct Row {
    label: String,
    query: String,
    hits: u64,
    ms: [f64; 3], // index, grep, ripgrep
}

struct Theme {
    surface: &'static str,
    text: &'static str,
    text2: &'static str,
    grid: &'static str,
    axis: &'static str,
    link: &'static str,
    series: [&'static str; 3],
}

// Validated categorical slots 1-3 (blue, orange, aqua), stepped per mode.
const LIGHT: Theme = Theme {
    surface: "#ffffff",
    text: "#191919",
    text2: "#666666",
    grid: "#e7e7e7",
    axis: "#c2c2c2",
    link: "#d6d6d6",
    series: ["#257de0", "#f47230", "#00b894"],
};
const DARK: Theme = Theme {
    surface: "#191919",
    text: "#efefef",
    text2: "#9c9c9c",
    grid: "#303030",
    axis: "#474747",
    link: "#3d3d3d",
    series: ["#338ced", "#e76624", "#00a888"],
};
const NAMES: [&str; 3] = ["Inverted index", "GNU grep", "ripgrep"];

fn fmt_ms(ms: f64) -> String {
    if ms < 0.01 {
        format!("{:.1} µs", ms * 1e3)
    } else if ms < 1.0 {
        format!("{:.0} µs", ms * 1e3)
    } else if ms < 10.0 {
        format!("{:.1} ms", ms)
    } else if ms < 1000.0 {
        format!("{:.0} ms", ms)
    } else {
        format!("{:.1} s", ms / 1e3)
    }
}

fn tick_label(exp: i32) -> String {
    match exp {
        -3 => "1 µs".into(),
        -2 => "10 µs".into(),
        -1 => "100 µs".into(),
        0 => "1 ms".into(),
        1 => "10 ms".into(),
        2 => "100 ms".into(),
        3 => "1 s".into(),
        4 => "10 s".into(),
        5 => "100 s".into(),
        e => format!("1e{e} ms"),
    }
}

fn pretty_label(l: &str) -> String {
    let s = l.replace("rank-", "rank ");
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => s,
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Marker shapes: circle (index), square (grep), diamond (ripgrep), ~10px.
fn marker(i: usize, x: f64, y: f64, fill: &str, ring: &str) -> String {
    let ringed = format!(r#"fill="{fill}" stroke="{ring}" stroke-width="2""#);
    match i {
        0 => format!(r#"<circle cx="{x:.1}" cy="{y:.1}" r="5.5" {ringed}/>"#),
        1 => format!(r#"<rect x="{:.1}" y="{:.1}" width="10" height="10" rx="1.5" {ringed}/>"#, x - 5.0, y - 5.0),
        _ => format!(
            r#"<path d="M{x:.1} {:.1} L{:.1} {y:.1} L{x:.1} {:.1} L{:.1} {y:.1} Z" {ringed}/>"#,
            y - 6.5,
            x + 6.5,
            y + 6.5,
            x - 6.5
        ),
    }
}

fn render(rows: &[Row], t: &Theme, title: &str, note: &str) -> String {
    const W: f64 = 880.0;
    const LEFT: f64 = 232.0;
    const RIGHT: f64 = 40.0;
    const TOP: f64 = 116.0;
    const ROW_H: f64 = 34.0;
    const GROUP_GAP: f64 = 14.0;

    let all = rows.iter().flat_map(|r| r.ms.iter().copied());
    let lo = all.clone().fold(f64::INFINITY, f64::min).log10().floor() as i32;
    let hi = all.fold(0.0f64, f64::max).log10().ceil() as i32;
    let x = |ms: f64| LEFT + (ms.log10() - lo as f64) / (hi - lo) as f64 * (W - LEFT - RIGHT);

    // Row positions, with a gap before the multi-term (AND) queries.
    let mut ys = Vec::new();
    let mut y = TOP + ROW_H / 2.0;
    for (i, r) in rows.iter().enumerate() {
        if i > 0 && r.label.starts_with("AND") && !rows[i - 1].label.starts_with("AND") {
            y += GROUP_GAP;
        }
        ys.push(y);
        y += ROW_H;
    }
    let plot_bottom = y - ROW_H / 2.0 + 12.0;
    let h = plot_bottom + 108.0;

    let font = r#"font-family="system-ui, -apple-system, 'Segoe UI', Helvetica, Arial, sans-serif""#;
    let mut s = String::new();
    let _ = write!(
        s,
        r#"<!-- SPDX-License-Identifier: Apache-2.0 -->
<!-- Copyright (C) 2026 scalingsearch -->
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {h}" width="{W}" height="{h}" role="img" aria-labelledby="t d" {font}>
<title id="t">{}</title>
<desc id="d">Dot plot of median query latency on a log scale for an inverted index, GNU grep, and ripgrep across {} queries. Full numbers are in the table below the chart.</desc>
<rect width="{W}" height="{h}" rx="8" fill="{}"/>
"#,
        esc(title),
        rows.len(),
        t.surface
    );

    // Title and subtitle.
    let _ = write!(s, r#"<text x="24" y="38" font-size="18" font-weight="600" fill="{}">{}</text>"#, t.text, esc(title));
    let _ = write!(
        s,
        r#"<text x="24" y="61" font-size="13" fill="{}">Median latency per query, log scale. Lower is better. All three tools return the same matches.</text>"#,
        t.text2
    );

    // Legend (shape + color + name).
    let mut lx = 24.0;
    for i in 0..3 {
        s += &marker(i, lx + 6.0, 88.0, t.series[i], t.surface);
        let _ = write!(s, r#"<text x="{:.1}" y="92.5" font-size="13" fill="{}">{}</text>"#, lx + 18.0, t.text, NAMES[i]);
        lx += 18.0 + NAMES[i].len() as f64 * 6.3 + 28.0;
    }

    // Decade gridlines and tick labels.
    for e in lo..=hi {
        let gx = x(10f64.powi(e));
        let _ = write!(s, r#"<line x1="{gx:.1}" y1="{TOP}" x2="{gx:.1}" y2="{plot_bottom:.1}" stroke="{}" stroke-width="1"/>"#, t.grid);
        let _ = write!(
            s,
            r#"<text x="{gx:.1}" y="{:.1}" font-size="12" fill="{}" text-anchor="middle" style="font-variant-numeric: tabular-nums">{}</text>"#,
            plot_bottom + 20.0,
            t.text2,
            tick_label(e)
        );
    }
    let _ = write!(s, r#"<line x1="{LEFT}" y1="{plot_bottom:.1}" x2="{:.1}" y2="{plot_bottom:.1}" stroke="{}" stroke-width="1"/>"#, W - RIGHT, t.axis);

    // Pick the row with the widest gap between the index and the fastest scanner
    // for selective direct value labels.
    let star = (0..rows.len())
        .max_by(|&a, &b| {
            let g = |r: &Row| r.ms[1].min(r.ms[2]) / r.ms[0];
            g(&rows[a]).total_cmp(&g(&rows[b]))
        })
        .unwrap_or(0);

    for (r, &cy) in rows.iter().zip(&ys) {
        let _ = write!(
            s,
            r#"<text x="{:.1}" y="{:.1}" font-size="13" fill="{}" text-anchor="end">{}</text>"#,
            LEFT - 14.0,
            cy + 4.5,
            t.text,
            esc(&pretty_label(&r.label))
        );
        // Link line from fastest to slowest tool: the gap is the story.
        let (mn, mx) = (r.ms.iter().copied().fold(f64::INFINITY, f64::min), r.ms.iter().copied().fold(0.0, f64::max));
        let _ = write!(s, r#"<line x1="{:.1}" y1="{cy:.1}" x2="{:.1}" y2="{cy:.1}" stroke="{}" stroke-width="2" stroke-linecap="round"/>"#, x(mn), x(mx), t.link);
        // grep and ripgrep often land within a marker's width of each other;
        // nudge them apart vertically so neither hides the other.
        let close = (x(r.ms[1]) - x(r.ms[2])).abs() < 14.0;
        let dy = |i: usize| if close && i > 0 { if i == 1 { -5.5 } else { 5.5 } } else { 0.0 };
        // Draw scanners first so the index dot sits on top where they touch.
        for i in [2usize, 1, 0] {
            let _ = write!(
                s,
                "<g><title>{} ({}) · {}: {} ({} matching docs)</title>{}</g>",
                esc(&pretty_label(&r.label)),
                esc(&r.query),
                NAMES[i],
                fmt_ms(r.ms[i]),
                r.hits,
                marker(i, x(r.ms[i]), cy + dy(i), t.series[i], t.surface)
            );
        }
    }

    // Selective direct labels on the starred row.
    {
        let r = &rows[star];
        let cy = ys[star];
        let _ = write!(
            s,
            r#"<text x="{:.1}" y="{:.1}" font-size="12" font-weight="600" fill="{}">{}</text>"#,
            x(r.ms[0]) + 11.0,
            cy - 9.0,
            t.text,
            fmt_ms(r.ms[0])
        );
        let (a, b) = (r.ms[1].min(r.ms[2]), r.ms[1].max(r.ms[2]));
        let scan = format!("{}–{}", fmt_ms(a).trim_end_matches(" ms").trim_end_matches(" s"), fmt_ms(b));
        let _ = write!(
            s,
            r#"<text x="{:.1}" y="{:.1}" font-size="12" font-weight="600" fill="{}">{}</text>"#,
            x(b) + 13.0,
            cy + 4.5,
            t.text,
            scan
        );
    }

    // Axis title and footnote.
    let _ = write!(
        s,
        r#"<text x="{:.1}" y="{:.1}" font-size="12" fill="{}" text-anchor="middle">Median query latency (log scale)</text>"#,
        LEFT + (W - LEFT - RIGHT) / 2.0,
        plot_bottom + 42.0,
        t.text2
    );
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
    let mut title = "Query latency: inverted index vs. grep vs. ripgrep".to_string();
    let mut note = "Index timed in-process with the index loaded; grep and ripgrep timed as processes. Warm cache.".to_string();
    let mut i = 1;
    while i + 1 < args.len() {
        match args[i].as_str() {
            "--title" => title = args[i + 1].clone(),
            "--note" => note = args[i + 1].clone(),
            _ => {}
        }
        i += 2;
    }

    let text = fs::read_to_string(csv_path).unwrap_or_else(|e| {
        eprintln!("cannot read {csv_path}: {e}");
        exit(1)
    });
    let rows: Vec<Row> = text
        .lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let f: Vec<&str> = l.split(',').collect();
            let num = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok()).unwrap_or_else(|| {
                eprintln!("bad CSV line: {l}");
                exit(1)
            });
            // Clamp to 0.1 µs so a sub-resolution timing still has a log position.
            Row {
                label: f[0].to_string(),
                query: f[1].to_string(),
                hits: num(2) as u64,
                ms: [num(3).max(1e-4), num(4).max(1e-4), num(5).max(1e-4)],
            }
        })
        .collect();
    if rows.is_empty() {
        eprintln!("no rows in {csv_path}");
        exit(1);
    }

    let base = Path::new(csv_path).with_extension("");
    for (suffix, theme) in [("light", &LIGHT), ("dark", &DARK)] {
        let out = format!("{}-{suffix}.svg", base.display());
        fs::write(&out, render(&rows, theme, &title, &note)).unwrap();
        eprintln!("wrote {out}");
    }
}
