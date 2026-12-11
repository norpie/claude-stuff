//! Limit resets used inside a window (support article 17007452), found in the readings.

use claude_usage::api::{Breakdown, BreakdownRow, Limit, LimitKind, ScopedShare, Snapshot};
use claude_usage::daemon::{self, HISTORY};
use claude_usage::jsonl::{Bucket, Counts};
use claude_usage::predict::backtest::shown_percent;
use claude_usage::predict::{
    Forecast, Forecasts, LimitForecast, Method, Params, Projection, ResetKind, Scope, Weights,
    detect_resets, forecast_limits, share_reading,
};
use claude_usage::store::Store;
use jiff::{SignedDuration, Timestamp};

const HOUR: i64 = 3600;
const WEEK_H: i64 = 168;
const OPUS: &str = "claude-opus-5-5";
const FABLE: &str = "claude-fable-5-2";
/// Percent of `weekly_all` per dollar at list price, for every model.
const SCALE: f64 = 0.1;
/// Fable's limit is half of the weekly one.
const FABLE_ALLOWANCE: f64 = 50.0;

fn reset() -> Timestamp {
    "2026-12-02T23:00:00Z".parse().unwrap()
}

fn at(h: f64) -> Timestamp {
    let start = reset().as_second() - WEEK_H * HOUR;
    Timestamp::from_second(start + (h * HOUR as f64).round() as i64).unwrap()
}

fn hours(t: Timestamp) -> f64 {
    (t.as_second() - at(0.0).as_second()) as f64 / HOUR as f64
}

