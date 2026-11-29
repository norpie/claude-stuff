use claude_usage::api::{Limit, LimitKind, ScopedShare, Snapshot, parse_snapshot};
use claude_usage::jsonl::{Bucket, Counts};
use claude_usage::predict::{
    Exclusion, Forecast, LimitSpec, ModelFactor, Params, Projection, Reading, Scope, ShareReading,
    Usage, Weights, fit_factors, forecast, forecast_excluding, forecast_limits, readings,
    share_reading,
};
use jiff::Timestamp;

const HOUR: i64 = 3600;
const WEEK_H: i64 = 168;
const OPUS: &str = "claude-opus-5-5";
const FABLE: &str = "claude-fable-5-2";

fn reset() -> Timestamp {
    "2026-12-02T23:00:00Z".parse().unwrap()
}

fn at(h: f64) -> Timestamp {
    let start = reset().as_second() - WEEK_H * HOUR;
    Timestamp::from_second(start + (h * HOUR as f64) as i64).unwrap()
}

/// A million input tokens: $4 of Opus or $8 of Fable 5.2 at list price.
fn bucket(h: i64, model: &str) -> Bucket {
    Bucket {
        minute: at(h as f64),
        model: model.into(),
        counts: Counts {
            input: 1_000_000,
            ..Counts::default()
        },
    }
}

/// One Opus and one Fable bucket an hour over `[from, to)`, Fable only before `fable_until`.
fn buckets(from: i64, to: i64, fable_until: i64) -> Vec<Bucket> {
    let mut out = Vec::new();
    for h in from..to {
        out.push(bucket(h, OPUS));
        if h < fable_until {
            out.push(bucket(h, FABLE));
        }
    }
    out
}

fn projected(f: Option<Forecast>) -> Projection {
    match f {
        Some(Forecast::Projected(p)) => p,
        other => panic!("expected a projection, got {other:?}"),
    }
}

fn fable() -> Scope {
    Scope::Model("fable".into())
}

#[test]
fn factors_multiply_the_matching_models_weight() {
    let w = Weights::default().with_factors(&[ModelFactor {
        scope: fable(),
        factor: 2.5,
        readings_used: 1,
    }]);
    let c = Counts {
        input: 1_000_000,
        ..Counts::default()
    };
    assert_eq!(w.weigh(FABLE, &c), 20.0);
    assert_eq!(w.weigh(OPUS, &c), 4.0);
    assert!(Scope::Except(vec!["fable".into()]).matches(OPUS));
    assert!(!Scope::Except(vec!["fable".into()]).matches(FABLE));
}

#[test]
fn a_known_factor_is_recovered_from_whole_percent_shares() {
    let (factor, scale) = (2.3, 0.03);
    // Last week and this one, $4 of Opus and $8 of Fable an hour at list price.
    let bs = buckets(-WEEK_H, 100, 100);
    let mut rs: Vec<ShareReading> = Vec::new();
    for (start, resets_at) in [(-WEEK_H, at(0.0)), (0, reset())] {
        for h in (10..100).step_by(5) {
            let (opus, fable_dollars) = (4.0 * h as f64, 8.0 * h as f64);
            rs.push(ShareReading {
                at: at((start + h) as f64),
                resets_at,
                weekly: (scale * (opus + factor * fable_dollars)).floor(),
                unattributed: 0.0,
                shares: vec![(fable(), (scale * factor * fable_dollars).round())],
            });
        }
    }
    let fs = fit_factors(
        &rs,
        &bs,
        &Weights::default(),
        &LimitSpec::default(),
        at(100.0),
    );
    assert_eq!(fs.len(), 1);
    assert_eq!(fs[0].scope, fable());
    // The latest reading of each window.
    assert_eq!(fs[0].readings_used, 2);
    // The rest's part is weekly minus the share, 11 of 63 here, so whole percents leave a few
    // percent of error in the factor.
    assert!(
        (fs[0].factor / factor - 1.0).abs() < 0.05,
        "fitted {}",
        fs[0].factor
    );
}

