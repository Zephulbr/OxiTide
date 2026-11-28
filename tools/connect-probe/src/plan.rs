//! The pure parts of probe 2: the step order, P5's schedule, the P1 queue
//! model, the volume plan, the verdicts and the summary table. No I/O here,
//! so all of it is unit-tested.

/// Which probe-2 run. The default is the quick one (about 15 minutes, nothing
/// asked of the tester; the owner's decision of 2026-11-28, since 5 hours was
/// too much to ask). `--long` is the original run: P5 until 30 min past the
/// login's expiry, a restart of OxiTide, then P4 on the renewed login.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Quick,
    Long,
}

/// The stages a run goes through, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    P1,
    P2,
    P3,
    P5,
    Restart,
    P4,
}

/// The quick run: P5 (short) before P4, which hands the device the run's own
/// login again; no restart and no prompt.
pub const QUICK_STAGES: [Stage; 5] = [Stage::P1, Stage::P2, Stage::P3, Stage::P5, Stage::P4];

/// The long run: P5 outlasts OxiTide's login, which the restart then renews
/// for P4.
pub const LONG_STAGES: [Stage; 6] = [
    Stage::P1,
    Stage::P2,
    Stage::P3,
    Stage::P5,
    Stage::Restart,
    Stage::P4,
];

pub fn stages(mode: Mode) -> &'static [Stage] {
    match mode {
        Mode::Quick => &QUICK_STAGES,
        Mode::Long => &LONG_STAGES,
    }
}

/// The rows every run's summary has, after the stages' own.
pub const END_STEPS: [&str; 2] = ["End session", "Cloud queues deleted"];

/// Rows recorded once per P5 check start with this and sit before "P5".
pub const P5_CHECK: &str = "P5 check";

impl Stage {
    /// The summary rows this stage records, in order.
    pub fn steps(self) -> &'static [&'static str] {
        match self {
            Stage::P1 => &[
                "P1 load",
                "P1 append",
                "P1 prepend",
                "P1 move",
                "P1 delete",
                "P1 next -> moved item",
            ],
            Stage::P2 => &[
                "P2 select later item",
                "P2 select current item",
                "P2 previous",
                "P2 seek",
                "P2 repeat off",
                "P2 repeat all",
                "P2 repeat one",
            ],
            Stage::P3 => &["P3 volume steps", "P3 mute", "P3 restore volume"],
            Stage::P5 => &["P5 long queue", "P5"],
            Stage::Restart => &["Restart (login renewed)"],
            Stage::P4 => &[
                "P4 reconnect",
                "P4 updateServerInfo",
                "P4 next after update",
            ],
        }
    }
}

/// Every summary row name, in run order.
pub fn expected_steps(mode: Mode) -> Vec<&'static str> {
    stages(mode)
        .iter()
        .flat_map(|s| s.steps().iter().copied())
        .chain(END_STEPS)
        .collect()
}

// ----- P1: the queue model -------------------------------------------------

/// Tracks in the first queue, and tracks used in all (two are added by P1).
pub const P1_FIRST: usize = 6;
pub const P1_TRACKS: usize = 8;

/// A cloud-queue edit, on track labels (`T1`…).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    /// `PUT items {item_id, mode: append}`: after `after`, or at the end.
    Append {
        after: Option<String>,
        new: Vec<String>,
    },
    /// `PUT items {item_id, mode: prepend}`: before `before`, or at the start.
    Prepend {
        before: Option<String>,
        new: Vec<String>,
    },
    /// `PATCH items {after, ids}`.
    Move { after: String, ids: Vec<String> },
    /// `DELETE items/{uid}`.
    Remove(String),
}

fn s(v: &str) -> String {
    v.to_string()
}

/// P1's edits, starting from `T1`…`T6` with `T1` playing: "play next" `T7`,
/// insert `T8` before `T4`, move `T5` to play next, remove `T2`. The `next`
/// that follows must reach [`P1_NEXT_TARGET`], the moved item.
pub fn p1_script() -> Vec<(&'static str, Edit)> {
    vec![
        (
            "P1 append",
            Edit::Append {
                after: Some(s("T1")),
                new: vec![s("T7")],
            },
        ),
        (
            "P1 prepend",
            Edit::Prepend {
                before: Some(s("T4")),
                new: vec![s("T8")],
            },
        ),
        (
            "P1 move",
            Edit::Move {
                after: s("T1"),
                ids: vec![s("T5")],
            },
        ),
        ("P1 delete", Edit::Remove(s("T2"))),
    ]
}

pub const P1_NEXT_TARGET: &str = "T5";

pub fn label(i: usize) -> String {
    format!("T{}", i + 1)
}

