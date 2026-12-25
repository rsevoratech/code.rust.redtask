//! Reads calendars in iCalendar form and lists what happens between two days.
use crate::date::{Date, DAY};

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub title: String,
    pub place: String,
    /// Local seconds.
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
}

#[derive(Default, Clone)]
struct Raw {
    title: String,
    place: String,
    start: Option<(i64, bool)>,
    end: Option<i64>,
    rule: String,
    skip: Vec<i64>,
    recurrence_id: Option<i64>,
    uid: String,
    cancelled: bool,
}

fn unescape(s: &str) -> String {
    s.replace("\\n", " ").replace("\\N", " ").replace("\\,", ",").replace("\\;", ";").replace("\\\\", "\\").trim().to_string()
}

/// `20261224T150000Z`, `20261224T150000`, `20261224`. Returns local seconds and "is a whole day".
fn stamp(v: &str, to_local: &dyn Fn(i64) -> i64) -> Option<(i64, bool)> {
    let n = |a: usize, b: usize| v.get(a..b)?.parse::<i64>().ok();
    let d = Date::new(n(0, 4)? as i32, n(4, 6)? as u8, n(6, 8)? as u8);
    if !(1..=12).contains(&d.m) || d.d == 0 || d.d > d.month_len() {
        return None;
    }
    if v.len() < 15 {
        return Some((d.days() * DAY, true));
    }
    let t = d.days() * DAY + n(9, 11)? * 3600 + n(11, 13)? * 60 + n(13, 15)?;
    Some((if v.ends_with('Z') { to_local(t) } else { t }, false))
}

/// Everything touching `from..to` (days, `to` excluded). `to_local` turns UTC seconds into local ones.
pub fn events(text: &str, from: Date, to: Date, to_local: &dyn Fn(i64) -> i64) -> Vec<Event> {
    let unfolded = text.replace("\r\n", "\n").replace("\n ", "").replace("\n\t", "");
    let mut raws: Vec<Raw> = Vec::new();
    let mut cur: Option<Raw> = None;
    let mut nested = 0;
    for line in unfolded.lines() {
        let Some((head, val)) = line.split_once(':') else { continue };
        let name = head.split(';').next().unwrap_or("").to_ascii_uppercase();
        match (name.as_str(), val) {
            ("BEGIN", "VEVENT") => cur = Some(Raw::default()),
            ("END", "VEVENT") => raws.extend(cur.take()),
            ("BEGIN", _) if cur.is_some() => nested += 1,
            ("END", _) if cur.is_some() => nested -= 1,
            _ => {}
        }
        let Some(r) = cur.as_mut().filter(|_| nested == 0) else { continue };
        match name.as_str() {
            "SUMMARY" => r.title = unescape(val),
            "LOCATION" => r.place = unescape(val),
            "DTSTART" => r.start = stamp(val, to_local),
            "DTEND" => r.end = stamp(val, to_local).map(|s| s.0),
            "RRULE" => r.rule = val.to_string(),
            "EXDATE" => r.skip.extend(val.split(',').filter_map(|v| stamp(v, to_local)).map(|s| s.0)),
            "RECURRENCE-ID" => r.recurrence_id = stamp(val, to_local).map(|s| s.0),
            "UID" => r.uid = val.to_string(),
            "STATUS" => r.cancelled = val.eq_ignore_ascii_case("CANCELLED"),
            _ => {}
        }
    }
    let moved: Vec<(String, i64)> = raws.iter().filter_map(|r| r.recurrence_id.map(|t| (r.uid.clone(), t))).collect();
    let (lo, hi) = (from.days() * DAY, to.days() * DAY);
    let mut out = Vec::new();
    for r in &raws {
        let Some((start, all_day)) = r.start else { continue };
        if r.cancelled {
            continue;
        }
        let len = (r.end.unwrap_or(start + if all_day { DAY } else { 0 }) - start).max(0);
        let mut push = |s: i64| {
            let gone = r.skip.contains(&s) || r.recurrence_id.is_none() && moved.iter().any(|m| m.0 == r.uid && m.1 == s);
            if !gone && s < hi && (s + len > lo || s >= lo) {
                out.push(Event { title: r.title.clone(), place: r.place.clone(), start: s, end: s + len, all_day });
            }
        };
        if r.rule.is_empty() || r.recurrence_id.is_some() {
            push(start);
        } else {
            repeat(&r.rule, start, lo - len, hi, to_local, &mut push);
        }
    }
    out.sort_by(|a, b| (a.start, &a.title).cmp(&(b.start, &b.title)));
    out
}

