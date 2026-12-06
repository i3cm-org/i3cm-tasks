//! A small subset of iCalendar recurrence rules (RFC 5545) for task series.
//!
//! Supported: `FREQ=DAILY|WEEKLY|MONTHLY|YEARLY`, `INTERVAL`, `BYDAY` (weekdays; with an ordinal
//! such as `1MO` or `-1FR` for `MONTHLY`), `BYMONTHDAY` (also negative, counted from the month's
//! end), `UNTIL`, `COUNT` (kept in the rule; the caller counts the occurrences). `YEARLY` takes
//! no `BY…` parts. Dates that do not exist (e.g. day 31 in a 30-day month) are skipped, as
//! RFC 5545 requires. Computation is in UTC; the time of day of the anchor is kept.

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Utc, Weekday};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

/// A weekday in `BYDAY`, with an optional ordinal (`1MO` = first Monday, `-1FR` = last Friday).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByDay {
    pub nth: Option<i32>,
    pub day: Weekday,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub freq: Freq,
    pub interval: u32,
    pub by_day: Vec<ByDay>,
    pub by_month_day: Vec<i32>,
    pub until: Option<DateTime<Utc>>,
    /// Number of occurrences of the whole series, the first one included.
    pub count: Option<u32>,
}

/// Why a rule cannot be used; `part` names the offending part of the rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleError {
    pub part: String,
    pub reason: &'static str,
}

fn bad(part: &str, reason: &'static str) -> RuleError {
    RuleError {
        part: part.to_string(),
        reason,
    }
}

fn weekday(s: &str) -> Option<Weekday> {
    Some(match s {
        "MO" => Weekday::Mon,
        "TU" => Weekday::Tue,
        "WE" => Weekday::Wed,
        "TH" => Weekday::Thu,
        "FR" => Weekday::Fri,
        "SA" => Weekday::Sat,
        "SU" => Weekday::Sun,
        _ => return None,
    })
}

fn parse_until(v: &str) -> Option<DateTime<Utc>> {
    let v = v.trim_end_matches('Z');
    if let Ok(dt) = NaiveDateTime::parse_from_str(v, "%Y%m%dT%H%M%S") {
        return Some(dt.and_utc());
    }
    // a date alone means the whole day
    NaiveDate::parse_from_str(v, "%Y%m%d").ok().map(|d| {
        d.and_time(NaiveTime::from_hms_opt(23, 59, 59).unwrap())
            .and_utc()
    })
}

