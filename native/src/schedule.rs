//! When routines run, written the way people say it.
//!
//! ```text
//! every 30 minutes               every 2 hours                 hourly
//! every day at 9am               daily at 7:30                 every morning
//! every weekday at 9am           weekends at 10                every mon, wed and fri at 6pm
//! every 15 minutes from 9am to 5pm on weekdays                 every day at 9am and 5pm
//! every month on the 1st at 9am  on the 1st and 15th of every month at 8:00
//! tomorrow at 3pm                in 2 hours                    on friday at 10am
//! 2026-12-24 18:00               30 7 * * *  (cron)
//! ```
//!
//! Parsing is deterministic (no model call). Times are local to the routine's time zone, so
//! "every day at 9am" stays at 9am across daylight-saving changes. One-off times written
//! relative to now ("in 2 hours", "tomorrow at 3pm") are stored as an absolute time.

use anyhow::{Result, anyhow, bail};
use jiff::Timestamp;
use jiff::civil::{Date, Weekday};
use jiff::tz::TimeZone;
use regex::Regex;

#[derive(Clone, Debug, PartialEq)]
pub enum Schedule {
    /// A fixed gap after the previous run.
    Every { ms: i64 },
    /// Local times on matching days.
    Calendar {
        /// (hour, minute), sorted.
        times: Vec<(i8, i8)>,
        /// Monday = 0 … Sunday = 6; `None` means every day.
        weekdays: Option<Vec<u8>>,
        /// Days of the month; `None` means any.
        days: Option<Vec<i8>>,
        /// Months 1–12; `None` means any.
        months: Option<Vec<i8>>,
        /// Cron rule: when both days and weekdays are restricted, either may match.
        either_day: bool,
    },
    /// Once, at an absolute time (epoch milliseconds).
    Once { at: i64 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct When {
    pub schedule: Schedule,
    /// What to store: the input, or an absolute time for one-off relative phrases.
    pub canonical: String,
    /// A plain description, such as "Weekdays at 9:00 AM".
    pub description: String,
}

pub const EXAMPLES: &str = "every 30 minutes · every day at 9am · every weekday at 7:30 · every mon and thu at 6pm · every 15 minutes from 9am to 5pm on weekdays · every month on the 1st at 9am · tomorrow at 3pm · in 2 hours · 2026-12-24 18:00 · a cron expression such as 30 7 * * *";

/// The time zone routines use: the configured one, else the system's.
pub fn zone(name: Option<&str>) -> TimeZone {
    name.and_then(|n| TimeZone::get(n).ok())
        .unwrap_or_else(TimeZone::system)
}

const DAYS: [(&str, u8); 7] = [
    ("mon", 0),
    ("tue", 1),
    ("wed", 2),
    ("thu", 3),
    ("fri", 4),
    ("sat", 5),
    ("sun", 6),
];

fn weekday_of(word: &str) -> Option<u8> {
    let w = word.trim_end_matches('s');
    let w = if w.len() >= 3 { &w[..3] } else { return None };
    DAYS.iter().find(|(n, _)| *n == w).map(|(_, i)| *i)
}

fn hm(h: i8, m: i8) -> String {
    let (hh, ampm) = match h {
        0 => (12, "AM"),
        1..=11 => (h, "AM"),
        12 => (12, "PM"),
        _ => (h - 12, "PM"),
    };
    format!("{hh}:{m:02} {ampm}")
}

fn ordinal(d: i8) -> String {
    let suffix = match (d % 10, d % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{d}{suffix}")
}

fn list(items: &[String]) -> String {
    match items.len() {
        0 => String::new(),
        1 => items[0].clone(),
        n => format!("{} and {}", items[..n - 1].join(", "), items[n - 1]),
    }
}

fn plural(n: i64, unit: &str) -> String {
    if n == 1 {
        format!("Every {unit}")
    } else {
        format!("Every {n} {unit}s")
    }
}

impl Schedule {
    pub fn describe(&self, tz: &TimeZone) -> String {
        let text = match self {
            Schedule::Every { ms } => {
                let m = ms / 60_000;
                if m % (7 * 1440) == 0 {
                    plural(m / (7 * 1440), "week")
                } else if m % 1440 == 0 {
                    plural(m / 1440, "day")
                } else if m % 60 == 0 {
                    plural(m / 60, "hour")
                } else {
                    plural(m, "minute")
                }
            }
            Schedule::Once { at } => Timestamp::from_millisecond(*at)
                .map(|t| {
                    let z = t.to_zoned_datetime(tz.clone());
                    format!(
                        "Once, {} {} at {}",
                        weekday_name(z.date().weekday()),
                        z.date(),
                        hm(z.datetime().hour(), z.datetime().minute())
                    )
                })
                .unwrap_or_else(|_| "Once".into()),
            Schedule::Calendar {
                times,
                weekdays,
                days,
                months,
                either_day,
            } => {
                let at = if times.len() > 6 {
                    let (a, b) = (times[0], times[times.len() - 1]);
                    let step = (times[1].0 as i32 * 60 + times[1].1 as i32)
                        - (a.0 as i32 * 60 + a.1 as i32);
                    format!(
                        "every {step} minutes from {} to {}",
                        hm(a.0, a.1),
                        hm(b.0, b.1)
                    )
                } else {
                    format!(
                        "at {}",
                        list(&times.iter().map(|(h, m)| hm(*h, *m)).collect::<Vec<_>>())
                    )
                };
                let dayspec = match (weekdays, days) {
                    (Some(w), None) if *w == vec![0, 1, 2, 3, 4] => "Weekdays".to_string(),
                    (Some(w), None) if *w == vec![5, 6] => "Weekends".to_string(),
                    (Some(w), None) => list(
                        &w.iter()
                            .map(|d| {
                                weekday_name(Weekday::from_monday_zero_offset(*d as i8).unwrap())
                                    .to_string()
                            })
                            .collect::<Vec<_>>(),
                    ),
                    (None, Some(d)) => format!(
                        "On the {} of {}",
                        list(&d.iter().map(|x| ordinal(*x)).collect::<Vec<_>>()),
                        if months.is_some() {
                            "some months"
                        } else {
                            "every month"
                        }
                    ),
                    (Some(_), Some(_)) => format!(
                        "On matching days ({})",
                        if *either_day {
                            "day or weekday"
                        } else {
                            "day and weekday"
                        }
                    ),
                    (None, None) => "Every day".to_string(),
                };
                format!("{dayspec} {at}")
            }
        };
        match tz.iana_name() {
            Some(n) => format!("{text} ({n})"),
            None => text,
        }
    }

    /// The first run strictly after `after` (epoch ms). `None` when there are no more.
    pub fn next_after(&self, after: i64, tz: &TimeZone) -> Option<i64> {
        match self {
            Schedule::Every { ms } => Some(after + ms),
            Schedule::Once { at } => (*at > after).then_some(*at),
            Schedule::Calendar {
                times,
                weekdays,
                days,
                months,
                either_day,
            } => {
                let start = Timestamp::from_millisecond(after)
                    .ok()?
                    .to_zoned_datetime(tz.clone());
                let mut date = start.date();
                for _ in 0..800 {
                    let wd = date.weekday().to_monday_zero_offset() as u8;
                    let month_ok = months.as_ref().is_none_or(|m| m.contains(&date.month()));
                    let wd_ok = weekdays.as_ref().is_none_or(|w| w.contains(&wd));
                    let day_ok = days.as_ref().is_none_or(|d| d.contains(&date.day()));
                    let matches = month_ok
                        && if *either_day && weekdays.is_some() && days.is_some() {
                            wd_ok || day_ok
                        } else {
                            wd_ok && day_ok
                        };
                    if matches {
                        for (h, m) in times {
                            let Ok(z) = date.at(*h, *m, 0, 0).to_zoned_datetime(tz.clone()) else {
                                continue;
                            };
                            let ts = z.timestamp().as_millisecond();
                            if ts > after {
                                return Some(ts);
                            }
                        }
                    }
                    date = date.tomorrow().ok()?;
                }
                None
            }
        }
    }
}

fn weekday_name(w: Weekday) -> &'static str {
    match w {
        Weekday::Monday => "Monday",
        Weekday::Tuesday => "Tuesday",
        Weekday::Wednesday => "Wednesday",
        Weekday::Thursday => "Thursday",
        Weekday::Friday => "Friday",
        Weekday::Saturday => "Saturday",
        Weekday::Sunday => "Sunday",
    }
}

/// Times in the text: `9am`, `9:30`, `21:00`, `at 9`, `noon`, `midnight`, `morning`…
fn times_in(s: &str) -> Result<Vec<(i8, i8)>> {
    let mut out = Vec::new();
    let mut push = |t: (i8, i8)| -> Result<()> {
        if !(0..24).contains(&t.0) || !(0..60).contains(&t.1) {
            bail!("{}:{:02} isn't a valid time", t.0, t.1);
        }
        if !out.contains(&t) {
            out.push(t);
        }
        Ok(())
    };
    let num = Regex::new(r"\b(\d{1,2})(?::(\d{2}))?(\s*(?:am|pm|a\.m\.|p\.m\.)\b)?").unwrap();
    for c in num.captures_iter(s) {
        let whole = c.get(0).unwrap();
        let after = &s[whole.end()..];
        // Not a time: dates, ordinals, intervals and counts.
        if after.starts_with('-') || after.starts_with(':') || s[..whole.start()].ends_with('-') {
            continue;
        }
        let mut h: i8 = c[1].parse()?;
        let m: i8 = c
            .get(2)
            .map(|m| m.as_str().parse())
            .transpose()?
            .unwrap_or(0);
        match c.get(3).map(|x| x.as_str().trim().starts_with('p')) {
            Some(pm) => {
                if !(1..=12).contains(&h) {
                    bail!("{h} isn't a valid hour with am/pm");
                }
                if pm && h != 12 {
                    h += 12;
                }
                if !pm && h == 12 {
                    h = 0;
                }
            }
            None if c.get(2).is_some() => {}
            // A bare number is an hour only right after "at" (at 9).
            None if s[..whole.start()].ends_with("at ") => {}
            None => continue,
        }
        push((h, m))?;
    }
    let words =
        Regex::new(r"\b(noon|midday|midnight|morning|afternoon|evening|night|tonight)\b").unwrap();
    for c in words.captures_iter(s) {
        push(match &c[1] {
            "noon" | "midday" => (12, 0),
            "midnight" => (0, 0),
            "morning" => (8, 0),
            "afternoon" => (14, 0),
            "evening" => (18, 0),
            _ => (21, 0),
        })?;
    }
    out.sort();
    Ok(out)
}

/// Weekdays named in the text (`mon`, `mondays`, `mon-fri`, `monday to friday`, `weekdays`…).
fn weekdays_in(s: &str) -> Option<Vec<u8>> {
    if Regex::new(r"\bweekdays?\b").unwrap().is_match(s) {
        return Some(vec![0, 1, 2, 3, 4]);
    }
    if Regex::new(r"\bweekends?\b").unwrap().is_match(s) {
        return Some(vec![5, 6]);
    }
    let name = r"(mon(?:day)?s?|tue(?:s(?:day)?)?s?|wed(?:nesday)?s?|thu(?:rs(?:day)?)?s?|fri(?:day)?s?|sat(?:urday)?s?|sun(?:day)?s?)";
    let mut out: Vec<u8> = Vec::new();
    let range = Regex::new(&format!(r"\b{name}\s*(?:-|–|to|through|thru)\s*{name}\b")).unwrap();
    let mut rest = s.to_string();
    for c in range.captures_iter(s) {
        let (a, b) = (weekday_of(&c[1])?, weekday_of(&c[2])?);
        let mut d = a;
        loop {
            if !out.contains(&d) {
                out.push(d);
            }
            if d == b {
                break;
            }
            d = (d + 1) % 7;
        }
        rest = rest.replace(&c[0], " ");
    }
    for c in Regex::new(&format!(r"\b{name}\b"))
        .unwrap()
        .captures_iter(&rest)
    {
        if let Some(d) = weekday_of(&c[1])
            && !out.contains(&d)
        {
            out.push(d);
        }
    }
    out.sort();
    (!out.is_empty()).then_some(out)
}

/// Days of the month: `the 1st`, `1st and 15th`, `on the 3rd`.
fn month_days_in(s: &str) -> Result<Option<Vec<i8>>> {
    let mut out = Vec::new();
    for c in Regex::new(r"\b(\d{1,2})(?:st|nd|rd|th)\b")
        .unwrap()
        .captures_iter(s)
    {
        let d: i8 = c[1].parse()?;
        if !(1..=31).contains(&d) {
            bail!("there's no day {d} in a month");
        }
        out.push(d);
    }
    if out.is_empty() && Regex::new(r"\blast day\b").unwrap().is_match(s) {
        bail!("\"last day of the month\" isn't supported yet; use the 28th, or a check script");
    }
    out.sort();
    out.dedup();
    Ok((!out.is_empty()).then_some(out))
}

fn unit_ms(unit: &str) -> Option<i64> {
    Some(match unit {
        "m" | "min" | "mins" | "minute" | "minutes" => 60_000,
        "h" | "hr" | "hrs" | "hour" | "hours" => 3_600_000,
        "d" | "day" | "days" => 86_400_000,
        "w" | "wk" | "week" | "weeks" => 7 * 86_400_000,
        _ => return None,
    })
}

fn local_ms(date: Date, (h, m): (i8, i8), tz: &TimeZone) -> Result<i64> {
    Ok(date
        .at(h, m, 0, 0)
        .to_zoned_datetime(tz.clone())?
        .timestamp()
        .as_millisecond())
}

fn fmt_once(ms: i64, tz: &TimeZone) -> String {
    let z = Timestamp::from_millisecond(ms)
        .unwrap()
        .to_zoned_datetime(tz.clone());
    format!(
        "{} {:02}:{:02}",
        z.date(),
        z.datetime().hour(),
        z.datetime().minute()
    )
}

/// Parses a schedule. `now` (epoch ms) anchors relative phrases.
pub fn parse(input: &str, tz: &TimeZone, now: i64) -> Result<When> {
    let s = input
        .trim()
        .trim_end_matches('.')
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if s.is_empty() {
        bail!("say when, for example: {EXAMPLES}");
    }
    let make = |schedule: Schedule, canonical: String| When {
        description: schedule.describe(tz),
        schedule,
        canonical,
    };
    // Cron: five fields.
    let fields: Vec<&str> = s.split(' ').collect();
    if fields.len() == 5
        && fields.iter().all(|f| {
            f.chars()
                .all(|c| c.is_ascii_alphanumeric() || "*,/-".contains(c))
        })
        && fields[0].chars().any(|c| c.is_ascii_digit() || c == '*')
    {
        return Ok(make(cron(&fields)?, input.trim().to_string()));
    }
    let today = Timestamp::from_millisecond(now)?
        .to_zoned_datetime(tz.clone())
        .date();
    // Absolute: 2026-12-24 18:00 (optionally "on"/"at").
    if let Some(c) = Regex::new(r"^(?:on |at )?(\d{4})-(\d{2})-(\d{2})(?:(?: at)? (.+))?$")
        .unwrap()
        .captures(&s)
    {
        let date = Date::new(c[1].parse()?, c[2].parse()?, c[3].parse()?)?;
        let t = match c.get(4) {
            Some(t) => *times_in(&format!("at {}", t.as_str()))?
                .first()
                .ok_or_else(|| anyhow!("couldn't read the time in \"{input}\""))?,
            None => (9, 0),
        };
        let at = local_ms(date, t, tz)?;
        return Ok(make(Schedule::Once { at }, fmt_once(at, tz)));
    }
    // Relative: in 2 hours.
    if let Some(c) = Regex::new(r"^in (\d+|an?|one) ?([a-z]+)$")
        .unwrap()
        .captures(&s)
    {
        let n: i64 = c[1].parse().unwrap_or(1);
        let unit = unit_ms(&c[2]).ok_or_else(|| anyhow!("unknown unit \"{}\"", &c[2]))?;
        let at = now + n * unit;
        return Ok(make(Schedule::Once { at }, fmt_once(at, tz)));
    }
    let times = times_in(&s)?;
    let recurring = Regex::new(r"\b(every|each|daily|hourly|weekly|monthly)\b|(mon|tue|wed|thu|fri|sat|sun)[a-z]*days\b|\bweekdays\b|\bweekends\b").unwrap().is_match(&s);
    // One-off: today / tomorrow / tonight / next friday / on friday.
    if !recurring {
        let day = if s.contains("tomorrow") {
            Some(today.tomorrow()?)
        } else if s.contains("today") || s.contains("tonight") {
            Some(today)
        } else if let Some(w) = weekdays_in(&s).filter(|w| w.len() == 1) {
            let mut d = today.tomorrow()?;
            while d.weekday().to_monday_zero_offset() as u8 != w[0] {
                d = d.tomorrow()?;
            }
            Some(d)
        } else {
            None
        };
        if let Some(day) = day {
            let t = times.first().copied().unwrap_or(if s.contains("tonight") {
                (21, 0)
            } else {
                (9, 0)
            });
            let at = local_ms(day, t, tz)?;
            if at <= now {
                bail!("that time has already passed");
            }
            return Ok(make(Schedule::Once { at }, fmt_once(at, tz)));
        }
        if !times.is_empty() && s.starts_with("at ") {
            // "at 5pm": the next 5pm.
            let mut at = local_ms(today, times[0], tz)?;
            if at <= now {
                at = local_ms(today.tomorrow()?, times[0], tz)?;
            }
            return Ok(make(Schedule::Once { at }, fmt_once(at, tz)));
        }
        bail!("couldn't understand \"{input}\". Try: {EXAMPLES}");
    }
    if let Some(c) = Regex::new(r"\b(?:every|each) (\d+) ([a-z]+)")
        .unwrap()
        .captures(&s)
        && unit_ms(&c[2]).is_none()
    {
        if c[2].starts_with("sec") {
            bail!("the shortest interval is one minute");
        }
        bail!(
            "couldn't understand \"{} {}\"; use minutes, hours, days or weeks",
            &c[1],
            &c[2]
        );
    }
    let weekdays = weekdays_in(&s);
    let days = month_days_in(&s)?;
    // Intervals: every 30 minutes, every 2 hours, hourly — optionally within a window.
    let interval = Regex::new(r"\b(?:every|each) (\d+|an?|one|other)? ?(m|mins?|minutes?|h|hrs?|hours?|d|days?|w|wks?|weeks?)\b").unwrap();
    let mut every_ms = if s.contains("hourly") {
        Some(3_600_000)
    } else {
        None
    };
    if let Some(c) = interval.captures(&s) {
        let n: i64 = match c.get(1).map(|m| m.as_str()) {
            Some("other") => 2,
            Some(x) => x.parse().unwrap_or(1),
            None => 1,
        };
        let unit = unit_ms(&c[2]).unwrap();
        // "every day" / "every week" with a time or weekday is a calendar schedule.
        let calendar_like = (unit >= 86_400_000 && n == 1)
            && (!times.is_empty() || weekdays.is_some() || unit == 86_400_000);
        if !calendar_like {
            every_ms = Some(n * unit);
        }
    }
    if let Some(ms) = every_ms {
        if ms < 60_000 {
            bail!("the shortest interval is one minute");
        }
        let window =
            Regex::new(r"\b(?:from|between) (.+?) (?:to|and|until|-) (.+?)(?: on | every |$)")
                .unwrap();
        if let Some(c) = window.captures(&s) {
            let (a, b) = (
                times_in(&format!("at {}", &c[1]))?,
                times_in(&format!("at {}", &c[2]))?,
            );
            let (Some(a), Some(b)) = (a.first(), b.first()) else {
                bail!("couldn't read the time window in \"{input}\"");
            };
            if ms >= 86_400_000 {
                bail!("a time window needs an interval shorter than a day");
            }
            let step = (ms / 60_000) as i32;
            let (start, end) = (a.0 as i32 * 60 + a.1 as i32, b.0 as i32 * 60 + b.1 as i32);
            if end <= start {
                bail!("the window must end after it starts");
            }
            let times: Vec<(i8, i8)> = (start..=end)
                .step_by(step as usize)
                .map(|m| ((m / 60) as i8, (m % 60) as i8))
                .collect();
            return Ok(make(
                Schedule::Calendar {
                    times,
                    weekdays,
                    days,
                    months: None,
                    either_day: false,
                },
                input.trim().to_string(),
            ));
        }
        if weekdays.is_some() || days.is_some() {
            bail!(
                "for an interval on certain days, give a time window, such as \"every 30 minutes from 9am to 5pm on weekdays\""
            );
        }
        return Ok(make(Schedule::Every { ms }, input.trim().to_string()));
    }
    // Calendar: days + times. Refuse rather than guess when nothing names a day or time.
    let monthly = s.contains("month");
    let daily = Regex::new(r"\b(day|daily|days|week|weekly)\b")
        .unwrap()
        .is_match(&s);
    if times.is_empty() && weekdays.is_none() && days.is_none() && !monthly && !daily {
        bail!("couldn't understand \"{input}\". Try: {EXAMPLES}");
    }
    let days = if monthly && days.is_none() {
        Some(vec![1])
    } else {
        days
    };
    if s.contains("weekly") && weekdays.is_none() && times.is_empty() {
        bail!("say which day for a weekly routine, such as \"every monday at 9am\"");
    }
    let times = if times.is_empty() {
        vec![(9, 0)]
    } else {
        times
    };
    Ok(make(
        Schedule::Calendar {
            times,
            weekdays,
            days,
            months: None,
            either_day: false,
        },
        input.trim().to_string(),
    ))
}

fn cron(fields: &[&str]) -> Result<Schedule> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let field =
        |f: &str, lo: i32, hi: i32, names: &[&str], base: i32| -> Result<Option<Vec<i32>>> {
            if f == "*" {
                return Ok(None);
            }
            let mut out = Vec::new();
            for part in f.split(',') {
                let (range, step) = match part.split_once('/') {
                    Some((r, s)) => (
                        r,
                        s.parse::<i32>()
                            .map_err(|_| anyhow!("bad step in cron field `{f}`"))?,
                    ),
                    None => (part, 1),
                };
                let value = |v: &str| -> Result<i32> {
                    if let Some(i) = names.iter().position(|n| v.starts_with(n)) {
                        return Ok(i as i32 + base);
                    }
                    v.parse()
                        .map_err(|_| anyhow!("bad value `{v}` in cron field `{f}`"))
                };
                let (a, b) = if range == "*" {
                    (lo, hi)
                } else if let Some((a, b)) = range.split_once('-') {
                    (value(a)?, value(b)?)
                } else {
                    let v = value(range)?;
                    (v, if step > 1 { hi } else { v })
                };
                if a < lo || b > hi || a > b || step < 1 {
                    bail!("cron field `{f}` is out of range ({lo}–{hi})");
                }
                out.extend((a..=b).step_by(step as usize));
            }
            out.sort();
            out.dedup();
            Ok(Some(out))
        };
    let mins = field(fields[0], 0, 59, &[], 0)?.unwrap_or_else(|| (0..60).collect());
    let hours = field(fields[1], 0, 23, &[], 0)?.unwrap_or_else(|| (0..24).collect());
    let days = field(fields[2], 1, 31, &[], 0)?;
    let months = field(fields[3], 1, 12, &MONTHS, 1)?;
    let dows = field(
        fields[4],
        0,
        7,
        &["sun", "mon", "tue", "wed", "thu", "fri", "sat"],
        0,
    )?;
    let mut times = Vec::new();
    for h in &hours {
        for m in &mins {
            times.push((*h as i8, *m as i8));
        }
    }
    // Cron weekdays: 0 and 7 are Sunday; ours: Monday = 0.
    let weekdays = dows.map(|d| {
        let mut w: Vec<u8> = d.iter().map(|x| ((x + 6) % 7) as u8).collect();
        w.sort();
        w.dedup();
        w
    });
    Ok(Schedule::Calendar {
        either_day: days.is_some() && weekdays.is_some(),
        times,
        weekdays,
        days: days.map(|d| d.into_iter().map(|x| x as i8).collect()),
        months: months.map(|m| m.into_iter().map(|x| x as i8).collect()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tz() -> TimeZone {
        TimeZone::get("Australia/Perth").unwrap()
    }
    /// Monday 2026-11-30 10:00 Perth.
    fn now() -> i64 {
        local_ms(Date::new(2026, 11, 30).unwrap(), (10, 0), &tz()).unwrap()
    }
    fn next(text: &str) -> String {
        let w = parse(text, &tz(), now()).unwrap();
        fmt_once(w.schedule.next_after(now(), &tz()).unwrap(), &tz())
    }

    #[test]
    fn everyday_phrases() {
        assert_eq!(next("every day at 9am"), "2026-12-01 09:00");
        assert_eq!(next("daily at 7:30"), "2026-12-01 07:30");
        assert_eq!(next("every weekday at 9am"), "2026-12-01 09:00");
        assert_eq!(next("every weekend at 10"), "2026-12-05 10:00");
        assert_eq!(next("every mon, wed and fri at 6pm"), "2026-11-30 18:00");
        assert_eq!(next("mondays and thursdays at 9"), "2026-12-03 09:00");
        assert_eq!(next("every monday to friday at noon"), "2026-11-30 12:00");
        assert_eq!(next("every day at 9am and 5pm"), "2026-11-30 17:00");
        assert_eq!(next("every morning"), "2026-12-01 08:00");
        assert_eq!(next("every month on the 15th at 8:00"), "2026-12-15 08:00");
        assert_eq!(
            next("on the 1st and 15th of every month at 9"),
            "2026-12-01 09:00"
        );
        assert_eq!(next("monthly"), "2026-12-01 09:00");
        assert_eq!(next("every 30 minutes"), "2026-11-30 10:30");
        assert_eq!(next("every 2 hours"), "2026-11-30 12:00");
        assert_eq!(next("hourly"), "2026-11-30 11:00");
        assert_eq!(
            next("every 15 minutes from 9am to 5pm on weekdays"),
            "2026-11-30 10:15"
        );
        assert_eq!(next("tomorrow at 3pm"), "2026-12-01 15:00");
        assert_eq!(next("in 2 hours"), "2026-11-30 12:00");
        assert_eq!(next("on friday at 10am"), "2026-12-04 10:00");
        assert_eq!(next("2026-12-24 18:00"), "2026-12-24 18:00");
        assert_eq!(next("at 5pm"), "2026-11-30 17:00");
        assert_eq!(next("tonight"), "2026-11-30 21:00");
        assert_eq!(next("every day at 9:30pm"), "2026-11-30 21:30");
        assert_eq!(next("every day at 21:15"), "2026-11-30 21:15");
    }

    #[test]
    fn cron_expressions() {
        assert_eq!(next("30 7 * * *"), "2026-12-01 07:30");
        assert_eq!(next("*/20 * * * *"), "2026-11-30 10:20");
        assert_eq!(next("0 9 * * 1-5"), "2026-12-01 09:00");
        assert_eq!(next("0 9 * * sun"), "2026-12-06 09:00");
        assert_eq!(next("0 0 1 jan *"), "2027-01-01 00:00");
        assert!(parse("61 * * * *", &tz(), now()).is_err());
    }

    #[test]
    fn descriptions_and_errors() {
        let d = |t: &str| parse(t, &tz(), now()).unwrap().description;
        assert_eq!(
            d("every weekday at 9am"),
            "Weekdays at 9:00 AM (Australia/Perth)"
        );
        assert_eq!(d("every 30 minutes"), "Every 30 minutes (Australia/Perth)");
        assert_eq!(
            d("every mon and thu at 6:30pm"),
            "Monday and Thursday at 6:30 PM (Australia/Perth)"
        );
        assert_eq!(
            parse("in 2 hours", &tz(), now()).unwrap().canonical,
            "2026-11-30 12:00"
        );
        assert!(parse("whenever you like", &tz(), now()).is_err());
        assert!(parse("every 30 seconds", &tz(), now()).is_err());
        assert!(parse("yesterday at 3pm", &tz(), now()).is_err());
    }

    #[test]
    fn local_time_survives_daylight_saving() {
        let ny = TimeZone::get("America/New_York").unwrap();
        // Saturday before the 2026 spring-forward (March 8).
        let sat = local_ms(Date::new(2026, 3, 7).unwrap(), (10, 0), &ny).unwrap();
        let w = parse("every day at 9am", &ny, sat).unwrap();
        let sun = w.schedule.next_after(sat, &ny).unwrap();
        let mon = w.schedule.next_after(sun, &ny).unwrap();
        assert_eq!(fmt_once(sun, &ny), "2026-03-08 09:00");
        assert_eq!(fmt_once(mon, &ny), "2026-03-09 09:00");
        assert_eq!(
            mon - sun,
            24 * 3_600_000,
            "same wall time, 24 real hours apart"
        );
    }
}