fn repeat(rule: &str, start: i64, lo: i64, hi: i64, to_local: &dyn Fn(i64) -> i64, push: &mut dyn FnMut(i64)) {
    let get = |k: &str| rule.split(';').find_map(|p| p.split_once('=').filter(|x| x.0 == k).map(|x| x.1));
    let step = get("INTERVAL").and_then(|v| v.parse::<i64>().ok()).unwrap_or(1).max(1);
    let mut left = get("COUNT").and_then(|v| v.parse::<i64>().ok()).unwrap_or(i64::MAX);
    let until = get("UNTIL").and_then(|v| stamp(v, to_local)).map(|(t, day)| if day { t + DAY - 1 } else { t }).unwrap_or(i64::MAX);
    let (d0, tod) = (Date::of(start), start.rem_euclid(DAY));
    let names = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];
    let by: Vec<(i64, usize)> = get("BYDAY")
        .map(|v| {
            v.split(',')
                .filter_map(|x| {
                    let (n, d) = x.split_at_checked(x.len().checked_sub(2)?)?;
                    Some((n.parse().unwrap_or(0), names.iter().position(|m| *m == d)?))
                })
                .collect()
        })
        .unwrap_or_default();
    let places: Vec<i64> = get("BYSETPOS").map(|v| v.split(',').filter_map(|n| n.parse().ok()).collect()).unwrap_or_default();
    let freq = get("FREQ").unwrap_or("");
    let mut emit = |d: Date| -> bool {
        let t = d.days() * DAY + tod;
        if t < start {
            return true;
        }
        if t > until || t >= hi || left <= 0 {
            return false;
        }
        left -= 1;
        if t >= lo {
            push(t);
        }
        true
    };
    // Bounded: 200 years of daily events.
    for i in 0..73_000i64 {
        let k = i * step;
        let go = match freq {
            "DAILY" => emit(d0.add(k)),
            "WEEKLY" if by.is_empty() => emit(d0.add(7 * k)),
            "WEEKLY" => {
                let mon = d0.week_start(true).add(7 * k);
                let mut days: Vec<usize> = by.iter().map(|b| b.1).collect();
                days.sort();
                days.into_iter().all(|w| emit(mon.add(w as i64)))
            }
            "MONTHLY" => {
                let first = Date { d: 1, ..d0 }.add_months(k as i32);
                if by.is_empty() {
                    let d = Date { d: d0.d, ..first };
                    if d.d <= first.month_len() {
                        emit(d)
                    } else {
                        first.days() * DAY < hi
                    }
                } else {
                    let len = first.month_len() as i64;
                    let weekday = first.weekday();
                    // Visit each matching date once, in order, before applying COUNT and UNTIL.
                    let days: Vec<i64> = (0..len)
                        .filter(|&day| {
                            let w = (weekday + day as usize) % 7;
                            let nth = day / 7 + 1;
                            let from_end = -((len - 1 - day) / 7 + 1);
                            by.iter().any(|&(n, weekday)| w == weekday && (n == 0 || n == nth || n == from_end))
                        })
                        .collect();
                    // "The second Tuesday" is `BYDAY=TU;BYSETPOS=2` in some programs, "the last working day" in all of them.
                    let n = days.len() as i64;
                    days.iter().zip(1..).all(|(&day, i)| if places.is_empty() || places.contains(&i) || places.contains(&(i - n - 1)) { emit(first.add(day)) } else { true })
                }
            }
            "YEARLY" => {
                let d = Date { y: d0.y + k as i32, ..d0 };
                if d.d <= d.month_len() {
                    emit(d)
                } else {
                    true
                }
            }
            _ => {
                emit(d0);
                false
            }
        };
        if !go {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn list(body: &str, from: Date, days: i64) -> Vec<(String, String)> {
        let t = format!("BEGIN:VCALENDAR\r\n{}\r\nEND:VCALENDAR", body.replace('\n', "\r\n"));
        events(&t, from, from.add(days), &|u| u + 3600).into_iter().map(|e| (e.title, format!("{} {}", Date::of(e.start).key(), crate::date::clock(crate::date::minutes(e.start), true)))).collect()
    }
    #[test]
    fn single_folded_and_utc() {
        let r = list("BEGIN:VEVENT\nSUMMARY:Design\\, rev\n iew\nDTSTART:20261224T130000Z\nDTEND:20261224T140000Z\nBEGIN:VALARM\nSUMMARY:no\nEND:VALARM\nEND:VEVENT", Date::new(2026, 12, 24), 1);
        assert_eq!(r, [("Design, review".to_string(), "2026-12-24 14:00".to_string())]);
    }
    #[test]
    fn weekly_with_exceptions_and_moves() {
        let r = list(
            "BEGIN:VEVENT\nUID:a\nSUMMARY:Standup\nDTSTART;TZID=Europe/Warsaw:20261130T093000\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE,FR\nEXDATE;TZID=Europe/Warsaw:20261225T093000\nEND:VEVENT\nBEGIN:VEVENT\nUID:a\nRECURRENCE-ID:20261223T093000\nSUMMARY:Standup late\nDTSTART:20261223T110000\nEND:VEVENT",
            Date::new(2026, 12, 21), 7);
        assert_eq!(r.iter().map(|x| x.1.as_str()).collect::<Vec<_>>(), ["2026-12-21 9:30", "2026-12-23 11:00"]);
    }
    #[test]
    fn rules() {
        let one =
            |rule: &str, start: &str, from: Date, days| list(&format!("BEGIN:VEVENT\nSUMMARY:x\nDTSTART:{start}\nRRULE:{rule}\nEND:VEVENT"), from, days).into_iter().map(|x| x.1).collect::<Vec<_>>();
        assert_eq!(one("FREQ=DAILY;COUNT=3", "20261224T100000", Date::new(2026, 12, 20), 30).len(), 3);
        assert_eq!(one("FREQ=DAILY;INTERVAL=2;UNTIL=20261230", "20261224T100000", Date::new(2026, 12, 20), 30).len(), 4);
        assert_eq!(one("FREQ=MONTHLY;BYDAY=-1FR", "20261127T100000", Date::new(2026, 12, 1), 31), ["2026-12-25 10:00"]);
        assert_eq!(one("FREQ=MONTHLY;BYDAY=2TU", "20261110T100000", Date::new(2026, 12, 1), 31), ["2026-12-08 10:00"]);
        assert_eq!(one("FREQ=MONTHLY", "20260131T100000", Date::new(2026, 3, 1), 31), ["2026-03-31 10:00"]);
        assert_eq!(one("FREQ=YEARLY", "19900315", Date::new(2027, 3, 1), 31), ["2027-03-15 0:00"]);
        assert_eq!(one("FREQ=SECONDLY", "20261224T100000", Date::new(2026, 12, 24), 1).len(), 1);
    }
    #[test]
    fn monthly_plain_weekdays_include_every_match() {
        let r = list("BEGIN:VEVENT\nSUMMARY:x\nDTSTART:20261207T090000\nRRULE:FREQ=MONTHLY;BYDAY=MO;COUNT=5\nEND:VEVENT", Date::new(2026, 12, 1), 50);
        assert_eq!(r.iter().map(|e| e.1.as_str()).collect::<Vec<_>>(), ["2026-12-07 9:00", "2026-12-14 9:00", "2026-12-21 9:00", "2026-12-28 9:00", "2027-01-04 9:00",]);
    }
    #[test]
    fn monthly_weekdays_are_counted_in_date_order() {
        let r = list("BEGIN:VEVENT\nSUMMARY:x\nDTSTART:20261207T090000\nRRULE:FREQ=MONTHLY;BYDAY=-1FR,1MO;COUNT=3\nEND:VEVENT", Date::new(2026, 12, 1), 62);
        assert_eq!(r.iter().map(|e| e.1.as_str()).collect::<Vec<_>>(), ["2026-12-07 9:00", "2026-12-25 9:00", "2027-01-04 9:00"]);
    }
    #[test]
    fn monthly_overlapping_weekdays_count_once() {
        let r = list("BEGIN:VEVENT\nSUMMARY:x\nDTSTART:20260803T090000\nRRULE:FREQ=MONTHLY;BYDAY=1MO,-5MO;COUNT=3\nEXDATE:20260907T090000\nEND:VEVENT", Date::new(2026, 8, 1), 92);
        assert_eq!(r.iter().map(|e| e.1.as_str()).collect::<Vec<_>>(), ["2026-08-03 9:00", "2026-10-05 9:00"]);
    }
    #[test]
    fn monthly_weekdays_respect_start_and_until() {
        let r = list("BEGIN:VEVENT\nSUMMARY:x\nDTSTART:20261209T090000\nRRULE:FREQ=MONTHLY;BYDAY=WE,MO;UNTIL=20270104T090000\nEND:VEVENT", Date::new(2026, 12, 1), 45);
        assert_eq!(
            r.iter().map(|e| e.1.as_str()).collect::<Vec<_>>(),
            ["2026-12-09 9:00", "2026-12-14 9:00", "2026-12-16 9:00", "2026-12-21 9:00", "2026-12-23 9:00", "2026-12-28 9:00", "2026-12-30 9:00", "2027-01-04 9:00",]
        );
    }
    #[test]
    fn monthly_places_among_the_weekdays() {
        let days = |rule: &str| {
            let r = list(&format!("BEGIN:VEVENT\nSUMMARY:x\nDTSTART:20261201T090000\nRRULE:FREQ=MONTHLY;{rule}\nEND:VEVENT"), Date::new(2026, 12, 1), 62);
            r.into_iter().map(|e| e.1.split(' ').next().unwrap().to_string()).collect::<Vec<_>>()
        };
        assert_eq!(days("BYDAY=TU;BYSETPOS=2"), ["2026-12-08", "2027-01-12"], "the second Tuesday");
        assert_eq!(days("BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1"), ["2026-12-31", "2027-01-29"], "the last working day");
        assert_eq!(days("BYDAY=SA,SU;BYSETPOS=1,-1;COUNT=3"), ["2026-12-05", "2026-12-27", "2027-01-02"]);
    }
    #[test]
    fn garbage_is_harmless() {
        assert!(events("BEGIN:VEVENT\nDTSTART:2026\nDTSTART:ąąąąąąąąąąąą\nRRULE:FREQ=WEEKLY;BYDAY=X\nRRULE:FREQ=WEEKLY;BYDAY=€\nEND:VEVENT", Date::new(2026, 1, 1), Date::new(2026, 2, 1), &|x| x)
            .is_empty());
    }
}
