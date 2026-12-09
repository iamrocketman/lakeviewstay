//! Minimal, strict iCalendar (RFC 5545) VEVENT parser for availability feeds (Airbnb,
//! Booking.com, VRBO). All-day DATE values are taken literally (no timezone shifting);
//! DATE-TIME values are converted to calendar dates in the property timezone.
//! Output ranges are half-open [start, end).

use std::collections::{BTreeMap, HashMap};

use chrono::{NaiveDate, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;

use crate::dates::add_days;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedEvent {
    pub uid: String,
    pub summary: String,
    pub start: NaiveDate,
    pub end: NaiveDate,
}

#[derive(Debug, Default)]
pub struct ParseResult {
    pub events: Vec<ParsedEvent>,
    pub warnings: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct ICalParseError(pub String);

struct Prop {
    name: String,
    params: HashMap<String, String>,
    value: String,
}

fn unfold(text: &str) -> Vec<String> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut out: Vec<String> = Vec::new();
    for line in normalized.split('\n') {
        if let Some(rest) = line.strip_prefix([' ', '\t'])
            && let Some(last) = out.last_mut()
        {
            last.push_str(rest);
            continue;
        }
        out.push(line.to_string());
    }
    out
}

fn parse_line(line: &str) -> Option<Prop> {
    let mut in_quote = false;
    let mut colon = None;
    for (i, c) in line.char_indices() {
        match c {
            '"' => in_quote = !in_quote,
            ':' if !in_quote => {
                colon = Some(i);
                break;
            }
            _ => {}
        }
    }
    let colon = colon?;
    let (head, value) = (&line[..colon], &line[colon + 1..]);
    let mut parts = head.split(';');
    let name = parts.next()?.to_ascii_uppercase();
    let mut params = HashMap::new();
    for p in parts {
        if let Some((k, v)) = p.split_once('=') {
            params.insert(k.to_ascii_uppercase(), v.trim_matches('"').to_string());
        }
    }
    Some(Prop {
        name,
        params,
        value: value.to_string(),
    })
}

fn unescape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') | Some('N') => out.push('\n'),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn parse_date_value(p: &Prop, property_tz: Tz) -> Result<NaiveDate, ICalParseError> {
    let v = p.value.trim();
    let date_only = p
        .params
        .get("VALUE")
        .map(|s| s.eq_ignore_ascii_case("DATE"))
        .unwrap_or(false)
        || (v.len() == 8 && v.bytes().all(|b| b.is_ascii_digit()));
    if date_only {
        return NaiveDate::parse_from_str(v, "%Y%m%d")
            .map_err(|_| ICalParseError(format!("Bad DATE value \"{v}\"")));
    }
    let (body, utc) = match v.strip_suffix('Z') {
        Some(b) => (b, true),
        None => (v, false),
    };
    let naive = NaiveDateTime::parse_from_str(body, "%Y%m%dT%H%M%S")
        .map_err(|_| ICalParseError(format!("Bad DATE-TIME value \"{v}\"")))?;
    let instant = if utc {
        Utc.from_utc_datetime(&naive)
    } else {
        // Unknown TZID → assume the property's timezone.
        let tz: Tz = p
            .params
            .get("TZID")
            .and_then(|t| t.parse().ok())
            .unwrap_or(property_tz);
        tz.from_local_datetime(&naive)
            .earliest()
            .ok_or_else(|| ICalParseError(format!("Nonexistent local time \"{v}\"")))?
            .with_timezone(&Utc)
    };
    Ok(instant.with_timezone(&property_tz).date_naive())
}

fn parse_duration_days(v: &str) -> Option<i64> {
    // P[n]W or P[n]D (optionally followed by a time part which we ignore)
    let v = v.trim().strip_prefix('P')?;
    let date_part = v.split('T').next().unwrap_or("");
    let mut days = 0i64;
    let mut num = String::new();
    for c in date_part.chars() {
        if c.is_ascii_digit() {
            num.push(c);
        } else {
            let n: i64 = num.parse().ok()?;
            num.clear();
            match c {
                'W' => days += n * 7,
                'D' => days += n,
                _ => return None,
            }
        }
    }
    Some(days)
}

