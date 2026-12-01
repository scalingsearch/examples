// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2026 scalingsearch

//! Hierarchical Navigable Small World (HNSW) graphs, from scratch.
//!
//! Chapter 2 builds up to HNSW in three steps, and so does this file:
//!
//! 1. **Exact search** ([`brute_force`]): compare the query with every vector.
//!    Always correct, and linear in the size of the collection.
//! 2. **A navigable graph** ([`Hnsw::search_layer`]): link each vector to a few
//!    near neighbors, then walk greedily toward the query. Each hop moves
//!    closer, so a search touches a tiny fraction of the vectors.
//! 3. **Layers** ([`Hnsw::insert`]): give each vector a random height. The
//!    sparse upper layers act as express lanes that cross the space in a few
//!    long hops; the dense bottom layer refines the answer locally.
//!
//! Neighbor selection uses the diversity heuristic from Malkov and Yashunin
//! (2018): a candidate is linked only if it is closer to the new vector than to
//! any neighbor already chosen. That keeps edges pointing in different
//! directions instead of all into one tight cluster.
//!
//! Left out on purpose: concurrent construction, deletion, quantization, and
//! on-disk layouts. Later chapters cover the storage side.

use std::cmp::{Ordering, Reverse};
use std::collections::BinaryHeap;

// ---------------------------------------------------------------------------
// Vectors and distance
// ---------------------------------------------------------------------------

/// A flat, row-major collection of `f32` vectors of one dimensionality.
#[derive(Clone)]
pub struct Vectors {
    pub dim: usize,
    pub data: Vec<f32>,
}

impl Vectors {
    pub fn new(dim: usize, data: Vec<f32>) -> Vectors {
        assert!(dim > 0 && data.len() % dim == 0, "data length must be a multiple of dim");
        Vectors { dim, data }
    }
    pub fn len(&self) -> usize {
        self.data.len() / self.dim
    }
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
    pub fn get(&self, i: usize) -> &[f32] {
        &self.data[i * self.dim..(i + 1) * self.dim]
    }
}

/// Squared Euclidean distance. Eight independent accumulators let the
/// compiler vectorize the loop with SIMD instructions; no intrinsics needed.
#[inline]
pub fn l2_sq(a: &[f32], b: &[f32]) -> f32 {
    debug_assert_eq!(a.len(), b.len());
    let mut acc = [0f32; 8];
    let chunks = a.len() / 8;
    for c in 0..chunks {
        let (x, y) = (&a[c * 8..c * 8 + 8], &b[c * 8..c * 8 + 8]);
        for j in 0..8 {
            let d = x[j] - y[j];
            acc[j] += d * d;
        }
    }
    let mut sum: f32 = acc.iter().sum();
    for i in chunks * 8..a.len() {
        let d = a[i] - b[i];
        sum += d * d;
    }
    sum
}

