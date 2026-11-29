//! Prints token totals per model over `~/.claude/projects` (or the directory given as the first
//! argument), then ingests again to show that nothing is counted twice.

use std::path::PathBuf;
use std::time::Instant;

use anyhow::Context;
use claude_usage::jsonl::{Counts, Ingester, totals_by_model};

fn main() -> anyhow::Result<()> {
    let root = match std::env::args_os().nth(1) {
        Some(arg) => PathBuf::from(arg),
        None => PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?)
            .join(".claude/projects"),
    };

    let mut ingester = Ingester::new();
    let started = Instant::now();
    let batch = ingester.ingest(&root)?;
    let elapsed = started.elapsed();

    println!(
        "{:<20} {:>14} {:>14} {:>14} {:>14} {:>16}",
        "model", "input", "output", "cache_write_5m", "cache_write_1h", "cache_read"
    );
    let totals = totals_by_model(&batch.buckets);
    let mut all = Counts::default();
    for (model, c) in &totals {
        print_row(model, c);
        all.add(c);
    }
    print_row("all", &all);
    println!(
        "{} files, {} responses, {} buckets, {} malformed lines, {:.2?}",
        batch.files_read,
        ingester.seen.len(),
        batch.buckets.len(),
        batch.malformed_lines,
        elapsed,
    );

    let again = ingester.ingest(&root)?;
    let new: u64 = again.buckets.iter().map(|b| b.counts.total()).sum();
    println!(
        "second pass: {} files read, {new} new tokens",
        again.files_read
    );
    Ok(())
}

fn print_row(model: &str, c: &Counts) {
    println!(
        "{model:<20} {:>14} {:>14} {:>14} {:>14} {:>16}",
        c.input, c.output, c.cache_write_5m, c.cache_write_1h, c.cache_read
    );
}