impl Rule {
    pub fn parse(text: &str) -> Result<Rule, RuleError> {
        let text = text.trim().trim_start_matches("RRULE:");
        let (mut freq, mut interval, mut by_day, mut by_month_day, mut until, mut count) =
            (None, 1u32, vec![], vec![], None, None);
        for part in text.split(';').filter(|p| !p.is_empty()) {
            let (k, v) = part
                .split_once('=')
                .ok_or_else(|| bad(part, "not KEY=VALUE"))?;
            match k {
                "FREQ" => {
                    freq = Some(match v {
                        "DAILY" => Freq::Daily,
                        "WEEKLY" => Freq::Weekly,
                        "MONTHLY" => Freq::Monthly,
                        "YEARLY" => Freq::Yearly,
                        _ => return Err(bad(part, "unsupported frequency")),
                    })
                }
                "INTERVAL" => {
                    interval = v
                        .parse()
                        .ok()
                        .filter(|n: &u32| *n >= 1)
                        .ok_or_else(|| bad(part, "INTERVAL must be a positive number"))?
                }
                "BYDAY" => {
                    for d in v.split(',') {
                        let (n, wd) = d.split_at(d.len().saturating_sub(2));
                        let day = weekday(wd).ok_or_else(|| bad(part, "unknown weekday"))?;
                        let nth = if n.is_empty() {
                            None
                        } else {
                            Some(
                                n.trim_start_matches('+')
                                    .parse::<i32>()
                                    .ok()
                                    .filter(|x| *x != 0 && x.abs() <= 5)
                                    .ok_or_else(|| bad(part, "ordinal must be 1..5 or -5..-1"))?,
                            )
                        };
                        by_day.push(ByDay { nth, day });
                    }
                }
                "BYMONTHDAY" => {
                    for d in v.split(',') {
                        by_month_day.push(
                            d.parse::<i32>()
                                .ok()
                                .filter(|x| *x != 0 && x.abs() <= 31)
                                .ok_or_else(|| bad(part, "day must be 1..31 or -31..-1"))?,
                        );
                    }
                }
                "UNTIL" => {
                    until =
                        Some(parse_until(v).ok_or_else(|| {
                            bad(part, "UNTIL must be YYYYMMDD or YYYYMMDDTHHMMSSZ")
                        })?)
                }
                "COUNT" => {
                    count = Some(
                        v.parse::<u32>()
                            .ok()
                            .filter(|n| *n >= 1)
                            .ok_or_else(|| bad(part, "COUNT must be a positive number"))?,
                    );
                }
                "WKST" if v == "MO" => {}
                _ => return Err(bad(part, "unsupported part")),
            }
        }
        let freq = freq.ok_or_else(|| bad("FREQ", "FREQ is required"))?;
        if by_day.iter().any(|d| d.nth.is_some()) && freq != Freq::Monthly {
            return Err(bad("BYDAY", "ordinals only with FREQ=MONTHLY"));
        }
        if freq == Freq::Yearly && (!by_day.is_empty() || !by_month_day.is_empty()) {
            return Err(bad(
                "FREQ=YEARLY",
                "no BYDAY or BYMONTHDAY with FREQ=YEARLY",
            ));
        }
        Ok(Rule {
            freq,
            interval,
            by_day,
            by_month_day,
            until,
            count,
        })
    }

    /// The first date of the series strictly after `anchor`'s day, at `anchor`'s time of day, or
    /// `None` when the series ends (`UNTIL`) or no date is found within 1000 periods.
    pub fn next_after(&self, anchor: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let day = anchor.date_naive();
        for k in 0..1000u32 {
            let step = k.checked_mul(self.interval)?;
            let mut candidates = self.candidates(day, step);
            candidates.sort();
            if let Some(d) = candidates.into_iter().find(|d| *d > day) {
                let next = d.and_time(anchor.time()).and_utc();
                return match self.until {
                    Some(u) if next > u => None,
                    _ => Some(next),
                };
            }
        }
        None
    }

    /// Dates of the period `step` periods after the anchor's period.
    fn candidates(&self, anchor: NaiveDate, step: u32) -> Vec<NaiveDate> {
        match self.freq {
            Freq::Daily => {
                let d = anchor + Duration::days(step as i64);
                if self.day_matches(d) { vec![d] } else { vec![] }
            }
            Freq::Weekly => {
                let monday = anchor
                    - Duration::days(anchor.weekday().num_days_from_monday() as i64)
                    + Duration::weeks(step as i64);
                let days: Vec<NaiveDate> = if self.by_day.is_empty() {
                    vec![monday + Duration::days(anchor.weekday().num_days_from_monday() as i64)]
                } else {
                    self.by_day
                        .iter()
                        .map(|b| monday + Duration::days(b.day.num_days_from_monday() as i64))
                        .collect()
                };
                days.into_iter()
                    .filter(|d| self.month_day_matches(*d))
                    .collect()
            }
            Freq::Monthly => {
                let Some(first) = add_months(anchor.with_day(1).unwrap(), step) else {
                    return vec![];
                };
                let len = month_len(first);
                let by_md: Vec<NaiveDate> = self
                    .by_month_day
                    .iter()
                    .filter_map(|&n| resolve_month_day(first, len, n))
                    .collect();
                let by_wd: Vec<NaiveDate> = self
                    .by_day
                    .iter()
                    .flat_map(|b| month_weekdays(first, len, *b))
                    .collect();
                match (self.by_month_day.is_empty(), self.by_day.is_empty()) {
                    (true, true) => first.with_day(anchor.day()).into_iter().collect(),
                    (false, true) => by_md,
                    (true, false) => by_wd,
                    (false, false) => by_wd.into_iter().filter(|d| by_md.contains(d)).collect(),
                }
            }
            Freq::Yearly => anchor
                .with_year(anchor.year() + step as i32)
                .into_iter()
                .collect(),
        }
    }

