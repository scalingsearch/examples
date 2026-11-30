// SPDX-License-Identifier: Apache-2.0
// Copyright (C) 2026 scalingsearch

//! A deliberately small search engine for Chapter 1.
//!
//! It implements the three responsibilities every search engine shares:
//!
//! 1. **Ingest and index**: [`build_index`] tokenizes a corpus (one document
//!    per line) and writes an inverted index: term -> postings list.
//! 2. **Query and score**: [`Index::search`] looks up each query term's
//!    postings, intersects them (AND semantics), and scores matches with BM25.
//! 3. **Rank and return**: a bounded min-heap keeps only the top-k results.
//!
//! Everything a production engine adds (segments, skip lists, compression
//! codecs, caching, sharding) is left out on purpose. Later chapters add it.

use std::cmp::{Ordering, Reverse};
use std::collections::{BinaryHeap, HashMap};
use std::fs::File;
use std::hash::{BuildHasherDefault, Hasher};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::path::Path;

const MAGIC: &[u8; 8] = b"MINISRCH";
const VERSION: u32 = 1;

/// BM25 term-frequency saturation parameter.
pub const BM25_K1: f32 = 1.2;
/// BM25 document-length normalization parameter.
pub const BM25_B: f32 = 0.75;

// ---------------------------------------------------------------------------
// Tokenization
// ---------------------------------------------------------------------------

/// Split `text` into lowercase terms, calling `emit` for each one.
///
/// A term is a run of ASCII letters, digits, or underscores: the same
/// definition of a "word" that `grep -w` uses in the C locale. Matching
/// grep's definition is what lets the benchmark verify that both tools
/// return exactly the same documents. Non-ASCII bytes act as separators,
/// which is fine for the ASCII benchmark corpus and wrong for real
/// multilingual text (Chapter 3 covers proper tokenization).
pub fn tokenize(text: &[u8], buf: &mut Vec<u8>, mut emit: impl FnMut(&[u8])) {
    buf.clear();
    for &b in text {
        if b.is_ascii_alphanumeric() || b == b'_' {
            buf.push(b.to_ascii_lowercase());
        } else if !buf.is_empty() {
            emit(buf);
            buf.clear();
        }
    }
    if !buf.is_empty() {
        emit(buf);
        buf.clear();
    }
}

/// Tokenize a query string into distinct terms, preserving first-seen order.
pub fn query_terms(query: &str) -> Vec<Vec<u8>> {
    let mut terms: Vec<Vec<u8>> = Vec::new();
    let mut buf = Vec::new();
    tokenize(query.as_bytes(), &mut buf, |t| {
        if !terms.iter().any(|x| x == t) {
            terms.push(t.to_vec());
        }
    });
    terms
}

// ---------------------------------------------------------------------------
// Variable-length integer encoding (postings compression, in miniature)
// ---------------------------------------------------------------------------

fn write_varint(out: &mut Vec<u8>, mut v: u32) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn read_varint(buf: &[u8], pos: &mut usize) -> u32 {
    let mut v = 0u32;
    let mut shift = 0;
    loop {
        let b = buf[*pos];
        *pos += 1;
        v |= ((b & 0x7f) as u32) << shift;
        if b < 0x80 {
            return v;
        }
        shift += 7;
    }
}

// ---------------------------------------------------------------------------
// A small, fast, non-cryptographic hasher (FxHash) so we stay std-only.
// ---------------------------------------------------------------------------

#[derive(Default, Clone, Copy)]
pub struct FxHasher(u64);