#[test]
fn the_factor_ignores_the_weights_own_factors_and_capped_readings() {
    let bs = buckets(0, 50, 50);
    let r = |h: f64, weekly: f64, share: f64| ShareReading {
        at: at(h),
        resets_at: reset(),
        weekly,
        unattributed: 0.0,
        shares: vec![(fable(), share)],
    };
    // $200 of Opus for 10%, $400 of Fable for 30%: 1.5x as much per dollar.
    let rs = [r(50.0, 40.0, 30.0), r(49.0, 100.0, 90.0)];
    let w = Weights::default().with_factors(&[ModelFactor {
        scope: fable(),
        factor: 9.0,
        readings_used: 1,
    }]);
    let fs = fit_factors(&rs, &bs, &w, &LimitSpec::default(), at(60.0));
    assert!((fs[0].factor - 1.5).abs() < 1e-9, "{fs:?}");
    assert_eq!(fs[0].readings_used, 1);
}

#[test]
fn no_scoped_usage_or_no_share_gives_no_factor() {
    let bs = buckets(0, 50, 0);
    let rs = [ShareReading {
        at: at(50.0),
        resets_at: reset(),
        weekly: 20.0,
        unattributed: 0.0,
        shares: vec![(fable(), 0.0)],
    }];
    assert!(
        fit_factors(
            &rs,
            &bs,
            &Weights::default(),
            &LimitSpec::default(),
            at(60.0)
        )
        .is_empty()
    );
    assert!(
        fit_factors(
            &[],
            &bs,
            &Weights::default(),
            &LimitSpec::default(),
            at(60.0)
        )
        .is_empty()
    );
}

#[test]
fn share_readings_come_from_the_fixture() {
    let body = include_str!("fixtures/usage-2026-11-29.json");
    let fetched: Timestamp = "2026-11-29T19:13:45Z".parse().unwrap();
    let snapshot = parse_snapshot(body, fetched).unwrap();
    let s = share_reading(&snapshot).unwrap();
    assert_eq!(s.at, fetched);
    assert_eq!(s.weekly, 77.0);
    assert_eq!(s.unattributed, 0.0);
    assert_eq!(s.shares, [(fable(), 50.0)]);
    let no_model = Snapshot {
        scoped_shares: vec![ScopedShare {
            model: None,
            ..snapshot.scoped_shares[0].clone()
        }],
        ..snapshot
    };
    assert!(share_reading(&no_model).unwrap().shares.is_empty());
}

/// Three past weeks and this one up to hour 84 of Opus and Fable at $4 and $8 an hour, with Fable
/// stopping at hour 80 when its limit is blocked. At scale 0.02, $12 an hour is 0.24%/h.
fn blocked_week() -> (Vec<Bucket>, Usage, Usage, Vec<Reading>) {
    let bs = buckets(-3 * WEEK_H, 84, 80);
    let w = Weights::default();
    let all = Usage::from_buckets(&bs, &w, &Scope::All);
    let rest = Usage::from_buckets(&bs, &w, &Scope::Except(vec!["fable".into()]));
    let rs = (1..=84)
        .map(|h| Reading {
            at: at(h as f64),
            percent: (0.02 * all.between(at(0.0), at(h as f64))).floor(),
            resets_at: reset(),
            unattributed: Some(0.0),
        })
        .collect();
    (bs, all, rest, rs)
}

#[test]
fn a_blocked_model_is_left_out_of_the_projection_until_its_reset() {
    let (_, all, rest, rs) = blocked_week();
    let params = Params::default();
    let spec = LimitSpec::default();
    let now = at(84.0);
    let plain = projected(forecast(now, &spec, &rs, &all, &params));
    let excluded = projected(forecast_excluding(
        now,
        &spec,
        &rs,
        &all,
        Some(Exclusion {
            rest: &rest,
            until: reset(),
            since: None,
            demand: None,
        }),
        &params,
    ));
    assert_eq!(plain.current, excluded.current);
    assert_eq!(excluded.excluded_until, Some(reset()));
    assert_eq!(plain.excluded_until, None);
    // Opus is a third of the dollars, so a third of the remainder is left.
    let (r_plain, r_excl) = (
        plain.expected_at_reset - plain.current,
        excluded.expected_at_reset - excluded.current,
    );
    assert!(
        (r_excl / r_plain - 1.0 / 3.0).abs() < 0.05,
        "remainders {r_excl} and {r_plain}"
    );
}