/// Ten-minute buckets over `[from, to)` hours, each model at `rate(h)` dollars an hour at list
/// price.
fn usage(from: i64, to: i64, rate: impl Fn(f64) -> Vec<(&'static str, f64)>) -> Vec<Bucket> {
    let w = Weights::limits();
    let mut out = Vec::new();
    for step in from * 6..to * 6 {
        let h = step as f64 / 6.0;
        for (model, dollars) in rate(h) {
            let per_token = w.price(model) / 1e6;
            out.push(Bucket {
                minute: at(h),
                model: model.into(),
                counts: Counts {
                    input: (dollars / 6.0 / per_token).round() as u64,
                    ..Counts::default()
                },
            });
        }
    }
    out
}

/// Percent from the buckets before `t` that `counts` keeps, at `SCALE`.
fn percent(buckets: &[Bucket], t: f64, counts: impl Fn(&Bucket) -> bool) -> f64 {
    let w = Weights::limits();
    SCALE
        * buckets
            .iter()
            .filter(|b| b.minute >= at(0.0) && b.minute < at(t) && counts(b))
            .map(|b| w.weigh(&b.model, &b.counts))
            .sum::<f64>()
}

/// A whole-percent reading, as the API gives them.
fn whole(p: f64) -> f64 {
    shown_percent(p - 1e-3)
}

/// A reset time a little off the minute, as the API gives them (about half a second either way).
fn jittered(h: f64, salt: i64) -> Timestamp {
    reset() + SignedDuration::from_millis(((h * 7.0) as i64 + salt) % 9 * 110 - 440)
}

fn limit(kind: LimitKind, model: Option<&str>, percent: f64, resets_at: Timestamp) -> Limit {
    Limit {
        kind,
        group: Some("weekly".into()),
        label: model.map_or("All models".into(), |m| format!("{m} only")),
        model: model.map(Into::into),
        percent,
        resets_at: Some(resets_at),
        severity: None,
        active: false,
    }
}

/// A reading at `h` hours with `weekly_all`, the Fable limit and Fable's share of the weekly limit,
/// shaped like the live responses: a breakdown and the scoped shares.
fn snapshot(h: f64, weekly: f64, fable_share: f64, fable_limit: f64) -> Snapshot {
    let weekly = whole(weekly);
    Snapshot {
        fetched_at: at(h) + SignedDuration::from_millis(248),
        limits: vec![
            limit(LimitKind::WeeklyAll, None, weekly, jittered(h, 0)),
            limit(
                LimitKind::WeeklyScoped,
                Some("Fable"),
                whole(fable_limit),
                jittered(h, 1),
            ),
        ],
        breakdown: Some(Breakdown {
            as_of: None,
            window_started_at: Some(at(0.0)),
            rows: ["claude_code", "chat", "cowork", "other"]
                .iter()
                .map(|k| BreakdownRow {
                    key: k.to_string(),
                    display_name: None,
                    percent: None,
                    percent_of_limit: Some(if *k == "claude_code" { weekly } else { 0.0 }),
                })
                .collect(),
        }),
        scoped_shares: vec![ScopedShare {
            kind: LimitKind::WeeklyScoped,
            model: Some("Fable".into()),
            used_percent_of_weekly: Some(whole(fable_share)),
            allowance_percent_of_weekly: Some(FABLE_ALLOWANCE),
        }],
    }
}

fn is_fable(b: &Bucket) -> bool {
    b.model.contains("fable")
}

fn run(now: f64, snapshots: &[Snapshot], buckets: &[Bucket]) -> Forecasts {
    let shares: Vec<_> = snapshots.iter().filter_map(share_reading).collect();
    forecast_limits(
        at(now),
        snapshots,
        &shares,
        buckets,
        Some(at(-3.0 * WEEK_H as f64)),
        &Weights::limits(),
        &Params::default(),
    )
}

fn projected(l: &LimitForecast) -> Projection {
    match &l.forecast {
        Some(Forecast::Projected(p)) => p.clone(),
        other => panic!("{:?} isn't projected: {other:?}", l.kind),
    }
}

fn scale(p: &Projection) -> f64 {
    p.calibration.as_ref().expect("calibrated").scale
}

fn near(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

/// The support article's example: `weekly_all` at 80%, 50 of it Fable (blocked at its 100%) and
/// 30 the rest. Three past weeks and this one run $3 of Opus and $5 of Fable an hour; Fable
/// blocks at 100 h, Opus goes on alone, and at 104.5 h a Fable reset leaves the rest. Both models
/// run again from 105 h.
struct FableReset {
    buckets: Vec<Bucket>,
    snapshots: Vec<Snapshot>,
}

const BLOCK_H: f64 = 100.0;
const RESET_H: f64 = 104.5;

impl FableReset {
    fn new(now: f64) -> Self {
        let buckets = usage(-3 * WEEK_H, now.ceil() as i64, |h| {
            if (BLOCK_H..105.0).contains(&h) {
                vec![(OPUS, 3.0)]
            } else {
                vec![(OPUS, 3.0), (FABLE, 5.0)]
            }
        });
        let counted = |b: &Bucket| !is_fable(b) || b.minute >= at(RESET_H) || b.minute < at(0.0);
        let snapshots = (1..=now.floor() as i64)
            .map(|h| {
                let h = h as f64;
                let (weekly, share) = if h < RESET_H {
                    (
                        percent(&buckets, h, |_| true),
                        percent(&buckets, h, is_fable),
                    )
                } else {
                    (
                        percent(&buckets, h, counted),
                        percent(&buckets, h, |b| is_fable(b) && counted(b)),
                    )
                };
                snapshot(h, weekly, share, share * 100.0 / FABLE_ALLOWANCE)
            })
            .collect();
        Self { buckets, snapshots }
    }

    fn truth(&self, t: f64) -> f64 {
        percent(&self.buckets, t, |b| {
            !is_fable(b) || b.minute >= at(RESET_H)
        })
    }
}

#[test]
fn a_fable_reset_at_80_keeps_the_scale_and_factor_and_goes_on_from_30() {
    let now = 110.0;
    let world = FableReset::new(now);
    let before = world
        .snapshots
        .iter()
        .find(|s| hours(s.fetched_at).round() == 104.0)
        .unwrap();
    assert_eq!(before.limits[0].percent, 82.0);
    assert_eq!(before.limits[1].percent, 100.0);

    let events = detect_resets(&world.snapshots);
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].kind, ResetKind::Model("fable".into()));
    assert!(!events[0].ambiguous);
    assert!(near(hours(events[0].at), RESET_H, 0.01), "{events:?}");

    let f = run(now, &world.snapshots, &world.buckets);
    assert_eq!(f.factors.len(), 1);
    assert!(near(f.factors[0].factor, 1.0, 0.05), "{:?}", f.factors);

    let weekly = &f.limits[0];
    let p = projected(weekly);
    assert!(near(scale(&p), SCALE, 0.003), "{p:?}");
    assert!(near(p.current, world.truth(now), 1.0), "{p:?}");
    assert_eq!(weekly.resets.len(), 1);
    assert_eq!(weekly.resets[0].zeroed, Scope::Model("fable".into()));
    // The block is lifted, so decision 9's exclusion has ended.
    assert!(weekly.excluded.is_empty());
    assert_eq!(p.excluded_until, None);
    assert!(p.elsewhere < 1.5, "{p:?}");

    let fable = &f.limits[1];
    let q = projected(fable);
    assert!(near(scale(&q), 2.0 * SCALE, 0.01), "{q:?}");
    let fable_now = 2.0
        * percent(&world.buckets, now, |b| {
            is_fable(b) && b.minute >= at(RESET_H)
        });
    assert!(near(q.current, fable_now, 1.0), "{q:?} against {fable_now}");
    assert_eq!(fable.resets.len(), 1);
    assert_eq!(fable.resets[0].zeroed, Scope::All);
}