/// A vector id paired with its distance to the query, ordered by distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Neighbor {
    pub dist: f32,
    pub id: u32,
}
impl Eq for Neighbor {}
impl Ord for Neighbor {
    fn cmp(&self, other: &Self) -> Ordering {
        self.dist.total_cmp(&other.dist).then(self.id.cmp(&other.id))
    }
}
impl PartialOrd for Neighbor {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

// ---------------------------------------------------------------------------
// 1. Exact search
// ---------------------------------------------------------------------------

/// Exact k-nearest-neighbor search: compute every distance, keep the best k.
/// This is the ground truth that recall is measured against.
pub fn brute_force(base: &Vectors, query: &[f32], k: usize) -> Vec<Neighbor> {
    let mut heap: BinaryHeap<Neighbor> = BinaryHeap::with_capacity(k + 1);
    for i in 0..base.len() {
        let d = l2_sq(query, base.get(i));
        if heap.len() < k {
            heap.push(Neighbor { dist: d, id: i as u32 });
        } else if d < heap.peek().unwrap().dist {
            heap.pop();
            heap.push(Neighbor { dist: d, id: i as u32 });
        }
    }
    heap.into_sorted_vec()
}

/// Fraction of the true k nearest neighbors that an approximate result found.
pub fn recall(truth: &[u32], found: &[u32]) -> f64 {
    if truth.is_empty() {
        return 1.0;
    }
    let hits = found.iter().filter(|id| truth.contains(id)).count();
    hits as f64 / truth.len() as f64
}

// ---------------------------------------------------------------------------
// 2 + 3. The HNSW graph
// ---------------------------------------------------------------------------

/// Construction parameters.
#[derive(Clone, Copy, Debug)]
pub struct Params {
    /// Neighbors per node on the upper layers (the bottom layer gets 2M).
    pub m: usize,
    /// Candidate-list size while inserting. Larger builds a better graph, slower.
    pub ef_construction: usize,
    /// Seed for the random layer assignment, so builds are reproducible.
    pub seed: u64,
}

impl Default for Params {
    fn default() -> Self {
        Params { m: 16, ef_construction: 200, seed: 42 }
    }
}

/// Reusable per-search state: a visited marker per node (reset in O(1) by
/// bumping an epoch) and a count of distance computations, the metric that
/// shows how little of the collection a graph search touches.
pub struct Scratch {
    visited: Vec<u32>,
    epoch: u32,
    pub distances: u64,
}

impl Scratch {
    pub fn new(n: usize) -> Scratch {
        Scratch { visited: vec![0; n], epoch: 0, distances: 0 }
    }
    fn begin(&mut self, n: usize) {
        if self.visited.len() < n {
            self.visited.resize(n, 0);
        }
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            self.visited.fill(0);
            self.epoch = 1;
        }
    }
    /// Mark `id` visited; returns false if it already was.
    fn visit(&mut self, id: u32) -> bool {
        let v = &mut self.visited[id as usize];
        if *v == self.epoch {
            false
        } else {
            *v = self.epoch;
            true
        }
    }
}

/// SplitMix64: small, fast, seedable (the standard library has no RNG).
#[derive(Clone)]
pub struct Rng(pub u64);
impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    /// Uniform in [0, 1).
    pub fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
    /// Standard normal, via the Box-Muller transform.
    pub fn next_gaussian(&mut self) -> f64 {
        let u = self.next_f64().max(f64::MIN_POSITIVE);
        let v = self.next_f64();
        (-2.0 * u.ln()).sqrt() * (2.0 * std::f64::consts::PI * v).cos()
    }
}

/// An HNSW index over a fixed set of vectors.
pub struct Hnsw {
    vectors: Vectors,
    /// `links[node][layer]` = neighbor ids. A node exists on layers 0..=its level.
    links: Vec<Vec<Vec<u32>>>,
    entry: u32,
    max_level: usize,
    params: Params,
    level_mult: f64,
    rng: Rng,
}

impl Hnsw {
    /// Build an index by inserting every vector in order.
    pub fn build(vectors: Vectors, params: Params) -> Hnsw {
        assert!(params.m >= 2, "M must be at least 2");
        let n = vectors.len();
        let mut h = Hnsw {
            vectors,
            links: Vec::with_capacity(n),
            entry: 0,
            max_level: 0,
            params,
            // Level probabilities fall off by a factor of M per layer.
            level_mult: 1.0 / (params.m as f64).ln(),
            rng: Rng(params.seed),
        };
        let mut scratch = Scratch::new(n);
        for id in 0..n as u32 {
            h.insert(id, &mut scratch);
        }
        h
    }

    pub fn len(&self) -> usize {
        self.links.len()
    }
    pub fn is_empty(&self) -> bool {
        self.links.is_empty()
    }
    pub fn max_level(&self) -> usize {
        self.max_level
    }

    /// How many nodes reach each layer (index 0 = bottom layer = every node).
    pub fn layer_sizes(&self) -> Vec<usize> {
        let mut sizes = vec![0; self.max_level + 1];
        for node in &self.links {
            for s in sizes.iter_mut().take(node.len()) {
                *s += 1;
            }
        }
        sizes
    }