impl Hasher for FxHasher {
    fn write(&mut self, bytes: &[u8]) {
        const K: u64 = 0x51_7c_c1_b7_27_22_0a_95;
        for chunk in bytes.chunks(8) {
            let mut w = [0u8; 8];
            w[..chunk.len()].copy_from_slice(chunk);
            self.0 = (self.0.rotate_left(5) ^ u64::from_le_bytes(w)).wrapping_mul(K);
        }
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<FxHasher>>;

// ---------------------------------------------------------------------------
// 1. Ingest and index
// ---------------------------------------------------------------------------

/// Numbers reported after building an index.
#[derive(Debug, Clone)]
pub struct BuildStats {
    pub docs: u32,
    pub terms: usize,
    pub tokens: u64,
    pub corpus_bytes: u64,
    pub index_bytes: u64,
}

/// One term's postings while the index is being built. Postings are appended
/// in document order, already delta- and varint-encoded, so memory stays
/// close to the final on-disk size.
struct PostingsBuilder {
    df: u32,
    last_doc: u32,
    bytes: Vec<u8>,
}

/// Build an inverted index over `corpus` (one document per line) and write
/// it to `out`.
///
/// On-disk layout (little-endian):
///
/// ```text
/// magic "MINISRCH" | version u32 | num_docs u32 | total_tokens u64
/// doc_lens    [u32; num_docs]     (tokens per document, for BM25)
/// doc_offsets [u64; num_docs]     (byte offset of each line in the corpus)
/// num_terms u32
/// dictionary, sorted by term: term_len u16 | term | df u32 | postings_len u32
/// postings blob, same order: per posting varint(doc delta) varint(tf)
/// ```
pub fn build_index(corpus: &Path, out: &Path) -> io::Result<BuildStats> {
    let mut reader = BufReader::with_capacity(1 << 20, File::open(corpus)?);

    let mut term_ids: FxMap<Box<[u8]>, u32> = FxMap::default();
    let mut postings: Vec<PostingsBuilder> = Vec::new();
    let mut doc_lens: Vec<u32> = Vec::new();
    let mut doc_offsets: Vec<u64> = Vec::new();

    let mut line = Vec::with_capacity(4096);
    let mut tok = Vec::with_capacity(64);
    let mut doc_terms: Vec<u32> = Vec::with_capacity(512);
    let mut offset = 0u64;
    let mut tokens = 0u64;

    loop {
        line.clear();
        let n = reader.read_until(b'\n', &mut line)?;
        if n == 0 {
            break;
        }
        let doc = doc_lens.len() as u32;
        doc_offsets.push(offset);
        offset += n as u64;

        // Map each token to a term id.
        doc_terms.clear();
        tokenize(&line, &mut tok, |t| {
            let id = match term_ids.get(t) {
                Some(&id) => id,
                None => {
                    let id = postings.len() as u32;
                    term_ids.insert(t.into(), id);
                    postings.push(PostingsBuilder { df: 0, last_doc: 0, bytes: Vec::new() });
                    id
                }
            };
            doc_terms.push(id);
        });
        doc_lens.push(doc_terms.len() as u32);
        tokens += doc_terms.len() as u64;

        // Sorting the ids groups repeats, so each run length is the term frequency.
        doc_terms.sort_unstable();
        let mut i = 0;
        while i < doc_terms.len() {
            let id = doc_terms[i];
            let mut j = i + 1;
            while j < doc_terms.len() && doc_terms[j] == id {
                j += 1;
            }
            let p = &mut postings[id as usize];
            write_varint(&mut p.bytes, doc - p.last_doc);
            write_varint(&mut p.bytes, (j - i) as u32);
            p.last_doc = doc;
            p.df += 1;
            i = j;
        }
    }

    // Write terms in sorted order so the dictionary is deterministic.
    let mut sorted: Vec<(Box<[u8]>, u32)> = term_ids.into_iter().collect();
    sorted.sort_unstable_by(|a, b| a.0.cmp(&b.0));

    let mut w = BufWriter::with_capacity(1 << 20, File::create(out)?);
    w.write_all(MAGIC)?;
    w.write_all(&VERSION.to_le_bytes())?;
    w.write_all(&(doc_lens.len() as u32).to_le_bytes())?;
    w.write_all(&tokens.to_le_bytes())?;
    for l in &doc_lens {
        w.write_all(&l.to_le_bytes())?;
    }
    for o in &doc_offsets {
        w.write_all(&o.to_le_bytes())?;
    }
    w.write_all(&(sorted.len() as u32).to_le_bytes())?;
    for (term, id) in &sorted {
        let p = &postings[*id as usize];
        w.write_all(&(term.len() as u16).to_le_bytes())?;
        w.write_all(term)?;
        w.write_all(&p.df.to_le_bytes())?;
        w.write_all(&(p.bytes.len() as u32).to_le_bytes())?;
    }
    for (_, id) in &sorted {
        w.write_all(&postings[*id as usize].bytes)?;
    }
    w.flush()?;
    drop(w);

    Ok(BuildStats {
        docs: doc_lens.len() as u32,
        terms: sorted.len(),
        tokens,
        corpus_bytes: offset,
        index_bytes: std::fs::metadata(out)?.len(),
    })
}

// ---------------------------------------------------------------------------
// 2. Query and score, 3. Rank and return
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct TermInfo {
    df: u32,
    start: usize,
    len: usize,
}

/// An inverted index loaded into memory.
pub struct Index {
    doc_lens: Vec<u32>,
    doc_offsets: Vec<u64>,
    avg_doc_len: f32,
    dict: FxMap<Box<[u8]>, TermInfo>,
    postings: Vec<u8>,
}

/// One ranked result.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    pub doc: u32,
    pub score: f32,
}

/// The answer to a query: how many documents matched, and the best k of them.
#[derive(Debug, Clone)]
pub struct SearchResult {
    pub total_hits: u32,
    pub top: Vec<Hit>,
}

/// Wrapper giving `Hit` a total order by score (ties broken by lower doc id
/// first) so it can live in a `BinaryHeap`.
#[derive(PartialEq)]
struct Ranked(Hit);
impl Eq for Ranked {}
impl Ord for Ranked {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0
            .score
            .total_cmp(&other.0.score)
            .then_with(|| other.0.doc.cmp(&self.0.doc))
    }
}
impl PartialOrd for Ranked {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

struct Cursor<'a> {
    buf: &'a [u8],
    pos: usize,
}
impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        let s = self.buf.get(self.pos..self.pos + n).ok_or_else(|| invalid("truncated index"))?;
        self.pos += n;
        Ok(s)
    }
    fn u16(&mut self) -> io::Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
}