#[test]
fn a_block_that_ends_before_the_reset_resumes_the_full_pace() {
    let (_, all, rest, rs) = blocked_week();
    let params = Params::default();
    let spec = LimitSpec::default();
    let now = at(84.0);
    let project = |until: f64| {
        projected(forecast_excluding(
            now,
            &spec,
            &rs,
            &all,
            Some(Exclusion {
                rest: &rest,
                until: at(until),
                since: None,
                demand: None,
            }),
            &params,
        ))
        .expected_at_reset
    };
    let plain = projected(forecast(now, &spec, &rs, &all, &params)).expected_at_reset;
    let (to_reset, halfway) = (project(WEEK_H as f64), project(126.0));
    assert!(
        to_reset < halfway && halfway < plain,
        "{to_reset} {halfway} {plain}"
    );
    // An exclusion that has already ended changes nothing.
    assert_eq!(project(80.0), plain);
}

fn limit(kind: LimitKind, model: Option<&str>, percent: f64) -> Limit {
    Limit {
        kind,
        group: Some("weekly".into()),
        label: String::new(),
        model: model.map(Into::into),
        percent,
        resets_at: Some(reset()),
        severity: None,
        active: false,
    }
}

#[test]
fn forecast_limits_fits_the_factor_and_excludes_the_blocked_model() {
    let (bs, all, _, rs) = blocked_week();
    let snapshots: Vec<Snapshot> = rs
        .iter()
        .map(|r| Snapshot {
            fetched_at: r.at,
            limits: vec![
                limit(LimitKind::WeeklyAll, None, r.percent),
                limit(
                    LimitKind::WeeklyScoped,
                    Some("Fable"),
                    if r.at >= at(80.0) { 100.0 } else { 50.0 },
                ),
                limit(LimitKind::Other("monthly".into()), None, 1.0),
            ],
            breakdown: None,
            scoped_shares: vec![],
        })
        .collect();
    // Fable's share says it costs twice its list-price ratio: of 0.02 * $12/h, $8/h is Fable.
    let share = |h: f64| ShareReading {
        at: at(h),
        resets_at: reset(),
        weekly: 0.02 * all.between(at(0.0), at(h)) + 0.02 * 8.0 * h,
        unattributed: 0.0,
        shares: vec![(fable(), 0.02 * 16.0 * h)],
    };
    let shares = [share(40.0), share(70.0)];
    let f = forecast_limits(
        at(84.0),
        &snapshots,
        &shares,
        &bs,
        Some(at(-3.0 * WEEK_H as f64)),
        &Weights::default(),
        &Params::default(),
    );
    assert_eq!(f.factors.len(), 1);
    assert!((f.factors[0].factor - 2.0).abs() < 1e-9, "{:?}", f.factors);

    assert_eq!(f.limits.len(), 3);
    assert_eq!(
        f.limits[1].forecast,
        Some(Forecast::Blocked { until: reset() })
    );
    assert_eq!(f.limits[2].forecast, None);
    let weekly = &f.limits[0];
    assert_eq!(weekly.kind, LimitKind::WeeklyAll);
    assert_eq!(weekly.excluded, ["fable"]);
    let p = projected(weekly.forecast.clone());
    assert_eq!(p.excluded_until, Some(reset()));
    // Fable is now $16 of every $20 an hour, so Opus alone goes on at a fifth of the old pace.
    let cal = p.calibration.as_ref().unwrap();
    let opus_rate = cal.scale * 4.0;
    let remaining = p.expected_at_reset - p.current;
    let expected = opus_rate * (WEEK_H - 84) as f64;
    assert!(
        (remaining / expected - 1.0).abs() < 0.1,
        "remaining {remaining}, Opus alone {expected}"
    );
}

#[test]
fn reset_times_are_rounded_to_the_minute() {
    let snapshot = |fetched: f64, resets_at: &str| Snapshot {
        fetched_at: at(fetched),
        limits: vec![Limit {
            resets_at: Some(resets_at.parse().unwrap()),
            ..limit(LimitKind::WeeklyAll, None, 10.0)
        }],
        breakdown: None,
        scoped_shares: vec![],
    };
    let rs = readings(
        &[
            snapshot(1.0, "2026-12-02T22:59:59.616Z"),
            snapshot(2.0, "2026-12-02T23:00:00.223Z"),
        ],
        &LimitKind::WeeklyAll,
        None,
    );
    assert!(rs.iter().all(|r| r.resets_at == reset()), "{rs:?}");
}
