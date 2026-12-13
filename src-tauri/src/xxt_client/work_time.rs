use std::sync::LazyLock;

use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, Utc};
use regex::Regex;
use scraper::{Html, Selector};

const CHINA: FixedOffset = FixedOffset::east_opt(8 * 3600).unwrap();
const LABEL: &str = "作答时间";

#[derive(Clone, Copy)]
struct Endpoint {
    year: Option<i32>,
    fields: (u32, u32, u32, u32),
}

impl Endpoint {
    fn parse(text: &str) -> Option<Self> {
        let mut parts = text
            .split(|c: char| matches!(c, '-' | ':') || c.is_whitespace())
            .filter(|part| !part.is_empty());
        let first = parts.next()?;
        let (year, month) = if first.len() == 4 {
            (Some(first.parse().ok()?), parts.next()?)
        } else {
            (None, first)
        };
        Some(Self {
            year,
            fields: (
                month.parse().ok()?,
                parts.next()?.parse().ok()?,
                parts.next()?.parse().ok()?,
                parts.next()?.parse().ok()?,
            ),
        })
    }

    fn in_year(self, year: i32) -> Option<DateTime<FixedOffset>> {
        if !(1..=9999).contains(&year) || self.year.is_some_and(|explicit| explicit != year) {
            return None;
        }
        let (month, day, hour, minute) = self.fields;
        NaiveDate::from_ymd_opt(year, month, day)?
            .and_hms_opt(hour, minute, 0)?
            .and_local_timezone(CHINA)
            .single()
    }
}

type Range = (DateTime<FixedOffset>, DateTime<FixedOffset>);

fn fields(text: &str) -> Option<(Endpoint, Endpoint, &str)> {
    static RANGE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^\s*作答时间\s*[:：]\s*",
            r"((?:[0-9]{4}-)?[0-9]{1,2}-[0-9]{1,2}\s+[0-9]{1,2}:[0-9]{2})\s*至\s*",
            r"((?:[0-9]{4}-)?[0-9]{1,2}-[0-9]{1,2}\s+[0-9]{1,2}:[0-9]{2})",
        ))
        .unwrap()
    });
    let captures = RANGE.captures(text)?;
    Some((
        Endpoint::parse(captures.get(1)?.as_str())?,
        Endpoint::parse(captures.get(2)?.as_str())?,
        text[captures.get(0)?.end()..].trim(),
    ))
}

fn format_range((start, due): Range) -> Option<(String, String)> {
    (start < due).then(|| (start.to_rfc3339(), due.to_rfc3339()))
}

pub(super) fn list_range(text: &str) -> Option<(String, String)> {
    let (start, due, tail) = fields(text)?;
    if !tail.is_empty() && (!tail.starts_with("剩余") || tail.contains(LABEL)) {
        return None;
    }
    format_range((start.in_year(start.year?)?, due.in_year(due.year?)?))
}