pub fn parse_ics(text: &str, property_tz: Tz) -> Result<ParseResult, ICalParseError> {
    if !text.to_ascii_uppercase().contains("BEGIN:VCALENDAR") {
        return Err(ICalParseError(
            "Response is not an iCalendar feed (missing BEGIN:VCALENDAR)".into(),
        ));
    }
    let mut warnings = Vec::new();
    // BTreeMap keyed by first-seen order keeps output deterministic; duplicates: last wins.
    let mut by_uid: HashMap<String, (usize, ParsedEvent)> = HashMap::new();
    let mut order = 0usize;
    let mut cur: Option<Vec<Prop>> = None;
    let mut depth = 0usize;

    for raw in unfold(text) {
        let line = raw.trim_end();
        if line.is_empty() {
            continue;
        }
        let upper = line.to_ascii_uppercase();
        if upper == "BEGIN:VEVENT" {
            cur = Some(Vec::new());
            depth = 0;
            continue;
        }
        if cur.is_some() && upper.starts_with("BEGIN:") {
            depth += 1;
            continue;
        }
        if upper == "END:VEVENT" {
            if let Some(props) = cur.take() {
                match to_event(&props, property_tz, &mut warnings) {
                    Ok(Some(ev)) => {
                        let pos = by_uid.get(&ev.uid).map(|(p, _)| *p).unwrap_or_else(|| {
                            order += 1;
                            order
                        });
                        by_uid.insert(ev.uid.clone(), (pos, ev));
                    }
                    Ok(None) => {}
                    Err(e) => warnings.push(e.0),
                }
            }
            continue;
        }
        if cur.is_some() && upper.starts_with("END:") {
            depth = depth.saturating_sub(1);
            continue;
        }
        if let Some(props) = cur.as_mut()
            && depth == 0
            && let Some(p) = parse_line(line)
        {
            props.push(p);
        }
    }
    let sorted: BTreeMap<usize, ParsedEvent> = by_uid.into_values().collect();
    Ok(ParseResult {
        events: sorted.into_values().collect(),
        warnings,
    })
}