/// The order an edit should leave, if the queue server does what the model
/// assumes (an anchor that is missing puts new items at the end or start).
pub fn apply(order: &[String], edit: &Edit) -> Vec<String> {
    let mut out: Vec<String> = order.to_vec();
    let at_after = |out: &Vec<String>, anchor: &Option<String>| {
        anchor
            .as_ref()
            .and_then(|a| out.iter().position(|x| x == a))
            .map(|i| i + 1)
            .unwrap_or(out.len())
    };
    match edit {
        Edit::Append { after, new } => {
            let at = at_after(&out, after);
            out.splice(at..at, new.iter().cloned());
        }
        Edit::Prepend { before, new } => {
            let at = before
                .as_ref()
                .and_then(|b| out.iter().position(|x| x == b))
                .unwrap_or(0);
            out.splice(at..at, new.iter().cloned());
        }
        Edit::Move { after, ids } => {
            out.retain(|x| !ids.contains(x));
            let at = at_after(&out, &Some(after.clone()));
            out.splice(at..at, ids.iter().cloned());
        }
        Edit::Remove(id) => out.retain(|x| x != id),
    }
    out
}

// ----- P3: volume ----------------------------------------------------------

/// P3 and P5 play at this level or lower.
pub const LOW_VOLUME: f64 = 0.10;
pub const VOLUME_STEP: f64 = 0.05;

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Device levels are 0–1 in TIDAL's controller; a report above 1 is read as
/// a 0–100 scale.
pub fn normalize_level(raw: f64) -> f64 {
    if raw > 1.0 {
        raw / 100.0
    } else {
        raw
    }
}

pub fn level_matches(raw: f64, target: f64) -> bool {
    (normalize_level(raw) - target).abs() < 0.011
}

/// The starting volume or [`LOW_VOLUME`], whichever is lower.
pub fn low_volume(start: Option<f64>) -> f64 {
    round2(start.map_or(LOW_VOLUME, |v| v.min(LOW_VOLUME)).max(0.0))
}

/// P3's `setVolume` levels: down to the low level, two 0.05 steps up, two
/// back down.
pub fn volume_steps(start: Option<f64>) -> Vec<f64> {
    let low = low_volume(start);
    [0.0, 1.0, 2.0, 1.0, 0.0]
        .iter()
        .map(|k| round2((low + k * VOLUME_STEP).clamp(0.0, 1.0)))
        .collect()
}

// ----- P5: the schedule ----------------------------------------------------

/// The quick run's P5: 8 minutes, with checks at 4 and 8.
pub const QUICK_P5_S: i64 = 8 * 60;
pub const QUICK_P5_EVERY_S: i64 = 4 * 60;
/// The long run's P5 checks every 30 minutes...
pub const LONG_P5_EVERY_S: i64 = 30 * 60;
/// ...until this long after the login's `expires_at`.
pub const P5_PAST_EXPIRY_S: i64 = 30 * 60;
/// The long P5's length when the saved login has no `expires_at`.
pub const P5_FALLBACK_S: i64 = 4 * 3600 + 30 * 60;

/// Everything but P5 (discovery, P1-P3, P4, cleanup), roughly.
pub const NOT_P5_S: i64 = 7 * 60;

/// Probe 2's minimum lifetime left on the saved login: it must outlast a
/// quick run with room to spare, so P4 hands the device a token that still
/// works and cleanup can delete the queues with it.
pub const PROBE2_MIN_LOGIN_S: i64 = 30 * 60;

/// How long P5 runs from `now` (Unix seconds): 8 minutes in the quick run,
/// until 30 min past the login's expiry in the long one, or `override_s`
/// (`--p5-minutes`).
pub fn p5_length(mode: Mode, now: i64, expires_at: Option<i64>, override_s: Option<i64>) -> i64 {
    override_s
        .unwrap_or_else(|| match mode {
            Mode::Quick => QUICK_P5_S,
            Mode::Long => expires_at.map_or(P5_FALLBACK_S, |e| e + P5_PAST_EXPIRY_S - now),
        })
        .max(0)
}

/// Seconds between P5 checks: 4 min (quick) or 30 min (long), or
/// `override_s` (`--p5-every`).
pub fn p5_every(mode: Mode, override_s: Option<i64>) -> i64 {
    override_s
        .unwrap_or(match mode {
            Mode::Quick => QUICK_P5_EVERY_S,
            Mode::Long => LONG_P5_EVERY_S,
        })
        .max(1)
}

/// The whole run's rough length, for the intro.
pub fn run_estimate(p5_s: i64) -> i64 {
    p5_s + NOT_P5_S
}