pub(super) fn page_range(
    html: &str,
    observed: DateTime<Utc>,
    known_due: Option<&str>,
) -> Option<(String, String)> {
    static HEADER: LazyLock<Selector> =
        LazyLock::new(|| Selector::parse(".detailsHead .infoHead p").unwrap());
    let document = Html::parse_document(html);
    let mut rows = document
        .select(&HEADER)
        .map(|row| row.text().collect::<String>())
        .filter(|text| text.trim_start().starts_with(LABEL));
    let text = rows.next()?;
    if rows.next().is_some() {
        return None;
    }
    let (start, due, tail) = fields(&text)?;
    if !tail.is_empty() {
        return None;
    }
    if let (Some(first), Some(last)) = (start.year, due.year) {
        return format_range((start.in_year(first)?, due.in_year(last)?));
    }

    let known_due = known_due
        .map(DateTime::parse_from_rfc3339)
        .transpose()
        .ok()?
        .map(|due| due.with_timezone(&CHINA));
    let anchor = known_due.unwrap_or_else(|| observed.with_timezone(&CHINA));
    // 缺少年份时只考虑下一次截止，不推测跨越整年以上的作答窗口。
    let rollover = if due.fields < start.fields { 1 } else { 0 };
    let mut matches = [anchor.year(), anchor.year() + 1]
        .into_iter()
        .filter_map(|year| Some((start.in_year(year - rollover)?, due.in_year(year)?)))
        .filter(|&(start, due)| {
            start < due
                && if known_due.is_some() {
                    due == anchor
                } else {
                    start <= anchor && anchor <= due
                }
        });
    let range = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    format_range(range)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(content: &str) -> String {
        format!(r#"<div class="detailsHead"><div class="infoHead">{content}</div></div>"#)
    }

    fn utc(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text).unwrap().to_utc()
    }

    fn range(start: &str, due: &str) -> Option<(String, String)> {
        Some((start.into(), due.into()))
    }

    #[test]
    fn reads_only_the_unique_answer_time_paragraph() {
        let observed = utc("2026-12-15T00:00:00Z");
        let row = "<p>作答时间:<em>12-08 10:03</em>至<em>12-21 23:03</em></p>";
        let question = "<p>作答时间：2020-01-01 00:00 至 2020-12-31 00:00</p>";
        assert_eq!(
            page_range(&format!("{}{question}", header(row)), observed, None),
            range("2026-12-08T10:03:00+08:00", "2026-12-21T23:03:00+08:00")
        );
        assert_eq!(page_range(question, observed, None), None);
        assert_eq!(page_range(&header(&format!("{row}{row}")), observed, None), None);
        assert_eq!(
            page_range(&header(&format!("{row}<p>作答时间：未知</p>")), observed, None),
            None
        );
    }

    #[test]
    fn infers_rollover_from_china_time_or_an_explicit_due() {
        let html = header("<p>作答时间：12-30 09:00 至 01-02 18:30</p>");
        let expected = range("2026-12-30T09:00:00+08:00", "2027-01-02T18:30:00+08:00");
        for instant in ["2026-12-31T15:59:00Z", "2026-12-31T16:00:00Z"] {
            assert_eq!(page_range(&html, utc(instant), None), expected);
        }
        let later = utc("2028-05-01T00:00:00Z");
        assert_eq!(page_range(&html, later, None), None);
        assert_eq!(page_range(&html, later, Some("2027-01-02T10:30:00Z")), expected);
        assert_eq!(page_range(&html, later, Some("2027-01-02T10:31:00Z")), None);
    }

    #[test]
    fn validates_dates_order_and_explicit_years() {
        let observed = utc("2026-12-31T16:00:00Z");
        for text in [
            "12-30 09:00 至 02-29 18:30",
            "12-30 09:00 至 12-30 09:00",
            "2027-01-02 18:30 至 2026-12-30 09:00",
            "2026-12-30 25:00 至 2027-01-02 18:30",
        ] {
            assert_eq!(page_range(&header(&format!("<p>作答时间：{text}</p>")), observed, None), None);
        }
        let expected = range("2026-12-30T09:00:00+08:00", "2027-01-02T18:30:00+08:00");
        let partial = header("<p>作答时间：2026-12-30 09:00 至 01-02 18:30</p>");
        assert_eq!(page_range(&partial, observed, None), expected);
        let explicit = header("<p>作答时间：2026-12-30 09:00 至 2027-01-02 18:30</p>");
        assert_eq!(page_range(&explicit, utc("2028-01-01T00:00:00Z"), None), expected);
    }

    #[test]
    fn list_requires_two_explicit_years_and_ignores_countdown() {
        assert_eq!(
            list_range("作答时间：2026-11-01 08:00 至 2026-12-01 18:30 剩余49小时50分钟"),
            range("2026-11-01T08:00:00+08:00", "2026-12-01T18:30:00+08:00")
        );
        for text in [
            "作答时间：11-01 08:00 至 2026-12-01 18:30",
            "作答时间：2026-11-01 08:00 至 2026-12-01 18:300",
            "作答时间：2026-11-01 08:00 至 2026-02-30 18:30",
        ] {
            assert_eq!(list_range(text), None);
        }
    }
}
