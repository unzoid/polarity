//! Fast standalone evaluation CLI for Polarity Smart Search (`SPEC_V2.md §5`).
//!
//! Compiles with ZERO `axum` / `server` dependencies:
//!   cargo run --release -p polar-index --bin polar-search-eval -- \
//!     --index path/to/polar-search-v2.bin \
//!     --queries scripts/smart-search/eval_queries.jsonl \
//!     --top-k 20 \
//!     --out eval_results.jsonl
//!
//! Also supports `--dump-query-vecs <queries.txt> --out <vecs.json>` for Python-vs-Rust
//! Tier 2B `< 1e-3` cosine parity verification.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::PathBuf;
use std::time::Instant;

use polar_index::{SmartSearchIndex, SmartSearchRequest};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
struct QueryRow {
    #[serde(alias = "id")]
    qid: String,
    query: String,
    #[serde(default)]
    #[allow(dead_code)]
    archetype: Option<String>,
}

#[derive(Serialize)]
struct MetaLine {
    _meta: bool,
    version: u32,
    encoder_kind: u16,
    n_docs: usize,
    load_ms: f64,
    rss_mb: f64,
    index_bytes: u64,
}

#[derive(Serialize)]
struct EvalHitOut {
    id: String,
    title: String,
    media_type: String,
    year: u16,
    score: f32,
    exact_title: bool,
    match_reasons: Vec<String>,
    tones: HashMap<String, f32>,
}

#[derive(Serialize)]
struct EvalNeighborOut {
    id: String,
    title: String,
    media_type: String,
    year: u16,
    score: f32,
    match_reasons: Vec<String>,
}

#[derive(Serialize)]
struct EvalQueryOut {
    qid: String,
    query: String,
    intent: String,
    confidence: f32,
    should_fetch_live_text: bool,
    mode: String,
    corrected_title: Option<String>,
    disambiguation_query: Option<String>,
    signals: Vec<String>,
    elapsed_ms: f32,
    hits: Vec<EvalHitOut>,
    neighbors: Vec<EvalNeighborOut>,
}

fn current_rss_mb() -> f64 {
    #[cfg(target_os = "windows")]
    {
        #[repr(C)]
        struct ProcessMemoryCounters {
            cb: u32,
            page_fault_count: u32,
            peak_working_set_size: usize,
            working_set_size: usize,
            quota_peak_paged_pool_usage: usize,
            quota_paged_pool_usage: usize,
            quota_peak_non_paged_pool_usage: usize,
            quota_non_paged_pool_usage: usize,
            pagefile_usage: usize,
            peak_pagefile_usage: usize,
        }
        #[link(name = "psapi")]
        extern "system" {
            fn GetProcessMemoryInfo(
                process: *mut std::ffi::c_void,
                ppsmem_counters: *mut ProcessMemoryCounters,
                cb: u32,
            ) -> i32;
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> *mut std::ffi::c_void;
        }
        let mut pmc = ProcessMemoryCounters {
            cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
            page_fault_count: 0,
            peak_working_set_size: 0,
            working_set_size: 0,
            quota_peak_paged_pool_usage: 0,
            quota_paged_pool_usage: 0,
            quota_peak_non_paged_pool_usage: 0,
            quota_non_paged_pool_usage: 0,
            pagefile_usage: 0,
            peak_pagefile_usage: 0,
        };
        // SAFETY: Standard Win32 GetProcessMemoryInfo on current process handle.
        let ok = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, pmc.cb) };
        if ok != 0 {
            return (pmc.working_set_size as f64) / (1024.0 * 1024.0);
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(s) = std::fs::read_to_string("/proc/self/statm") {
            if let Some(pages) = s.split_whitespace().nth(1).and_then(|v| v.parse::<f64>().ok()) {
                return (pages * 4096.0) / (1024.0 * 1024.0);
            }
        }
    }
    0.0
}