#[test]
fn a_fable_reset_seen_in_stored_readings_gives_the_live_forecast() {
    let now = 110.0;
    let world = FableReset::new(now + 5.0);
    let live: Vec<Snapshot> = world
        .snapshots
        .iter()
        .filter(|s| s.fetched_at <= at(now))
        .cloned()
        .collect();
    let buckets: Vec<Bucket> = world
        .buckets
        .iter()
        .filter(|b| b.minute < at(now))
        .cloned()
        .collect();
    // Readings after `now` change nothing.
    assert_eq!(
        run(now, &world.snapshots, &buckets),
        run(now, &live, &buckets)
    );

    // Through the store, as the daemon reads them back.
    let mut store = Store::open_in_memory().unwrap();
    for s in &world.snapshots {
        store.insert(s).unwrap();
    }
    let stored = store
        .snapshots(at(now).checked_sub(HISTORY).unwrap(), at(now))
        .unwrap();
    let latest = stored.last().unwrap().clone();
    let coverage = Some(at(-3.0 * WEEK_H as f64));
    let (mut e1, mut e2) = (Vec::new(), Vec::new());
    let from_store = daemon::forecasts(at(now), &latest, &stored, &buckets, coverage, &mut e1);
    let from_memory = daemon::forecasts(at(now), &latest, &live, &buckets, coverage, &mut e2);
    assert_eq!(from_store, from_memory);
    assert!(e1.is_empty(), "{e1:?}");
    let weekly = &from_store.resets["weekly_all"];
    assert_eq!(weekly.len(), 1);
    assert_eq!(weekly[0].kind, "model");
    assert_eq!(weekly[0].model.as_deref(), Some("fable"));
    assert_eq!(weekly[0].zeroed, "fable");
    assert_eq!((weekly[0].from, weekly[0].to), (82.0, 32.0));
    let fable = &from_store.resets["weekly_scoped:Fable"];
    assert_eq!(fable[0].zeroed, "all");
    assert_eq!((fable[0].from, fable[0].to), (100.0, 0.0));
}

/// Three past weeks of $10 of Opus an hour (1% an hour). This week $20 an hour until `RESET`,
/// when a weekly reset at 82% puts it back to zero, then $5 an hour.
const WEEKLY_RESET_H: f64 = 41.5;

fn weekly_reset(now: f64, fable_used: bool) -> (Vec<Bucket>, Vec<Snapshot>) {
    let buckets = usage(-3 * WEEK_H, now.ceil() as i64, |h| {
        let opus = if h < 0.0 {
            10.0
        } else if h < WEEKLY_RESET_H {
            20.0
        } else {
            5.0
        };
        match fable_used {
            true if (0.0..WEEKLY_RESET_H).contains(&h) => vec![(OPUS, opus - 2.0), (FABLE, 2.0)],
            _ => vec![(OPUS, opus)],
        }
    });
    let snapshots = (1..=now.floor() as i64)
        .map(|h| {
            let h = h as f64;
            let since = |b: &Bucket| h < WEEKLY_RESET_H || b.minute >= at(WEEKLY_RESET_H);
            let weekly = percent(&buckets, h, since);
            let share = percent(&buckets, h, |b| is_fable(b) && since(b));
            snapshot(h, weekly, share, share * 100.0 / FABLE_ALLOWANCE)
        })
        .collect();
    (buckets, snapshots)
}