    /// Approximate memory used by vectors and graph edges, in bytes.
    pub fn memory_bytes(&self) -> (usize, usize) {
        let vectors = self.vectors.data.len() * 4;
        let edges: usize = self.links.iter().flatten().map(|l| l.len() * 4).sum();
        (vectors, edges)
    }

    fn max_links(&self, layer: usize) -> usize {
        if layer == 0 {
            2 * self.params.m
        } else {
            self.params.m
        }
    }

    fn random_level(&mut self) -> usize {
        let u = self.rng.next_f64().max(1e-12);
        ((-u.ln() * self.level_mult).floor() as usize).min(16)
    }

    /// Greedy best-first search on one layer, starting from `entry` points.
    /// Keeps the `ef` closest nodes found; returns them nearest first.
    ///
    /// The candidate queue is explored nearest-first. The search stops when
    /// the closest unexplored candidate is farther than the worst result
    /// kept: from there, every path leads away from the query.
    pub fn search_layer(&self, query: &[f32], entry: &[Neighbor], ef: usize, layer: usize, s: &mut Scratch) -> Vec<Neighbor> {
        s.begin(self.links.len());
        let mut candidates: BinaryHeap<Reverse<Neighbor>> = BinaryHeap::new();
        let mut results: BinaryHeap<Neighbor> = BinaryHeap::new();
        for &e in entry {
            if s.visit(e.id) {
                candidates.push(Reverse(e));
                results.push(e);
            }
        }
        while let Some(Reverse(c)) = candidates.pop() {
            if results.len() >= ef && c.dist > results.peek().unwrap().dist {
                break;
            }
            for &nb in &self.links[c.id as usize][layer] {
                if !s.visit(nb) {
                    continue;
                }
                let d = l2_sq(query, self.vectors.get(nb as usize));
                s.distances += 1;
                if results.len() < ef || d < results.peek().unwrap().dist {
                    let n = Neighbor { dist: d, id: nb };
                    candidates.push(Reverse(n));
                    results.push(n);
                    if results.len() > ef {
                        results.pop();
                    }
                }
            }
        }
        results.into_sorted_vec()
    }

    /// The diversity heuristic: walk candidates nearest-first and keep one
    /// only if it is closer to the base vector than to every neighbor kept so
    /// far. A candidate that sits "behind" a kept neighbor is reachable
    /// through it, so linking it directly would waste an edge.
    fn select_neighbors(&self, candidates: &[Neighbor], m: usize) -> Vec<u32> {
        let mut kept: Vec<Neighbor> = Vec::with_capacity(m);
        for &c in candidates {
            if kept.len() >= m {
                break;
            }
            let cv = self.vectors.get(c.id as usize);
            if kept.iter().all(|k| l2_sq(cv, self.vectors.get(k.id as usize)) > c.dist) {
                kept.push(c);
            }
        }
        kept.iter().map(|k| k.id).collect()
    }

    /// Insert vector `id`: descend greedily through the layers above its
    /// level, then link it into every layer from its level down to 0.
    fn insert(&mut self, id: u32, s: &mut Scratch) {
        let level = self.random_level();
        self.links.push(vec![Vec::new(); level + 1]);
        if id == 0 {
            self.entry = 0;
            self.max_level = level;
            return;
        }
        let query = self.vectors.get(id as usize).to_vec();

        // Phase 1: one-candidate greedy descent through the express lanes.
        let mut entry = vec![Neighbor { dist: l2_sq(&query, self.vectors.get(self.entry as usize)), id: self.entry }];
        for layer in (level + 1..=self.max_level).rev() {
            entry = self.search_layer(&query, &entry, 1, layer, s);
        }

        // Phase 2: on each shared layer, find ef_construction candidates and
        // link to a diverse subset of them, in both directions.
        for layer in (0..=level.min(self.max_level)).rev() {
            let found = self.search_layer(&query, &entry, self.params.ef_construction, layer, s);
            let neighbors = self.select_neighbors(&found, self.params.m);
            self.links[id as usize][layer] = neighbors.clone();

            let cap = self.max_links(layer);
            for nb in neighbors {
                self.links[nb as usize][layer].push(id);
                if self.links[nb as usize][layer].len() > cap {
                    // Over capacity: re-select the neighbor's links with the
                    // same heuristic, measured from the neighbor itself.
                    let base = self.vectors.get(nb as usize);
                    let mut cands: Vec<Neighbor> = self.links[nb as usize][layer]
                        .iter()
                        .map(|&x| Neighbor { dist: l2_sq(base, self.vectors.get(x as usize)), id: x })
                        .collect();
                    cands.sort_unstable();
                    self.links[nb as usize][layer] = self.select_neighbors(&cands, cap);
                }
            }
            entry = found;
        }

        if level > self.max_level {
            self.max_level = level;
            self.entry = id;
        }
    }