fn to_event(
    props: &[Prop],
    tz: Tz,
    warnings: &mut Vec<String>,
) -> Result<Option<ParsedEvent>, ICalParseError> {
    let get = |n: &str| props.iter().find(|p| p.name == n);
    if get("STATUS")
        .map(|s| s.value.trim().eq_ignore_ascii_case("CANCELLED"))
        .unwrap_or(false)
    {
        return Ok(None);
    }
    let dtstart =
        get("DTSTART").ok_or_else(|| ICalParseError("VEVENT without DTSTART skipped".into()))?;
    let start = parse_date_value(dtstart, tz)?;
    let mut end = if let Some(dtend) = get("DTEND") {
        // DATE: DTEND is exclusive (checkout day). DATE-TIME: checkout on that day → the
        // calendar date of DTEND is also the exclusive end.
        parse_date_value(dtend, tz)?
    } else if let Some(dur) = get("DURATION") {
        let days = parse_duration_days(&dur.value)
            .filter(|d| *d > 0)
            .unwrap_or(1);
        add_days(start, days)
    } else {
        add_days(start, 1) // RFC 5545: DATE start without end lasts one day
    };
    if end <= start {
        end = add_days(start, 1); // same-day timed event blocks that night
    }
    let uid_raw = get("UID")
        .map(|u| u.value.trim().to_string())
        .unwrap_or_default();
    if get("RRULE").is_some() {
        warnings.push(format!(
            "Recurring event {uid_raw} imported as a single occurrence"
        ));
    }
    let summary: String = unescape_text(get("SUMMARY").map(|s| s.value.as_str()).unwrap_or(""))
        .chars()
        .take(300)
        .collect();
    let uid = if uid_raw.is_empty() {
        format!("nouid-{start}-{end}-{summary}")
    } else {
        uid_raw
    };
    Ok(Some(ParsedEvent {
        uid: uid.chars().take(500).collect(),
        summary,
        start,
        end,
    }))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::dates::DEFAULT_TZ;

    pub const AIRBNB: &str = "BEGIN:VCALENDAR\r\nPRODID;X-RICAL-TZSOURCE=TZINFO:-//Airbnb Inc//Hosting Calendar 0.8.8//EN\r\nCALSCALE:GREGORIAN\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nDTEND;VALUE=DATE:20300203\r\nDTSTART;VALUE=DATE:20300201\r\nUID:1418fb94e984-a1b2c3@airbnb.com\r\nDESCRIPTION:Reservation URL: https://www.airbnb.com/hosting/reservations/details/HMABCDEFGH\\nPhone Num\r\n ber (Last 4 Digits): 1234\r\nSUMMARY:Reserved\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nDTEND;VALUE=DATE:20300215\r\nDTSTART;VALUE=DATE:20300210\r\nUID:7f5d-blocked@airbnb.com\r\nSUMMARY:Airbnb (Not available)\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nDTSTART;VALUE=DATE:20300301\r\nDTEND;VALUE=DATE:20300305\r\nUID:cancelled@airbnb.com\r\nSTATUS:CANCELLED\r\nSUMMARY:Reserved\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }
    fn ev(uid: &str, summary: &str, s: &str, e: &str) -> ParsedEvent {
        ParsedEvent {
            uid: uid.into(),
            summary: summary.into(),
            start: d(s),
            end: d(e),
        }
    }

    #[test]
    fn airbnb_all_day_events() {
        let r = parse_ics(AIRBNB, DEFAULT_TZ).unwrap();
        assert_eq!(
            r.events,
            vec![
                ev(
                    "1418fb94e984-a1b2c3@airbnb.com",
                    "Reserved",
                    "2030-02-01",
                    "2030-02-03"
                ),
                ev(
                    "7f5d-blocked@airbnb.com",
                    "Airbnb (Not available)",
                    "2030-02-10",
                    "2030-02-15"
                ),
            ]
        );
    }

    #[test]
    fn utc_datetimes_become_dhaka_dates() {
        let ics = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:x\nDTSTART:20300101T200000Z\nDTEND:20300103T050000Z\nEND:VEVENT\nEND:VCALENDAR";
        let e = &parse_ics(ics, DEFAULT_TZ).unwrap().events[0];
        assert_eq!((e.start, e.end), (d("2030-01-02"), d("2030-01-03")));
    }

    #[test]
    fn tzid_and_missing_dtend() {
        let ics = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:a\nDTSTART;TZID=Europe/London:20300701T150000\nDTEND;TZID=Europe/London:20300703T100000\nEND:VEVENT\nBEGIN:VEVENT\nUID:b\nDTSTART;VALUE=DATE:20300801\nEND:VEVENT\nBEGIN:VEVENT\nUID:c\nDTSTART;VALUE=DATE:20300901\nDURATION:P3D\nBEGIN:VALARM\nTRIGGER:-PT15M\nEND:VALARM\nEND:VEVENT\nEND:VCALENDAR";
        let r = parse_ics(ics, DEFAULT_TZ).unwrap();
        let get = |u: &str| r.events.iter().find(|e| e.uid == u).unwrap().clone();
        assert_eq!(
            (get("a").start, get("a").end),
            (d("2030-07-01"), d("2030-07-03"))
        );
        assert_eq!(
            (get("b").start, get("b").end),
            (d("2030-08-01"), d("2030-08-02"))
        );
        assert_eq!(
            (get("c").start, get("c").end),
            (d("2030-09-01"), d("2030-09-04"))
        );
    }

    #[test]
    fn dedupes_uids_and_rejects_non_calendars() {
        let ics = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:d\nDTSTART;VALUE=DATE:20300101\nDTEND;VALUE=DATE:20300102\nEND:VEVENT\nBEGIN:VEVENT\nUID:d\nDTSTART;VALUE=DATE:20300105\nDTEND;VALUE=DATE:20300107\nEND:VEVENT\nEND:VCALENDAR";
        assert_eq!(
            parse_ics(ics, DEFAULT_TZ).unwrap().events,
            vec![ev("d", "", "2030-01-05", "2030-01-07")]
        );
        assert!(parse_ics("<html>Login required</html>", DEFAULT_TZ).is_err());
    }
}
