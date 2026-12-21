//! Usage promotions: spans in which usage counts toward the limits at a fraction of its rate.

use jiff::Timestamp;

/// A span `[start, end)` in Unix seconds in which usage counts `factor` times as much.
pub struct Promotion {
    pub start: i64,
    pub end: i64,
    pub factor: f64,
}

/// To add a promotion, add an entry; nothing else needs to change.
pub const PROMOTIONS: &[Promotion] = &[
    // Holiday 2026 usage promotion, half rate:
    // https://support.claude.com/en/articles/19096155-holiday-2026-usage-promotion
    // 2026-12-21T19:00:00Z (11:00 PT) to 2027-01-04T00:00:00Z (2027-01-03 16:00 PT).
    Promotion {
        start: 1_797_879_600,
        end: 1_799_020_800,
        factor: 0.5,
    },
];

/// The factor usage at `t` counts at: 1.0 outside every promotion.
pub fn factor_at(t: Timestamp) -> f64 {
    let s = t.as_second();
    PROMOTIONS
        .iter()
        .find(|p| s >= p.start && s < p.end)
        .map_or(1.0, |p| p.factor)
}

/// The integral of the factor over `[from, to)` seconds; exactly `to - from` with no promotion in it.
pub fn counted_seconds(from: i64, to: i64) -> f64 {
    let mut total = (to - from) as f64;
    for p in PROMOTIONS {
        let overlap = to.min(p.end) - from.max(p.start);
        if overlap > 0 {
            total -= overlap as f64 * (1.0 - p.factor);
        }
    }
    total
}

/// The promotions' edges strictly inside `(from, to)`, sorted, each once.
pub fn edges(from: i64, to: i64) -> Vec<i64> {
    let mut edges: Vec<i64> = PROMOTIONS
        .iter()
        .flat_map(|p| [p.start, p.end])
        .filter(|&e| e > from && e < to)
        .collect();
    edges.sort_unstable();
    edges.dedup();
    edges
}

/// Whether any promotion overlaps `[from, to)` seconds.
pub fn overlaps(from: i64, to: i64) -> bool {
    PROMOTIONS.iter().any(|p| from < p.end && to > p.start)
}