/// Seconds after P5's start at which it reconnects: every `every_s`, and at
/// the end. A regular check too close to the end (a sixth of the interval,
/// at most 5 min) is merged into the final one.
pub fn p5_checkpoints(length_s: i64, every_s: i64) -> Vec<i64> {
    let every_s = every_s.max(1);
    let merge = (every_s / 6).min(5 * 60);
    let mut out = Vec::new();
    let mut t = every_s;
    while t + merge < length_s {
        out.push(t);
        t += every_s;
    }
    out.push(length_s.max(0));
    out
}

/// Which check to run now: the latest of `offsets[next..]` already due at
/// `elapsed_s`, and how many earlier due ones it skips (a PC that slept
/// through them). `None` while the next one is not due.
pub fn next_due(offsets: &[i64], next: usize, elapsed_s: i64) -> Option<(usize, usize)> {
    let due = offsets
        .iter()
        .enumerate()
        .skip(next)
        .take_while(|(_, &at)| at <= elapsed_s)
        .map(|(i, _)| i)
        .last()?;
    Some((due, due - next))
}

/// What the device showed at one P5 check (or at P5's start).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Seen {
    pub joined: Option<bool>,
    pub state: Option<String>,
    /// The queue item's label (`q2:T14`).
    pub item: Option<String>,
    pub progress_ms: Option<u64>,
}

impl Seen {
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        if let Some(j) = self.joined {
            parts.push(format!("joined {j}"));
        }
        parts.push(self.state.clone().unwrap_or_else(|| "no status".into()));
        if let Some(item) = &self.item {
            parts.push(item.clone());
        }
        if let Some(p) = self.progress_ms {
            parts.push(format!("at {:.1} s", p as f64 / 1000.0));
        }
        parts.join(", ")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    pub n: usize,
    /// Seconds after P5's start.
    pub at_s: i64,
    /// Seconds since the login expired (negative before), if it has a time.
    pub since_expiry_s: Option<i64>,
    /// What the device showed, or why the probe could not reach it.
    pub reached: Result<Seen, String>,
}

/// What one check tells about the device.
enum Look {
    /// PLAYING, and not frozen since the last time it was seen playing.
    Playing,
    /// Seen not playing (the P5 failure the spec names).
    Stopped(String),
    /// The probe could not see: unreachable, or no status after rejoining.
    Blind(String),
}

fn look(check: &Check, prev: &Seen) -> Look {
    let seen = match &check.reached {
        Err(e) => return Look::Blind(format!("could not reach the device: {e}")),
        Ok(seen) => seen,
    };
    match seen.state.as_deref() {
        None => Look::Blind("rejoined, but no status report".into()),
        Some(s) if !s.eq_ignore_ascii_case("PLAYING") => Look::Stopped(format!("state {s}")),
        Some(_)
            if prev.item == seen.item
                && prev.progress_ms.is_some()
                && prev.progress_ms == seen.progress_ms =>
        {
            Look::Stopped("PLAYING but stalled (same item and position as before)".into())
        }
        Some(_) => Look::Playing,
    }
}

pub fn fmt_dur(secs: i64) -> String {
    let neg = secs < 0;
    let s = secs.unsigned_abs();
    let body = if s >= 3600 {
        format!("{}h{:02}m", s / 3600, (s % 3600) / 60)
    } else if s >= 60 {
        format!("{}m", s / 60)
    } else {
        format!("{s}s")
    };
    if neg {
        format!("-{body}")
    } else {
        body
    }
}

/// Spelled out for the tester: `8 min`, `1 h 05 min`, `45 s`.
pub fn fmt_min(secs: i64) -> String {
    let s = secs.max(0);
    if s >= 3600 {
        format!("{} h {:02} min", s / 3600, (s % 3600) / 60)
    } else if s >= 60 {
        format!("{} min", s / 60)
    } else {
        format!("{s} s")
    }
}

/// P5's check times for the tester: `4 min and 8 min`, or a count when
/// there are many.
pub fn list_times(offsets: &[i64]) -> String {
    let times: Vec<String> = offsets.iter().map(|&s| fmt_min(s)).collect();
    match times.as_slice() {
        [] => "no check".into(),
        [one] => one.clone(),
        [rest @ .., last] if times.len() <= 4 => format!("{} and {last}", rest.join(", ")),
        [first, .., last] => format!("{} times, from {first} to {last}", times.len()),
    }
}

/// `h:mm:ss`, for the console countdown.
pub fn fmt_clock(secs: i64) -> String {
    let s = secs.max(0);
    format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
}