    /// Approximate k-nearest-neighbor search. `ef` (at least k) is the size of
    /// the bottom-layer candidate list: the knob that trades speed for recall.
    pub fn search(&self, query: &[f32], k: usize, ef: usize, s: &mut Scratch) -> Vec<Neighbor> {
        if self.links.is_empty() {
            return Vec::new();
        }
        let mut entry = vec![Neighbor { dist: l2_sq(query, self.vectors.get(self.entry as usize)), id: self.entry }];
        s.distances += 1;
        for layer in (1..=self.max_level).rev() {
            entry = self.search_layer(query, &entry, 1, layer, s);
        }
        let mut found = self.search_layer(query, &entry, ef.max(k), 0, s);
        found.truncate(k);
        found
    }
}

// ---------------------------------------------------------------------------
// Synthetic data
// ---------------------------------------------------------------------------

/// Gaussian clusters: `clusters` random centers in [-1, 1]^dim, and points
/// scattered around them with standard deviation `spread`. Clustered data
/// resembles real embeddings far more than uniform noise does.
pub fn clustered(n: usize, dim: usize, clusters: usize, spread: f32, rng: &mut Rng) -> (Vectors, Vec<f32>) {
    let centers: Vec<f32> = (0..clusters * dim).map(|_| (rng.next_f64() * 2.0 - 1.0) as f32).collect();
    let mut data = Vec::with_capacity(n * dim);
    for _ in 0..n {
        let c = (rng.next_u64() % clusters as u64) as usize;
        for j in 0..dim {
            data.push(centers[c * dim + j] + spread * rng.next_gaussian() as f32);
        }
    }
    (Vectors::new(dim, data), centers)
}

/// More points from the same cluster centers (for queries).
pub fn sample_near(centers: &[f32], dim: usize, n: usize, spread: f32, rng: &mut Rng) -> Vectors {
    let clusters = centers.len() / dim;
    let mut data = Vec::with_capacity(n * dim);
    for _ in 0..n {
        let c = (rng.next_u64() % clusters as u64) as usize;
        for j in 0..dim {
            data.push(centers[c * dim + j] + spread * rng.next_gaussian() as f32);
        }
    }
    Vectors::new(dim, data)
}