#[test]
fn a_weekly_reset_restarts_the_current_and_keeps_the_expected_use() {
    let now = 60.0;
    let (buckets, snapshots) = weekly_reset(now, false);
    assert_eq!(snapshots[40].limits[0].percent, 82.0);
    let events = detect_resets(&snapshots);
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].kind, ResetKind::Weekly);

    let f = run(now, &snapshots, &buckets);
    let weekly = &f.limits[0];
    assert_eq!(weekly.resets.len(), 1);
    assert_eq!(weekly.resets[0].zeroed, Scope::All);
    let p = projected(weekly);
    assert!(near(scale(&p), SCALE, 0.003), "{p:?}");
    let since_reset = SCALE * 5.0 * (now - WEEKLY_RESET_H);
    assert!(near(p.current, since_reset, 1.0), "{p:?}");
    let pace = p.pace_per_hour.unwrap();
    assert!(near(pace, SCALE * 5.0, 0.05), "{pace}");

    // The reset gives the percent back, not the demand: the same tokens without it project the
    // same use to come, from 91%.
    let unreset: Vec<Snapshot> = (1..=now as i64)
        .map(|h| snapshot(h as f64, percent(&buckets, h as f64, |_| true), 0.0, 0.0))
        .collect();
    let q = projected(&run(now, &unreset, &buckets).limits[0]);
    assert!(near(q.current, p.current + 82.0, 1.0), "{q:?}");
    let (Method::Profile { intensity: a, .. }, Method::Profile { intensity: b, .. }) =
        (&p.method, &q.method)
    else {
        panic!("{p:?} {q:?}");
    };
    assert!(near(*a, *b, 0.02 * b), "{a} {b}");
    let (remainder, unreset_remainder) = (
        p.expected_at_reset - p.current,
        q.expected_at_reset - q.current,
    );
    assert!(
        near(remainder, unreset_remainder, 0.03 * unreset_remainder),
        "{remainder} {unreset_remainder}"
    );
    let unreset_crosses = q.crosses_at.expect("crosses without the reset");
    assert!(p.crosses_at.is_none_or(|t| t > unreset_crosses), "{p:?}");
    // The Fable limit never moved, so it saw no reset.
    assert!(f.limits[1].resets.is_empty());
}

#[test]
fn a_weekly_reset_also_zeroing_fable_resets_both_limits() {
    let now = 60.0;
    let (buckets, snapshots) = weekly_reset(now, true);
    let events = detect_resets(&snapshots);
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].kind, ResetKind::Weekly);
    assert!(!events[0].ambiguous, "{events:?}");
    let f = run(now, &snapshots, &buckets);
    let p = projected(&f.limits[0]);
    assert!(near(scale(&p), SCALE, 0.003), "{p:?}");
    assert!(near(p.current, SCALE * 5.0 * (now - WEEKLY_RESET_H), 1.0));
    let fable = &f.limits[1];
    assert_eq!(fable.resets.len(), 1);
    assert_eq!(fable.resets[0].zeroed, Scope::All);
}

#[test]
fn a_weekly_reset_that_leaves_fable_blocked_keeps_the_exclusion() {
    let now = 110.0;
    let world = FableReset::new(now);
    // The same week, but at 104.5 h a weekly reset: `weekly_all` to zero, Fable still at 100%,
    // and Opus alone from then on.
    let buckets: Vec<Bucket> = world
        .buckets
        .iter()
        .filter(|b| !(is_fable(b) && b.minute >= at(BLOCK_H)))
        .cloned()
        .collect();
    let snapshots: Vec<Snapshot> = (1..=now as i64)
        .map(|h| {
            let h = h as f64;
            let all = percent(&buckets, h, |b| h < RESET_H || b.minute >= at(RESET_H));
            let share = percent(&buckets, h, is_fable);
            let share = if h < RESET_H { share } else { 0.0 };
            let fable = (percent(&buckets, h, is_fable) * 2.0).min(100.0);
            snapshot(h, all, share, fable)
        })
        .collect();
    let events = detect_resets(&snapshots);
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].kind, ResetKind::Weekly);
    let f = run(now, &snapshots, &buckets);
    assert_eq!(
        f.limits[1].forecast,
        Some(Forecast::Blocked { until: reset() })
    );
    let weekly = &f.limits[0];
    assert_eq!(weekly.excluded, ["fable"]);
    let p = projected(weekly);
    assert!(near(scale(&p), SCALE, 0.004), "{p:?}");
    assert!(near(p.current, SCALE * 3.0 * (now - RESET_H), 1.0), "{p:?}");
    let pace = p.pace_per_hour.unwrap();
    // The readings' pace is the larger one: 0 to a rounded-up 2 in four hours.
    assert!(near(pace, 0.5, 0.01), "{pace}");
}