pub fn expiry_note(since: Option<i64>) -> String {
    match since {
        Some(s) if s >= 0 => format!("login expired {} ago", fmt_dur(s)),
        Some(s) => format!("login expires in {}", fmt_dur(-s)),
        None => "login expiry unknown".into(),
    }
}

/// When a check ran: `+4m` (quick), with the login's expiry in the long run.
pub fn when(mode: Mode, check: &Check) -> String {
    match mode {
        Mode::Quick => format!("+{}", fmt_dur(check.at_s)),
        Mode::Long => format!(
            "+{}, {}",
            fmt_dur(check.at_s),
            expiry_note(check.since_expiry_s)
        ),
    }
}

/// The row for one P5 check; `prev` is the last time the device was seen
/// playing (P5's start for the first check).
pub fn check_outcome(mode: Mode, check: &Check, prev: &Seen) -> Outcome {
    let when = when(mode, check);
    let what = check
        .reached
        .as_ref()
        .map(Seen::describe)
        .unwrap_or_default();
    match look(check, prev) {
        Look::Playing => Outcome::Ok(format!("{when}: {what}")),
        Look::Stopped(why) => Outcome::Fail(format!("{when}: {why} ({what})")),
        Look::Blind(why) => Outcome::Fail(format!("{when}: {why}")),
    }
}

/// P5's verdict: did the device play on, unattended, for P5's length (the
/// quick run) or past the login's expiry (the long run)? The spec's failure
/// is the device stopping early or erroring; a check that could not see the
/// device is noted, and fails P5 only when no later check saw it playing.
pub fn p5_verdict(mode: Mode, start: &Seen, checks: &[Check]) -> Outcome {
    if checks.is_empty() {
        return Outcome::Fail("no check ran".into());
    }
    let at = |c: &Check| when(mode, c);
    let mut prev = start;
    let mut last_good: Option<&Check> = None;
    let mut playing = 0;
    let mut blind = Vec::new();
    for check in checks {
        match look(check, prev) {
            Look::Playing => {
                if let Ok(seen) = &check.reached {
                    prev = seen;
                }
                last_good = Some(check);
                playing += 1;
            }
            Look::Stopped(why) => {
                let since = match last_good {
                    Some(g) => format!("last seen playing at check {} ({})", g.n, at(g)),
                    None => "not seen playing at any check before".into(),
                };
                return Outcome::Fail(format!(
                    "stopped at check {} ({}): {why}; {since}",
                    check.n,
                    at(check)
                ));
            }
            Look::Blind(why) => blind.push(format!("check {}: {why}", check.n)),
        }
    }
    let notes = if blind.is_empty() {
        String::new()
    } else {
        format!("; not seen at {}", blind.join("; "))
    };
    let Some(good) = last_good else {
        return Outcome::Fail(format!("no check saw the device playing{notes}"));
    };
    if good.n != checks[checks.len() - 1].n {
        return Outcome::Fail(format!(
            "last seen playing at check {} ({}); the checks after it could not see the device{notes}",
            good.n,
            at(good)
        ));
    }
    let n = checks.len();
    if mode == Mode::Quick {
        return Outcome::Ok(format!(
            "played on unattended for {} ({playing} of {n} checks playing){notes}",
            fmt_min(good.at_s)
        ));
    }
    Outcome::Ok(match good.since_expiry_s {
        Some(s) if s >= 0 => format!(
            "played on unattended {} past the login's expiry ({n} checks){notes}",
            fmt_dur(s)
        ),
        Some(s) => format!(
            "played on unattended for {} ({n} checks), but the login had not expired yet ({} left){notes}",
            fmt_dur(good.at_s),
            fmt_dur(-s)
        ),
        None => format!(
            "played on unattended for {} ({n} checks; login expiry unknown){notes}",
            fmt_dur(good.at_s)
        ),
    })
}

// ----- verdicts and the summary -------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Ok(String),
    Fail(String),
    NotReached,
}