impl Index {
    /// Load an index written by [`build_index`].
    pub fn load(path: &Path) -> io::Result<Index> {
        let mut data = Vec::new();
        File::open(path)?.read_to_end(&mut data)?;
        let mut c = Cursor { buf: &data, pos: 0 };

        if c.take(8)? != MAGIC {
            return Err(invalid("not a minisearch index"));
        }
        if c.u32()? != VERSION {
            return Err(invalid("unsupported index version"));
        }
        let num_docs = c.u32()? as usize;
        let total_tokens = c.u64()?;
        let mut doc_lens = Vec::with_capacity(num_docs);
        for _ in 0..num_docs {
            doc_lens.push(c.u32()?);
        }
        let mut doc_offsets = Vec::with_capacity(num_docs);
        for _ in 0..num_docs {
            doc_offsets.push(c.u64()?);
        }

        let num_terms = c.u32()? as usize;
        let mut entries = Vec::with_capacity(num_terms);
        for _ in 0..num_terms {
            let tl = c.u16()? as usize;
            let term: Box<[u8]> = c.take(tl)?.into();
            let df = c.u32()?;
            let len = c.u32()? as usize;
            entries.push((term, df, len));
        }
        let postings = data[c.pos..].to_vec();

        let mut dict = FxMap::with_capacity_and_hasher(num_terms, Default::default());
        let mut start = 0usize;
        for (term, df, len) in entries {
            dict.insert(term, TermInfo { df, start, len });
            start += len;
        }
        if start != postings.len() {
            return Err(invalid("postings size does not match dictionary"));
        }

        let avg_doc_len = if num_docs == 0 { 0.0 } else { total_tokens as f32 / num_docs as f32 };
        Ok(Index { doc_lens, doc_offsets, avg_doc_len, dict, postings })
    }

