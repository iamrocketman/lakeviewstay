//! iCal export. Contains NO guest personal data — only dates and a generic summary —
//! because the URL is shared with third parties such as Airbnb.

use chrono::{DateTime, NaiveDate, Utc};

pub struct ExportEvent {
    pub uid: String,
    pub start: NaiveDate,
    pub end: NaiveDate,
    pub summary: String,
    pub stamp: DateTime<Utc>,
}

fn escape_text(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace("\r\n", "\\n")
        .replace('\n', "\\n")
}

/// RFC 5545 §3.1: fold lines longer than 75 octets (never splitting a UTF-8 character).
fn fold(line: &str) -> String {
    if line.len() <= 75 {
        return line.to_string();
    }
    let mut out = String::new();
    let mut cur_len = 0;
    let mut first = true;
    for ch in line.chars() {
        let l = ch.len_utf8();
        let limit = if first { 75 } else { 74 };
        if cur_len + l > limit {
            out.push_str("\r\n ");
            cur_len = 0;
            first = false;
        }
        out.push(ch);
        cur_len += l;
    }
    out
}

pub fn build_ics(calendar_name: &str, events: &[ExportEvent]) -> String {
    let mut lines = vec![
        "BEGIN:VCALENDAR".to_string(),
        "VERSION:2.0".into(),
        "PRODID:-//Lakeview Stay//Availability Calendar//EN".into(),
        "CALSCALE:GREGORIAN".into(),
        "METHOD:PUBLISH".into(),
        format!("X-WR-CALNAME:{}", escape_text(calendar_name)),
    ];
    for e in events {
        lines.push("BEGIN:VEVENT".into());
        lines.push(format!("UID:{}", e.uid));
        lines.push(format!("DTSTAMP:{}", e.stamp.format("%Y%m%dT%H%M%SZ")));
        lines.push(format!("DTSTART;VALUE=DATE:{}", e.start.format("%Y%m%d")));
        lines.push(format!("DTEND;VALUE=DATE:{}", e.end.format("%Y%m%d")));
        lines.push(format!("SUMMARY:{}", escape_text(&e.summary)));
        lines.push("TRANSP:OPAQUE".into());
        lines.push("END:VEVENT".into());
    }
    lines.push("END:VCALENDAR".into());
    let mut s = lines
        .iter()
        .map(|l| fold(l))
        .collect::<Vec<_>>()
        .join("\r\n");
    s.push_str("\r\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::parse::parse_ics;
    use crate::dates::DEFAULT_TZ;

    #[test]
    fn round_trips_and_folds() {
        let ics = build_ics(
            "Test, Calendar with a really long name that will certainly need folding over the limit",
            &[ExportEvent {
                uid: "booking-1@lakeviewstay".into(),
                start: "2030-02-01".parse().unwrap(),
                end: "2030-02-04".parse().unwrap(),
                summary: "Reserved (Lakeview Stay direct booking)".into(),
                stamp: "2030-01-01T00:00:00Z".parse().unwrap(),
            }],
        );
        assert!(ics.contains("DTSTART;VALUE=DATE:20300201"));
        assert!(ics.contains("X-WR-CALNAME:Test\\, Calendar"));
        assert!(ics.split("\r\n").all(|l| l.len() <= 75));
        let r = parse_ics(&ics, DEFAULT_TZ).unwrap();
        assert_eq!(r.events.len(), 1);
        assert_eq!(r.events[0].start.to_string(), "2030-02-01");
        assert_eq!(r.events[0].end.to_string(), "2030-02-04");
        assert_eq!(
            r.events[0].summary,
            "Reserved (Lakeview Stay direct booking)"
        );
    }
}