#[test]
fn jitter_repeats_and_one_point_dips_are_not_resets() {
    let mut snapshots = Vec::new();
    for h in 1..40 {
        let h = h as f64;
        let mut s = snapshot(h, h, h / 2.0, h);
        // Another host's copy of the same reading a few seconds later, its reset time jittered the
        // other way.
        let mut copy = s.clone();
        copy.fetched_at += SignedDuration::from_secs(7);
        for l in &mut copy.limits {
            l.resets_at = Some(
                reset() + SignedDuration::from_millis(if h as i64 % 2 == 0 { -900 } else { 900 }),
            );
        }
        if h == 20.0 {
            // Two hosts disagreeing by a point.
            for l in &mut copy.limits {
                l.percent -= 1.0;
            }
        }
        s.scoped_shares.clear();
        snapshots.push(s);
        snapshots.push(copy);
    }
    assert_eq!(detect_resets(&snapshots), vec![]);

    // The scheduled reset moves the reset time, so the fall to zero is a new window.
    let mut next = snapshot(WEEK_H as f64 + 1.0, 0.0, 0.0, 0.0);
    for l in &mut next.limits {
        l.resets_at = Some(reset() + SignedDuration::from_hours(WEEK_H));
    }
    snapshots.push(next);
    assert_eq!(detect_resets(&snapshots), vec![]);
}

#[test]
fn a_fall_that_fits_neither_kind_is_marked_ambiguous_and_takes_the_nearer() {
    // 80% with 50 of it Fable: a Fable reset leaves 30, a weekly one 0. 12 is nearer to 0.
    let snapshots = vec![
        snapshot(10.0, 80.0, 50.0, 100.0),
        snapshot(11.0, 12.0, 0.0, 0.0),
    ];
    let events = detect_resets(&snapshots);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, ResetKind::Weekly);
    assert!(events[0].ambiguous);
    assert!(near(hours(events[0].at), 10.5, 0.01));

    let clear = vec![
        snapshot(10.0, 80.0, 50.0, 100.0),
        snapshot(11.0, 31.0, 0.0, 0.0),
    ];
    let events = detect_resets(&clear);
    assert_eq!(events[0].kind, ResetKind::Model("fable".into()));
    assert!(!events[0].ambiguous);
}

#[test]
fn without_shares_a_fable_reset_is_told_by_what_is_left() {
    let strip = |mut s: Snapshot| {
        s.scoped_shares.clear();
        s
    };
    let fable = vec![
        strip(snapshot(10.0, 80.0, 50.0, 100.0)),
        strip(snapshot(11.0, 31.0, 0.0, 0.0)),
    ];
    assert_eq!(
        detect_resets(&fable)[0].kind,
        ResetKind::Model("fable".into())
    );
    let weekly = vec![
        strip(snapshot(10.0, 80.0, 50.0, 100.0)),
        strip(snapshot(11.0, 1.0, 0.0, 0.0)),
    ];
    assert_eq!(detect_resets(&weekly)[0].kind, ResetKind::Weekly);
}

#[test]
fn without_tokens_the_pace_and_linear_rate_start_at_the_reset() {
    // 2% an hour to 82% at 41 h, a weekly reset, then half a percent an hour.
    let now = 46.0;
    let weekly = |h: f64| {
        if h < WEEKLY_RESET_H {
            2.0 * h
        } else {
            0.5 * (h - WEEKLY_RESET_H)
        }
    };
    let snapshots: Vec<Snapshot> = (1..=now as i64)
        .map(|h| snapshot(h as f64, weekly(h as f64), 0.0, 0.0))
        .collect();
    // Just after the last reading.
    let now = now + 0.01;
    let f = run(now, &snapshots, &[]);
    let p = projected(&f.limits[0]);
    assert_eq!(p.calibration, None);
    assert_eq!(p.method, Method::Linear);
    assert_eq!(p.current, 3.0);
    // From the readings at 42–46 h, 0 to 3; the one at 41 h, before the reset, would make it zero.
    assert!(near(p.pace_per_hour.unwrap(), 0.75, 1e-9), "{p:?}");
    let rate = 3.0 / (now - WEEKLY_RESET_H);
    let expected = 3.0 + rate * (WEEK_H as f64 - now);
    assert!(near(p.expected_at_reset, expected, 0.01), "{p:?}");
}