    /// Number of documents in the index.
    pub fn num_docs(&self) -> u32 {
        self.doc_lens.len() as u32
    }

    /// Number of distinct terms in the index.
    pub fn num_terms(&self) -> usize {
        self.dict.len()
    }

    /// Byte offset of `doc`'s line in the corpus, for printing results.
    pub fn doc_offset(&self, doc: u32) -> u64 {
        self.doc_offsets[doc as usize]
    }

    /// Document frequency of a term (0 if the term is not in the index).
    pub fn df(&self, term: &[u8]) -> u32 {
        self.dict.get(term).map_or(0, |t| t.df)
    }

    fn idf(&self, df: u32) -> f32 {
        let n = self.num_docs() as f32;
        let df = df as f32;
        (1.0 + (n - df + 0.5) / (df + 0.5)).ln()
    }

    fn bm25(&self, idf: f32, tf: u32, doc: u32) -> f32 {
        let tf = tf as f32;
        let len_norm = 1.0 - BM25_B + BM25_B * (self.doc_lens[doc as usize] as f32 / self.avg_doc_len);
        idf * tf * (BM25_K1 + 1.0) / (tf + BM25_K1 * len_norm)
    }

    /// Decode one term's postings into (doc, BM25 contribution) pairs.
    fn scored_postings(&self, info: TermInfo) -> Vec<(u32, f32)> {
        let idf = self.idf(info.df);
        let buf = &self.postings[info.start..info.start + info.len];
        let mut out = Vec::with_capacity(info.df as usize);
        let (mut pos, mut doc) = (0usize, 0u32);
        while pos < buf.len() {
            doc += read_varint(buf, &mut pos);
            let tf = read_varint(buf, &mut pos);
            out.push((doc, self.bm25(idf, tf, doc)));
        }
        out
    }