    fn day_matches(&self, d: NaiveDate) -> bool {
        (self.by_day.is_empty() || self.by_day.iter().any(|b| b.day == d.weekday()))
            && self.month_day_matches(d)
    }

    fn month_day_matches(&self, d: NaiveDate) -> bool {
        let first = d.with_day(1).unwrap();
        self.by_month_day.is_empty()
            || self
                .by_month_day
                .iter()
                .any(|&n| resolve_month_day(first, month_len(first), n) == Some(d))
    }
}

fn add_months(first: NaiveDate, n: u32) -> Option<NaiveDate> {
    let total = first.year() as i64 * 12 + first.month0() as i64 + n as i64;
    NaiveDate::from_ymd_opt((total / 12) as i32, (total % 12) as u32 + 1, 1)
}

fn month_len(first: NaiveDate) -> u32 {
    let next = add_months(first, 1).unwrap();
    (next - first).num_days() as u32
}

fn resolve_month_day(first: NaiveDate, len: u32, n: i32) -> Option<NaiveDate> {
    let day = if n > 0 { n } else { len as i32 + 1 + n };
    if day < 1 || day > len as i32 {
        None
    } else {
        first.with_day(day as u32)
    }
}

fn month_weekdays(first: NaiveDate, len: u32, b: ByDay) -> Vec<NaiveDate> {
    let all: Vec<NaiveDate> = (0..len)
        .map(|i| first + Duration::days(i as i64))
        .filter(|d| d.weekday() == b.day)
        .collect();
    match b.nth {
        None => all,
        Some(n) if n > 0 => all.get(n as usize - 1).copied().into_iter().collect(),
        Some(n) => all
            .len()
            .checked_sub(n.unsigned_abs() as usize)
            .and_then(|i| all.get(i))
            .copied()
            .into_iter()
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn next(rule: &str, anchor: &str) -> Option<String> {
        Rule::parse(rule)
            .unwrap()
            .next_after(at(anchor))
            .map(|d| d.to_rfc3339())
    }

    #[test]
    fn daily_with_interval_keeps_time() {
        assert_eq!(
            next("FREQ=DAILY;INTERVAL=3", "2026-11-27T09:30:00Z").unwrap(),
            "2026-11-30T09:30:00+00:00"
        );
    }

    #[test]
    fn daily_limited_to_workdays() {
        // Friday -> Monday
        assert_eq!(
            next("FREQ=DAILY;BYDAY=MO,TU,WE,TH,FR", "2026-11-27T08:00:00Z").unwrap(),
            "2026-11-30T08:00:00+00:00"
        );
    }

    #[test]
    fn weekly_same_weekday() {
        assert_eq!(
            next("FREQ=WEEKLY", "2026-11-27T10:00:00Z").unwrap(),
            "2026-12-04T10:00:00+00:00"
        );
    }

    #[test]
    fn weekly_several_days_and_interval() {
        // Thursday 2026-11-26; next in the same week is Friday
        assert_eq!(
            next("FREQ=WEEKLY;INTERVAL=2;BYDAY=TU,FR", "2026-11-26T10:00:00Z").unwrap(),
            "2026-11-27T10:00:00+00:00"
        );
        // Friday: the next one is Tuesday two weeks on
        assert_eq!(
            next("FREQ=WEEKLY;INTERVAL=2;BYDAY=TU,FR", "2026-11-27T10:00:00Z").unwrap(),
            "2026-12-08T10:00:00+00:00"
        );
    }

    #[test]
    fn monthly_same_day() {
        assert_eq!(
            next("FREQ=MONTHLY", "2026-11-15T00:00:00Z").unwrap(),
            "2026-12-15T00:00:00+00:00"
        );
    }

    #[test]
    fn monthly_first_monday() {
        assert_eq!(
            next("FREQ=MONTHLY;BYDAY=1MO", "2026-11-02T09:00:00Z").unwrap(),
            "2026-12-07T09:00:00+00:00"
        );
    }

    #[test]
    fn monthly_last_friday() {
        assert_eq!(
            next("FREQ=MONTHLY;BYDAY=-1FR", "2026-11-27T09:00:00Z").unwrap(),
            "2026-12-25T09:00:00+00:00"
        );
    }

    #[test]
    fn monthly_day_31_skips_short_months() {
        assert_eq!(
            next("FREQ=MONTHLY;BYMONTHDAY=31", "2027-01-31T12:00:00Z").unwrap(),
            "2027-03-31T12:00:00+00:00"
        );
    }

    #[test]
    fn monthly_last_day_of_month() {
        assert_eq!(
            next("FREQ=MONTHLY;BYMONTHDAY=-1", "2027-01-31T12:00:00Z").unwrap(),
            "2027-02-28T12:00:00+00:00"
        );
    }

    #[test]
    fn monthly_same_day_skips_missing() {
        assert_eq!(
            next("FREQ=MONTHLY", "2027-01-31T12:00:00Z").unwrap(),
            "2027-03-31T12:00:00+00:00"
        );
    }

    #[test]
    fn monthly_friday_the_13th() {
        assert_eq!(
            next(
                "FREQ=MONTHLY;BYDAY=FR;BYMONTHDAY=13",
                "2026-11-13T00:00:00Z"
            )
            .unwrap(),
            "2027-08-13T00:00:00+00:00"
        );
    }

    #[test]
    fn yearly_and_leap_day() {
        assert_eq!(
            next("FREQ=YEARLY", "2026-11-27T00:00:00Z").unwrap(),
            "2027-11-27T00:00:00+00:00"
        );
        assert_eq!(
            next("FREQ=YEARLY", "2028-02-29T00:00:00Z").unwrap(),
            "2032-02-29T00:00:00+00:00"
        );
    }

    #[test]
    fn until_ends_the_series() {
        assert_eq!(
            next("FREQ=MONTHLY;UNTIL=20261231", "2026-12-15T00:00:00Z"),
            None
        );
        assert!(next("FREQ=MONTHLY;UNTIL=20261231", "2026-11-15T00:00:00Z").is_some());
        assert_eq!(
            next("FREQ=DAILY;UNTIL=20261128T000000Z", "2026-11-27T09:00:00Z"),
            None
        );
    }

    #[test]
    fn count_is_kept() {
        assert_eq!(Rule::parse("FREQ=WEEKLY;COUNT=5").unwrap().count, Some(5));
        assert!(Rule::parse("FREQ=WEEKLY;COUNT=0").is_err());
    }

    #[test]
    fn rejects_unsupported_parts() {
        for (rule, part) in [
            ("FREQ=HOURLY", "FREQ=HOURLY"),
            ("FREQ=MONTHLY;BYSETPOS=1", "BYSETPOS=1"),
            ("FREQ=YEARLY;BYMONTH=3", "BYMONTH=3"),
            ("FREQ=WEEKLY;BYDAY=1MO", "BYDAY"),
            ("FREQ=YEARLY;BYDAY=MO", "FREQ=YEARLY"),
            ("INTERVAL=2", "FREQ"),
            ("FREQ=DAILY;INTERVAL=0", "INTERVAL=0"),
            ("FREQ=DAILY;BYDAY=XX", "BYDAY=XX"),
        ] {
            assert_eq!(Rule::parse(rule).unwrap_err().part, part, "{rule}");
        }
    }
}