fn usage() -> ! {
    eprintln!(
        "Usage:\n  polar-search-eval --index <path.bin> --queries <eval_queries.jsonl> [--top-k 20] [--out <results.jsonl>]\n  polar-search-eval --index <path.bin> --dump-query-vecs <queries.txt> --out <vecs.json>"
    );
    std::process::exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut index_path: Option<PathBuf> = None;
    let mut queries_path: Option<PathBuf> = None;
    let mut dump_vecs_path: Option<PathBuf> = None;
    let mut out_path: Option<PathBuf> = None;
    let mut top_k: usize = 20;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--index" => {
                i += 1;
                index_path = args.get(i).map(PathBuf::from);
            }
            "--queries" => {
                i += 1;
                queries_path = args.get(i).map(PathBuf::from);
            }
            "--dump-query-vecs" => {
                i += 1;
                dump_vecs_path = args.get(i).map(PathBuf::from);
            }
            "--out" => {
                i += 1;
                out_path = args.get(i).map(PathBuf::from);
            }
            "--top-k" => {
                i += 1;
                top_k = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(20);
            }
            "--v1" => {
                // Auto-detected from PSRC header; accepted for CLI compatibility.
            }
            "-h" | "--help" => usage(),
            other => {
                eprintln!("Unknown argument: {other}");
                usage();
            }
        }
        i += 1;
    }

    let Some(idx_path) = index_path else { usage() };
    let t_load = Instant::now();
    let bytes = std::fs::read(&idx_path).unwrap_or_else(|e| {
        eprintln!("Failed to read {}: {e}", idx_path.display());
        std::process::exit(1);
    });
    let index_bytes = bytes.len() as u64;
    let idx = SmartSearchIndex::from_bytes(&bytes).unwrap_or_else(|e| {
        eprintln!("Failed to parse {}: {e}", idx_path.display());
        std::process::exit(1);
    });
    drop(bytes);
    let load_ms = t_load.elapsed().as_secs_f64() * 1000.0;
    let rss_mb = current_rss_mb();

    // Mode 1: --dump-query-vecs (for exact Python-vs-Rust Tier 2B cosine parity check)
    if let Some(qfile) = dump_vecs_path {
        let reader = BufReader::new(File::open(&qfile).expect("open queries file"));
        let mut results: Vec<serde_json::Value> = Vec::new();
        for line in reader.lines() {
            let line = line.expect("read line");
            let q = line.trim();
            if q.is_empty() {
                continue;
            }
            let vec = idx.encode_query_vec(q);
            results.push(serde_json::json!({ "query": q, "vec": vec }));
        }
        let payload = serde_json::json!({
            "version": idx.version(),
            "encoder_kind": idx.encoder_kind(),
            "n_docs": idx.len(),
            "queries": results,
        });
        let json_str = serde_json::to_string(&payload).expect("serialize vecs");
        if let Some(op) = out_path {
            std::fs::write(&op, json_str).expect("write vecs out");
        } else {
            println!("{json_str}");
        }
        return;
    }

    // Mode 2: Batch eval over eval_queries.jsonl
    let Some(qpath) = queries_path else { usage() };
    let reader = BufReader::new(File::open(&qpath).unwrap_or_else(|e| {
        eprintln!("Failed to open {}: {e}", qpath.display());
        std::process::exit(1);
    }));

    let mut writer: Box<dyn Write> = match out_path {
        Some(op) => Box::new(BufWriter::new(File::create(&op).expect("create out file"))),
        None => Box::new(BufWriter::new(std::io::stdout())),
    };

    let meta = MetaLine {
        _meta: true,
        version: idx.version(),
        encoder_kind: idx.encoder_kind(),
        n_docs: idx.len(),
        load_ms: (load_ms * 100.0).round() / 100.0,
        rss_mb: (rss_mb * 100.0).round() / 100.0,
        index_bytes,
    };
    writeln!(writer, "{}", serde_json::to_string(&meta).unwrap()).unwrap();

    for line in reader.lines() {
        let line = line.expect("read query line");
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let row: QueryRow = serde_json::from_str(trimmed).unwrap_or_else(|e| {
            eprintln!("Invalid JSONL row: {e}\n  {trimmed}");
            std::process::exit(1);
        });
        let req = SmartSearchRequest::simple(&row.query, top_k);
        let out = idx.search_request(&req);
        let hits = out
            .hits
            .into_iter()
            .map(|h| {
                let tones = idx.hit_tones(&h.id);
                EvalHitOut {
                    id: h.id,
                    title: h.title,
                    media_type: h.media_type,
                    year: h.year,
                    score: (h.score * 10000.0).round() / 10000.0,
                    exact_title: h.exact_title,
                    match_reasons: h.match_reasons,
                    tones,
                }
            })
            .collect();
        let neighbors = out
            .neighbors
            .into_iter()
            .map(|n| EvalNeighborOut {
                id: n.id,
                title: n.title,
                media_type: n.media_type,
                year: n.year,
                score: (n.score * 10000.0).round() / 10000.0,
                match_reasons: n.match_reasons,
            })
            .collect();
        let rec = EvalQueryOut {
            qid: row.qid,
            query: row.query,
            intent: out.intent.kind_str().to_string(),
            confidence: (out.confidence * 10000.0).round() / 10000.0,
            should_fetch_live_text: out.should_fetch_live_text,
            mode: out.mode,
            corrected_title: out.corrected_title,
            disambiguation_query: out.disambiguation_query,
            signals: out.signals.into_iter().map(|s| s.id).collect(),
            elapsed_ms: (out.elapsed_ms * 100.0).round() / 100.0,
            hits,
            neighbors,
        };
        writeln!(writer, "{}", serde_json::to_string(&rec).unwrap()).unwrap();
    }
    writer.flush().unwrap();
}