    /// Run a conjunctive (AND) query and return the total match count plus
    /// the `k` highest-scoring documents.
    pub fn search(&self, query: &str, k: usize) -> SearchResult {
        let terms = query_terms(query);
        let mut infos = Vec::with_capacity(terms.len());
        for t in &terms {
            match self.dict.get(t.as_slice()) {
                Some(&info) => infos.push(info),
                // AND semantics: one missing term means nothing can match.
                None => return SearchResult { total_hits: 0, top: Vec::new() },
            }
        }
        if infos.is_empty() {
            return SearchResult { total_hits: 0, top: Vec::new() };
        }

        // Start from the rarest term so the candidate set is as small as
        // possible, then intersect with each longer list in turn.
        infos.sort_by_key(|i| i.df);
        let mut candidates = self.scored_postings(infos[0]);
        for &info in &infos[1..] {
            if candidates.is_empty() {
                break;
            }
            let other = self.scored_postings(info);
            let mut merged = Vec::with_capacity(candidates.len());
            let (mut a, mut b) = (0, 0);
            while a < candidates.len() && b < other.len() {
                match candidates[a].0.cmp(&other[b].0) {
                    Ordering::Less => a += 1,
                    Ordering::Greater => b += 1,
                    Ordering::Equal => {
                        merged.push((candidates[a].0, candidates[a].1 + other[b].1));
                        a += 1;
                        b += 1;
                    }
                }
            }
            candidates = merged;
        }

        // Rank and return: a min-heap of size k holds the best results seen.
        let mut heap: BinaryHeap<Reverse<Ranked>> = BinaryHeap::with_capacity(k + 1);
        for &(doc, score) in &candidates {
            heap.push(Reverse(Ranked(Hit { doc, score })));
            if heap.len() > k {
                heap.pop();
            }
        }
        let mut top: Vec<Hit> = heap.into_iter().map(|Reverse(Ranked(h))| h).collect();
        top.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.doc.cmp(&b.doc)));

        SearchResult { total_hits: candidates.len() as u32, top }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(s: &str) -> Vec<String> {
        let mut v = Vec::new();
        let mut buf = Vec::new();
        tokenize(s.as_bytes(), &mut buf, |t| v.push(String::from_utf8(t.to_vec()).unwrap()));
        v
    }

    #[test]
    fn tokenizes_like_grep_word_boundaries() {
        assert_eq!(tokens("Hello, World! foo_bar baz42"), ["hello", "world", "foo_bar", "baz42"]);
        assert_eq!(tokens("  --  "), Vec::<String>::new());
        assert_eq!(tokens("U.S.A."), ["u", "s", "a"]);
    }

    #[test]
    fn varint_round_trips() {
        let mut buf = Vec::new();
        let values = [0u32, 1, 127, 128, 300, 16_384, u32::MAX];
        for &v in &values {
            write_varint(&mut buf, v);
        }
        let mut pos = 0;
        for &v in &values {
            assert_eq!(read_varint(&buf, &mut pos), v);
        }
        assert_eq!(pos, buf.len());
    }

    fn tiny_index() -> (tempdir::Dir, Index) {
        let dir = tempdir::Dir::new();
        let corpus = dir.path().join("corpus.txt");
        std::fs::write(
            &corpus,
            "the quick brown fox\n\
             the lazy dog\n\
             quick quick quick fox\n\
             \n\
             a fox and a dog\n",
        )
        .unwrap();
        let idx = dir.path().join("corpus.idx");
        let stats = build_index(&corpus, &idx).unwrap();
        assert_eq!(stats.docs, 5);
        (dir, Index::load(&idx).unwrap())
    }

    #[test]
    fn counts_and_intersects() {
        let (_d, idx) = tiny_index();
        assert_eq!(idx.search("fox", 10).total_hits, 3);
        assert_eq!(idx.search("dog", 10).total_hits, 2);
        assert_eq!(idx.search("fox dog", 10).total_hits, 1);
        assert_eq!(idx.search("FOX Dog", 10).total_hits, 1);
        assert_eq!(idx.search("fox unicorn", 10).total_hits, 0);
        assert_eq!(idx.search("", 10).total_hits, 0);
    }

    #[test]
    fn bm25_rewards_term_frequency_with_saturation() {
        let (_d, idx) = tiny_index();
        let r = idx.search("quick", 10);
        assert_eq!(r.total_hits, 2);
        // Doc 2 repeats "quick" three times, so it ranks first...
        assert_eq!(r.top[0].doc, 2);
        // ...but not three times higher: BM25 saturates term frequency.
        assert!(r.top[0].score < 3.0 * r.top[1].score);
    }

    #[test]
    fn top_k_is_bounded_and_sorted() {
        let (_d, idx) = tiny_index();
        let r = idx.search("fox", 2);
        assert_eq!(r.total_hits, 3);
        assert_eq!(r.top.len(), 2);
        assert!(r.top[0].score >= r.top[1].score);
    }

    /// Minimal temp-directory helper so tests need no external crates.
    mod tempdir {
        use std::path::{Path, PathBuf};
        pub struct Dir(PathBuf);
        impl Dir {
            pub fn new() -> Dir {
                use std::sync::atomic::{AtomicU32, Ordering};
                static N: AtomicU32 = AtomicU32::new(0);
                let p = std::env::temp_dir().join(format!(
                    "minisearch-test-{}-{}",
                    std::process::id(),
                    N.fetch_add(1, Ordering::Relaxed)
                ));
                std::fs::create_dir_all(&p).unwrap();
                Dir(p)
            }
            pub fn path(&self) -> &Path {
                &self.0
            }
        }
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }
}