impl Outcome {
    pub fn text(&self) -> String {
        match self {
            Outcome::Ok(d) if d.is_empty() => "ok".into(),
            Outcome::Ok(d) => format!("ok ({d})"),
            Outcome::Fail(d) => format!("fail: {d}"),
            Outcome::NotReached => "not reached".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub step: String,
    pub outcome: Outcome,
}

#[derive(Debug, Default)]
pub struct Report {
    rows: Vec<Row>,
    pub interrupted: bool,
    /// Which run's steps the summary lists.
    pub mode: Mode,
}

impl Report {
    pub fn new(mode: Mode) -> Self {
        Self {
            mode,
            ..Self::default()
        }
    }

    /// Records a step's verdict and returns its one-line form.
    pub fn record(&mut self, step: impl Into<String>, outcome: Outcome) -> String {
        let row = Row {
            step: step.into(),
            outcome,
        };
        let line = format!("VERDICT {}: {}", row.step, row.outcome.text());
        self.rows.push(row);
        line
    }

    /// All rows in run order: each expected step (the last verdict recorded
    /// for it, or "not reached"), P5's checks before "P5", then anything else.
    pub fn complete(&self) -> Vec<Row> {
        let expected = expected_steps(self.mode);
        let mut out = Vec::new();
        for step in &expected {
            if *step == "P5" {
                out.extend(
                    self.rows
                        .iter()
                        .filter(|r| r.step.starts_with(P5_CHECK))
                        .cloned(),
                );
            }
            out.push(
                self.rows
                    .iter()
                    .rev()
                    .find(|r| r.step == *step)
                    .cloned()
                    .unwrap_or(Row {
                        step: step.to_string(),
                        outcome: Outcome::NotReached,
                    }),
            );
        }
        out.extend(
            self.rows
                .iter()
                .filter(|r| !r.step.starts_with(P5_CHECK) && !expected.iter().any(|e| *e == r.step))
                .cloned(),
        );
        out
    }
}

/// The summary as a Markdown table, so it renders when pasted into GitHub.
pub fn render_summary(rows: &[Row]) -> String {
    let cell = |s: &str| s.replace('|', "\\|").replace('\n', " ");
    let mut out = String::from("| Step | Result |\n|---|---|\n");
    for row in rows {
        out.push_str(&format!(
            "| {} | {} |\n",
            cell(&row.step),
            cell(&row.outcome.text())
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_unique(steps: &[&str]) {
        let mut unique = steps.to_vec();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), steps.len(), "step names are unique");
    }

    #[test]
    fn the_default_run_is_p1_p2_p3_p5_then_p4_with_no_restart() {
        assert_eq!(Mode::default(), Mode::Quick);
        assert_eq!(
            stages(Mode::Quick),
            [Stage::P1, Stage::P2, Stage::P3, Stage::P5, Stage::P4]
        );
        let steps = expected_steps(Mode::Quick);
        let at = |name: &str| steps.iter().position(|s| *s == name).unwrap();
        assert!(at("P3 restore volume") < at("P5 long queue"));
        assert!(at("P5") < at("P4 reconnect"));
        assert!(at("P4 next after update") < at("End session"));
        assert!(!steps.contains(&"Restart (login renewed)"));
        assert_eq!(steps.last(), Some(&"Cloud queues deleted"));
        assert_unique(&steps);
    }

    #[test]
    fn the_long_run_keeps_the_restart_between_p5_and_p4() {
        assert_eq!(
            stages(Mode::Long),
            [
                Stage::P1,
                Stage::P2,
                Stage::P3,
                Stage::P5,
                Stage::Restart,
                Stage::P4
            ]
        );
        let steps = expected_steps(Mode::Long);
        let at = |name: &str| steps.iter().position(|s| *s == name).unwrap();
        assert!(at("P5") < at("Restart (login renewed)"));
        assert!(at("Restart (login renewed)") < at("P4 reconnect"));
        assert_eq!(steps.last(), Some(&"Cloud queues deleted"));
        assert_unique(&steps);
    }

    #[test]
    fn p1_script_leaves_the_moved_item_next_and_six_or_more_tracks() {
        let mut order: Vec<String> = (0..P1_FIRST).map(label).collect();
        for (_, edit) in p1_script() {
            order = apply(&order, &edit);
        }
        assert_eq!(order, ["T1", "T5", "T7", "T3", "T8", "T4", "T6"]);
        assert_eq!(order[1], P1_NEXT_TARGET);
        assert!(order.len() >= 6);
        let used: std::collections::BTreeSet<_> = p1_script()
            .iter()
            .flat_map(|(_, e)| match e {
                Edit::Append { new, .. } | Edit::Prepend { new, .. } => new.clone(),
                _ => vec![],
            })
            .collect();
        assert!(used.iter().all(|t| t.as_str() <= "T8"));
        assert_eq!(P1_FIRST + used.len(), P1_TRACKS);
    }

    #[test]
    fn apply_handles_each_edit() {
        let o: Vec<String> = ["A", "B", "C"].map(String::from).to_vec();
        let n = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(
            apply(
                &o,
                &Edit::Append {
                    after: None,
                    new: n(&["X"])
                }
            ),
            n(&["A", "B", "C", "X"])
        );
        assert_eq!(
            apply(
                &o,
                &Edit::Append {
                    after: Some("A".into()),
                    new: n(&["X", "Y"])
                }
            ),
            n(&["A", "X", "Y", "B", "C"])
        );
        assert_eq!(
            apply(
                &o,
                &Edit::Prepend {
                    before: None,
                    new: n(&["X"])
                }
            ),
            n(&["X", "A", "B", "C"])
        );
        assert_eq!(
            apply(
                &o,
                &Edit::Prepend {
                    before: Some("C".into()),
                    new: n(&["X"])
                }
            ),
            n(&["A", "B", "X", "C"])
        );
        assert_eq!(
            apply(
                &o,
                &Edit::Move {
                    after: "A".into(),
                    ids: n(&["C"])
                }
            ),
            n(&["A", "C", "B"])
        );
        assert_eq!(apply(&o, &Edit::Remove("B".into())), n(&["A", "C"]));
    }

    #[test]
    fn volume_steps_stay_low_and_move_by_005() {
        assert_eq!(volume_steps(Some(0.42)), [0.10, 0.15, 0.20, 0.15, 0.10]);
        assert_eq!(volume_steps(Some(0.03)), [0.03, 0.08, 0.13, 0.08, 0.03]);
        assert_eq!(volume_steps(None), [0.10, 0.15, 0.20, 0.15, 0.10]);
        assert_eq!(low_volume(Some(0.42)), 0.10);
        assert_eq!(low_volume(Some(0.07)), 0.07);
    }

    #[test]
    fn levels_match_on_either_scale() {
        assert!(level_matches(0.15, 0.15));
        assert!(level_matches(15.0, 0.15));
        assert!(!level_matches(0.2, 0.15));
        assert_eq!(normalize_level(35.0), 0.35);
    }

    #[test]
    fn the_quick_p5_lasts_eight_minutes_with_checks_at_four_and_eight() {
        let now = 1_000_000;
        let m = 60;
        // The login's expiry plays no part in the quick run.
        assert_eq!(
            p5_length(Mode::Quick, now, Some(now + 4 * 3600), None),
            8 * m
        );
        assert_eq!(p5_length(Mode::Quick, now, None, None), 8 * m);
        assert_eq!(p5_every(Mode::Quick, None), 4 * m);
        let length = p5_length(Mode::Quick, now, Some(now + 3600), None);
        assert_eq!(
            p5_checkpoints(length, p5_every(Mode::Quick, None)),
            [4 * m, 8 * m]
        );
        // The developer overrides still apply.
        assert_eq!(p5_length(Mode::Quick, now, None, Some(180)), 180);
        assert_eq!(p5_every(Mode::Quick, Some(60)), 60);
        // About 15 minutes in all, and the login must outlast it.
        assert_eq!(run_estimate(QUICK_P5_S), 15 * m);
        assert!(PROBE2_MIN_LOGIN_S >= 2 * run_estimate(QUICK_P5_S));
    }

    #[test]
    fn the_long_p5_runs_until_thirty_minutes_past_expiry() {
        let now = 1_000_000;
        let long = Mode::Long;
        assert_eq!(
            p5_length(long, now, Some(now + 4 * 3600), None),
            4 * 3600 + 1800
        );
        assert_eq!(p5_length(long, now, None, None), P5_FALLBACK_S);
        assert_eq!(p5_length(long, now, Some(now + 3600), Some(600)), 600);
        assert_eq!(p5_length(long, now, Some(now - 7200), None), 0);
        assert_eq!(p5_every(long, None), 30 * 60);
    }

    #[test]
    fn p5_checks_every_thirty_minutes_and_at_the_end() {
        let m = 60;
        assert_eq!(
            p5_checkpoints(100 * m, 30 * m),
            [30 * m, 60 * m, 90 * m, 100 * m]
        );
        // A regular check within 5 min of the end merges into it.
        assert_eq!(p5_checkpoints(95 * m, 30 * m), [30 * m, 60 * m, 95 * m]);
        assert_eq!(p5_checkpoints(20 * m, 30 * m), [20 * m]);
        let fresh_login = p5_checkpoints(4 * 3600 + 1800, 30 * m);
        assert_eq!(fresh_login.len(), 9);
        assert_eq!(*fresh_login.last().unwrap(), 4 * 3600 + 1800);
        assert!(fresh_login.windows(2).all(|w| w[0] < w[1]));
        // Developer schedule: one-minute checks for five minutes.
        assert_eq!(p5_checkpoints(300, 60), [60, 120, 180, 240, 300]);
    }

    #[test]
    fn next_due_waits_then_skips_checks_the_pc_slept_through() {
        let offsets = [1800, 3600, 5400, 6000];
        assert_eq!(next_due(&offsets, 0, 100), None);
        assert_eq!(next_due(&offsets, 0, 1800), Some((0, 0)));
        assert_eq!(next_due(&offsets, 1, 1900), None);
        assert_eq!(next_due(&offsets, 1, 5500), Some((2, 1)));
        assert_eq!(next_due(&offsets, 3, 9999), Some((3, 0)));
        assert_eq!(next_due(&offsets, 4, 9999), None);
    }

    fn seen(state: &str, item: &str, progress: u64) -> Seen {
        Seen {
            joined: Some(true),
            state: Some(state.into()),
            item: Some(item.into()),
            progress_ms: Some(progress),
        }
    }

    fn check(n: usize, at_s: i64, since: i64, reached: Result<Seen, String>) -> Check {
        Check {
            n,
            at_s,
            since_expiry_s: Some(since),
            reached,
        }
    }

    #[test]
    fn the_quick_p5_says_how_long_the_device_played_and_nothing_of_expiry() {
        let start = seen("PLAYING", "q2:T1", 1000);
        let quick = |n, at_s, reached| Check {
            n,
            at_s,
            since_expiry_s: None,
            reached,
        };
        let checks = [
            quick(1, 240, Ok(seen("PLAYING", "q2:T2", 20_000))),
            quick(2, 480, Ok(seen("PLAYING", "q2:T4", 5_000))),
        ];
        assert_eq!(
            p5_verdict(Mode::Quick, &start, &checks),
            Outcome::Ok("played on unattended for 8 min (2 of 2 checks playing)".into())
        );
        let row = check_outcome(Mode::Quick, &checks[0], &start).text();
        assert!(row.starts_with("ok (+4m: "), "{row}");
        let blind_first = [
            quick(1, 240, Err("timed out".into())),
            quick(2, 480, Ok(seen("PLAYING", "q2:T4", 5_000))),
        ];
        match p5_verdict(Mode::Quick, &start, &blind_first) {
            Outcome::Ok(d) => assert!(d.contains("(1 of 2 checks playing)"), "{d}"),
            other => panic!("{other:?}"),
        }
        let stopped = [
            quick(1, 240, Ok(seen("PLAYING", "q2:T2", 20_000))),
            quick(2, 480, Ok(seen("IDLE", "q2:T3", 0))),
        ];
        match p5_verdict(Mode::Quick, &start, &stopped) {
            Outcome::Fail(d) => assert!(d.contains("stopped at check 2 (+8m)"), "{d}"),
            other => panic!("{other:?}"),
        }
        for outcome in [
            p5_verdict(Mode::Quick, &start, &checks),
            p5_verdict(Mode::Quick, &start, &stopped),
            check_outcome(Mode::Quick, &checks[1], &start),
        ] {
            let text = outcome.text();
            assert!(!text.contains("login"), "{text}");
            assert!(!text.contains("expir"), "{text}");
        }
    }

    #[test]
    fn p5_passes_when_the_device_plays_past_expiry() {
        let start = seen("PLAYING", "q2:T1", 1000);
        let checks = [
            check(1, 1800, -3600, Ok(seen("PLAYING", "q2:T9", 20_000))),
            check(2, 3600, -1800, Ok(seen("PLAYING", "q2:T17", 5_000))),
            check(3, 7200, 1800, Ok(seen("PLAYING", "q2:T30", 90_000))),
        ];
        match p5_verdict(Mode::Long, &start, &checks) {
            Outcome::Ok(d) => assert!(d.contains("30m past the login's expiry"), "{d}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn p5_fails_when_the_device_stops_and_says_when() {
        let start = seen("PLAYING", "q2:T1", 1000);
        let checks = [
            check(1, 1800, -1800, Ok(seen("PLAYING", "q2:T9", 20_000))),
            check(2, 3600, 0, Ok(seen("IDLE", "q2:T12", 0))),
        ];
        match p5_verdict(Mode::Long, &start, &checks) {
            Outcome::Fail(d) => {
                assert!(d.contains("check 2"), "{d}");
                assert!(d.contains("state IDLE"), "{d}");
                assert!(d.contains("last seen playing at check 1"), "{d}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn p5_treats_a_frozen_position_and_an_unreachable_device_as_failures() {
        let start = seen("PLAYING", "q2:T1", 1000);
        let frozen = [
            check(1, 1800, -60, Ok(seen("PLAYING", "q2:T4", 42_000))),
            check(2, 3600, 1740, Ok(seen("PLAYING", "q2:T4", 42_000))),
        ];
        assert!(
            matches!(p5_verdict(Mode::Long, &start, &frozen), Outcome::Fail(d) if d.contains("stalled"))
        );
        let gone = [check(1, 1800, -60, Err("timed out".into()))];
        assert!(
            matches!(p5_verdict(Mode::Long, &start, &gone), Outcome::Fail(d) if d.contains("timed out"))
        );
        assert!(matches!(
            p5_verdict(Mode::Long, &start, &[]),
            Outcome::Fail(_)
        ));
        assert!(matches!(
            check_outcome(Mode::Long, &frozen[1], frozen[0].reached.as_ref().unwrap()),
            Outcome::Fail(_)
        ));
        assert!(matches!(
            check_outcome(Mode::Long, &frozen[0], &start),
            Outcome::Ok(_)
        ));
    }

    #[test]
    fn p5_notes_blind_checks_and_needs_the_last_one_to_see_play() {
        let start = seen("PLAYING", "q2:T1", 1000);
        let no_status = Seen {
            joined: Some(true),
            ..Seen::default()
        };
        let blind_then_playing = [
            check(1, 1800, -1800, Err("timed out".into())),
            check(2, 3600, 0, Ok(no_status.clone())),
            check(3, 5400, 1800, Ok(seen("PLAYING", "q2:T30", 9_000))),
        ];
        match p5_verdict(Mode::Long, &start, &blind_then_playing) {
            Outcome::Ok(d) => {
                assert!(d.contains("30m past"), "{d}");
                assert!(d.contains("check 1: could not reach"), "{d}");
                assert!(d.contains("check 2: rejoined, but no status"), "{d}");
            }
            other => panic!("{other:?}"),
        }
        let playing_then_blind = [
            check(1, 1800, -1800, Ok(seen("PLAYING", "q2:T9", 9_000))),
            check(2, 3600, 1800, Err("timed out".into())),
        ];
        assert!(matches!(
            p5_verdict(Mode::Long, &start, &playing_then_blind),
            Outcome::Fail(d) if d.contains("last seen playing at check 1")
        ));
        assert!(matches!(
            check_outcome(Mode::Long, &blind_then_playing[1], &start),
            Outcome::Fail(d) if d.contains("no status")
        ));
    }

    #[test]
    fn report_fills_gaps_and_places_p5_checks() {
        let mut r = Report::default();
        assert_eq!(
            r.record("P1 append", Outcome::Ok("order as expected".into())),
            "VERDICT P1 append: ok (order as expected)"
        );
        r.record("P1 load", Outcome::Ok(String::new()));
        r.record("P5 check 1", Outcome::Ok("+30m".into()));
        r.record("P5", Outcome::Fail("stopped".into()));
        r.record("Cloud queues deleted", Outcome::Ok("2 of 2".into()));
        let rows = r.complete();
        assert_eq!(rows.len(), expected_steps(Mode::Quick).len() + 1);
        assert!(rows.iter().all(|r| r.step != "Restart (login renewed)"));
        let long = Report::new(Mode::Long).complete();
        assert!(long
            .iter()
            .any(|r| r.step == "Restart (login renewed)" && r.outcome == Outcome::NotReached));
        assert_eq!(rows[0].step, "P1 load");
        assert_eq!(rows[1].step, "P1 append");
        assert_eq!(rows[2].outcome, Outcome::NotReached);
        let p5 = rows.iter().position(|r| r.step == "P5").unwrap();
        assert_eq!(rows[p5 - 1].step, "P5 check 1");
        assert_eq!(rows[p5 - 2].step, "P5 long queue");
        assert_eq!(rows.last().unwrap().outcome, Outcome::Ok("2 of 2".into()));
    }

    #[test]
    fn summary_is_a_markdown_table_with_escaped_cells() {
        let rows = [Row {
            step: "P2 seek".into(),
            outcome: Outcome::Fail("a | b".into()),
        }];
        assert_eq!(
            render_summary(&rows),
            "| Step | Result |\n|---|---|\n| P2 seek | fail: a \\| b |\n"
        );
    }

    #[test]
    fn durations_read_well() {
        assert_eq!(fmt_dur(45), "45s");
        assert_eq!(fmt_dur(12 * 60), "12m");
        assert_eq!(fmt_dur(4 * 3600 + 5 * 60), "4h05m");
        assert_eq!(fmt_dur(-90), "-1m");
        assert_eq!(fmt_clock(3725), "1:02:05");
        assert_eq!(fmt_min(480), "8 min");
        assert_eq!(fmt_min(3900), "1 h 05 min");
        assert_eq!(fmt_min(45), "45 s");
        assert_eq!(list_times(&[240, 480]), "4 min and 8 min");
        assert_eq!(list_times(&[60, 120, 180]), "1 min, 2 min and 3 min");
        assert_eq!(
            list_times(&[60, 120, 180, 240, 300]),
            "5 times, from 1 min to 5 min"
        );
    }
}