/// Read the `.fvecs` format used by the SIFT1M and GIST1M benchmark sets:
/// each vector is a little-endian i32 dimension followed by that many f32s.
pub fn read_fvecs(path: &std::path::Path, limit: Option<usize>) -> std::io::Result<Vectors> {
    let bytes = std::fs::read(path)?;
    let bad = |m: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, m.to_string());
    if bytes.len() < 4 {
        return Err(bad("empty fvecs file"));
    }
    let dim = i32::from_le_bytes(bytes[0..4].try_into().unwrap()) as usize;
    let rec = 4 + dim * 4;
    if dim == 0 || bytes.len() % rec != 0 {
        return Err(bad("file size is not a whole number of vectors"));
    }
    let n = (bytes.len() / rec).min(limit.unwrap_or(usize::MAX));
    let mut data = Vec::with_capacity(n * dim);
    for i in 0..n {
        let r = &bytes[i * rec..(i + 1) * rec];
        if i32::from_le_bytes(r[0..4].try_into().unwrap()) as usize != dim {
            return Err(bad("inconsistent dimensions"));
        }
        data.extend(r[4..].chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())));
    }
    Ok(Vectors::new(dim, data))
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_matches_naive() {
        let a: Vec<f32> = (0..19).map(|i| i as f32 * 0.5).collect();
        let b: Vec<f32> = (0..19).map(|i| (19 - i) as f32 * 0.25).collect();
        let naive: f32 = a.iter().zip(&b).map(|(x, y)| (x - y) * (x - y)).sum();
        assert!((l2_sq(&a, &b) - naive).abs() < 1e-3);
    }

    #[test]
    fn brute_force_is_exact_and_sorted() {
        let v = Vectors::new(1, vec![5.0, 1.0, 9.0, 3.0, 6.0]);
        let r = brute_force(&v, &[4.0], 3);
        let ids: Vec<u32> = r.iter().map(|n| n.id).collect();
        assert_eq!(ids, [0, 3, 4]); // 5.0 (d=1), 3.0 (d=1, tie broken by id), 6.0 (d=4)
        assert!(r.windows(2).all(|w| w[0].dist <= w[1].dist));
    }

    #[test]
    fn layers_shrink_geometrically() {
        let mut rng = Rng(7);
        let (base, _) = clustered(5_000, 8, 10, 0.1, &mut rng);
        let h = Hnsw::build(base, Params { m: 8, ef_construction: 64, seed: 1 });
        let sizes = h.layer_sizes();
        assert_eq!(sizes[0], 5_000);
        assert!(sizes.windows(2).all(|w| w[1] < w[0]), "{sizes:?}");
        assert!(sizes[1] < 5_000 / 4, "layer 1 should hold roughly 1/M of the nodes: {sizes:?}");
    }

    #[test]
    fn degree_never_exceeds_cap() {
        let mut rng = Rng(3);
        let (base, _) = clustered(3_000, 16, 20, 0.2, &mut rng);
        let p = Params { m: 6, ef_construction: 50, seed: 9 };
        let h = Hnsw::build(base, p);
        for node in &h.links {
            for (layer, l) in node.iter().enumerate() {
                assert!(l.len() <= if layer == 0 { 2 * p.m } else { p.m });
            }
        }
    }

    #[test]
    fn high_recall_with_generous_ef() {
        let mut rng = Rng(11);
        let (base, centers) = clustered(10_000, 32, 50, 0.15, &mut rng);
        let queries = sample_near(&centers, 32, 200, 0.15, &mut rng);
        let h = Hnsw::build(base.clone(), Params { m: 16, ef_construction: 200, seed: 5 });
        let mut s = Scratch::new(h.len());
        let mut total = 0.0;
        for q in 0..queries.len() {
            let truth: Vec<u32> = brute_force(&base, queries.get(q), 10).iter().map(|n| n.id).collect();
            let got: Vec<u32> = h.search(queries.get(q), 10, 128, &mut s).iter().map(|n| n.id).collect();
            total += recall(&truth, &got);
        }
        let r = total / queries.len() as f64;
        assert!(r > 0.95, "recall@10 = {r}");
        // And it touched a small fraction of the collection to get there.
        assert!((s.distances as f64 / queries.len() as f64) < 10_000.0 * 0.3);
    }

    #[test]
    fn fvecs_round_trip() {
        let dir = std::env::temp_dir().join(format!("hnsw-fvecs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.fvecs");
        let mut bytes = Vec::new();
        for v in [[1.0f32, 2.0, 3.0], [4.0, 5.0, 6.0]] {
            bytes.extend(3i32.to_le_bytes());
            for x in v {
                bytes.extend(x.to_le_bytes());
            }
        }
        std::fs::write(&p, bytes).unwrap();
        let v = read_fvecs(&p, None).unwrap();
        assert_eq!((v.dim, v.len()), (3, 2));
        assert_eq!(v.get(1), &[4.0, 5.0, 6.0]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
