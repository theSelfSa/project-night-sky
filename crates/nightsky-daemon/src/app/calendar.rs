//! Your calendar's meetings, from its private calendar link (an .ics file, as
//! Google Calendar and Outlook on the web publish them): when each one starts
//! and ends, and its video link to join from. Repeating meetings are worked
//! out for the days ahead (daily, weekly and monthly rules, with skipped
//! dates), each in its own time zone, with the single meetings that were moved
//! or cancelled taken as they now are.

use std::collections::{HashMap, HashSet};

use nightsky_win::when::{local_to_unix, utc_to_unix};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Meeting {
    pub title: String,
    /// Seconds since 1970, UTC.
    pub start: i64,
    pub end: i64,
    pub place: String,
    /// A Meet, Teams, Zoom or Webex address to join from.
    pub link: Option<String>,
}

/// One event's lines: (name, parameters, value).
type Props = Vec<(String, String, String)>;

/// The meetings that overlap `from..to` (seconds since 1970), soonest first.
pub(super) fn meetings(ics: &str, from: i64, to: i64) -> Vec<Meeting> {
    let (events, zones) = read(ics);
    // Single meetings of a series that were moved or cancelled: the series
    // leaves them out, and each comes as it now is (or not at all).
    let changed: HashSet<(String, i64)> = events
        .iter()
        .filter_map(|e| {
            let (_, p, v) = get(e, "RECURRENCE-ID")?;
            let uid = get(e, "UID").map(|(.., u)| u.clone()).unwrap_or_default();
            Some((uid, at(p, v, &zones)?))
        })
        .collect();
    let mut out: Vec<Meeting> = events.iter().flat_map(|e| occurrences(e, &zones, &changed, from, to)).collect();
    out.sort_by_key(|m| m.start);
    out.dedup_by(|a, b| a.start == b.start && a.title == b.title);
    out
}

fn get<'a>(props: &'a Props, name: &str) -> Option<&'a (String, String, String)> {
    props.iter().find(|(n, ..)| n == name)
}

/// The events, and the time zones the file describes, by their ids.
fn read(ics: &str) -> (Vec<Props>, HashMap<String, Zone>) {
    let mut events = Vec::new();
    let mut zones = HashMap::new();
    // Where we are: in an event, or in a zone (its id, and its parts so far).
    let mut event: Option<Props> = None;
    let mut zone: Option<(String, Vec<Props>)> = None;
    let mut part: Option<Props> = None;
    for line in unfold(ics) {
        match line.as_str() {
            "BEGIN:VEVENT" => event = Some(Vec::new()),
            "END:VEVENT" => events.extend(event.take()),
            "BEGIN:VTIMEZONE" => zone = Some((String::new(), Vec::new())),
            "END:VTIMEZONE" => {
                if let Some((id, parts)) = zone.take() {
                    if let Some(z) = Zone::from_parts(&parts) {
                        zones.insert(id, z);
                    }
                }
            }
            "BEGIN:STANDARD" | "BEGIN:DAYLIGHT" => part = Some(vec![("KIND".into(), String::new(), line[6..].to_string())]),
            "END:STANDARD" | "END:DAYLIGHT" => {
                if let (Some(p), Some((_, parts))) = (part.take(), zone.as_mut()) {
                    parts.push(p);
                }
            }
            _ => {
                let Some((head, value)) = line.split_once(':') else { continue };
                let (name, params) = head.split_once(';').unwrap_or((head, ""));
                let prop = (name.to_ascii_uppercase(), params.to_string(), value.to_string());
                if let Some(p) = part.as_mut() {
                    p.push(prop);
                } else if let Some((id, _)) = zone.as_mut().filter(|_| prop.0 == "TZID") {
                    *id = prop.2;
                } else if let Some(e) = event.as_mut() {
                    e.push(prop);
                }
            }
        }
    }
    (events, zones)
}

/// Lines folded onto the next (starting with a space or tab) put back together.
fn unfold(ics: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in ics.lines() {
        match raw.strip_prefix(' ').or_else(|| raw.strip_prefix('\t')) {
            Some(rest) if !lines.is_empty() => lines.last_mut().unwrap().push_str(rest.trim_end_matches('\r')),
            _ => lines.push(raw.trim_end_matches('\r').to_string()),
        }
    }
    lines
}

fn unescape(text: &str) -> String {
    text.replace("\\n", " ").replace("\\N", " ").replace("\\,", ",").replace("\\;", ";").replace("\\\\", "\\")
}

/// A time zone as the file describes it: its offset from UTC in standard
/// time, and in summer time with when that starts and ends.
#[derive(Clone, Debug, PartialEq)]
struct Zone {
    standard: i64,
    summer: Option<(i64, Change, Change)>,
}

/// A yearly change of the clocks: in `month`, the `nth` (1 to 5, or -1 for
/// the last) `weekday` (Monday 0), at `at` seconds into that day, by the clock
/// as it was before.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Change {
    month: u32,
    nth: i32,
    weekday: u32,
    at: i64,
}

impl Zone {
    fn from_parts(parts: &[Props]) -> Option<Zone> {
        // Of each kind, the one that started last is the rule now.
        let latest = |kind: &str| parts.iter().filter(|p| get(p, "KIND").is_some_and(|(.., k)| k == kind)).max_by_key(|p| get(p, "DTSTART").map(|(.., v)| v.clone()).unwrap_or_default());
        let offset = |p: &Props| get(p, "TZOFFSETTO").and_then(|(.., v)| offset(v));
        let standard_part = latest("STANDARD");
        let summer_part = latest("DAYLIGHT");
        let standard = standard_part.and_then(offset).or_else(|| summer_part.and_then(offset))?;
        let summer = match (summer_part, standard_part) {
            (Some(s), Some(w)) => match (offset(s), Change::of(s), Change::of(w)) {
                (Some(off), Some(begins), Some(ends)) => Some((off, begins, ends)),
                _ => None,
            },
            _ => None,
        };
        Some(Zone { standard, summer })
    }

    /// Its offset at a wall-clock time (seconds as if the wall clock were UTC) in year `y`.
    fn offset_at(&self, y: i32, wall: i64) -> i64 {
        let Some((summer, begins, ends)) = self.summer else { return self.standard };
        let (b, e) = (begins.on(y), ends.on(y));
        let inside = if b < e { wall >= b && wall < e } else { wall >= b || wall < e };
        if inside { summer } else { self.standard }
    }
}

impl Change {
    /// From a STANDARD or DAYLIGHT part: its yearly rule and its time of day.
    fn of(part: &Props) -> Option<Change> {
        let (.., rule) = get(part, "RRULE")?;
        let field = |key: &str| rule.split(';').find_map(|p| p.strip_prefix(key).and_then(|v| v.strip_prefix('=')));
        let month = field("BYMONTH")?.parse().ok()?;
        let day = field("BYDAY")?;
        let weekday = DAYS.iter().position(|d| day.ends_with(d))? as u32;
        let nth: i32 = day[..day.len() - 2].parse().unwrap_or(1);
        let (.., start) = get(part, "DTSTART")?;
        let (.., h, mi, s) = wall(start)?;
        Some(Change { month, nth, weekday, at: i64::from(h * 3600 + mi * 60 + s) })
    }

    /// When it falls in year `y`, as wall-clock seconds.
    fn on(self, y: i32) -> i64 {
        let first = days_of(y, self.month, 1);
        let day = if self.nth > 0 {
            first + i64::from((self.weekday + 7 - weekday(first)) % 7) + 7 * i64::from(self.nth - 1)
        } else {
            let (ny, nm) = if self.month == 12 { (y + 1, 1) } else { (y, self.month + 1) };
            let last = days_of(ny, nm, 1) - 1;
            last - i64::from((weekday(last) + 7 - self.weekday) % 7)
        };
        day * 86_400 + self.at
    }
}

/// "+0530", "-0800" or "+053000" as seconds.
fn offset(text: &str) -> Option<i64> {
    let sign = match text.chars().next()? {
        '+' => 1,
        '-' => -1,
        _ => return None,
    };
    let digits = &text[1..];
    let n = |from: usize| digits.get(from..from + 2).and_then(|d| d.parse::<i64>().ok());
    Some(sign * (n(0)? * 3600 + n(2)? * 60 + n(4).unwrap_or(0)))
}

const DAYS: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];

/// The clock a time is told by.
#[derive(Clone, Copy)]
enum Tz<'a> {
    Utc,
    /// This PC's (a time with no zone, or one the file doesn't describe).
    Local,
    Zone(&'a Zone),
}

impl Tz<'_> {
    fn unix(self, (y, m, d, h, mi, s): (i32, u32, u32, u32, u32, u32)) -> Option<i64> {
        match self {
            Tz::Utc => Some(utc_to_unix(y, m, d, h, mi, s)),
            Tz::Local => local_to_unix(y, m, d, h, mi, s),
            Tz::Zone(z) => {
                let wall = utc_to_unix(y, m, d, h, mi, s);
                Some(wall - z.offset_at(y, wall))
            }
        }
    }
}

/// The clock a value is told by: UTC with a Z, else its TZID's zone, else this PC's.
fn tz_of<'a>(params: &str, value: &str, zones: &'a HashMap<String, Zone>) -> Tz<'a> {
    if value.ends_with('Z') {
        return Tz::Utc;
    }
    let id = params.split(';').find_map(|p| p.strip_prefix("TZID=")).map(|id| id.trim_matches('"'));
    match id.and_then(|id| zones.get(id)) {
        Some(z) => Tz::Zone(z),
        None => Tz::Local,
    }
}

/// A date and time as written ("20261117T150000", a Z or not).
fn wall(value: &str) -> Option<(i32, u32, u32, u32, u32, u32)> {
    if value.len() < 15 {
        return None;
    }
    let n = |from: usize, len: usize| value.get(from..from + len)?.parse::<u32>().ok();
    Some((n(0, 4)? as i32, n(4, 2)?, n(6, 2)?, n(9, 2)?, n(11, 2)?, n(13, 2)?))
}

/// A moment, from a value and its parameters. A date alone is all day, which isn't a meeting.
fn at(params: &str, value: &str, zones: &HashMap<String, Zone>) -> Option<i64> {
    if params.contains("VALUE=DATE") && !params.contains("VALUE=DATE-TIME") {
        return None;
    }
    tz_of(params, value, zones).unix(wall(value)?)
}

/// "PT30M", "PT1H30M", "P1D" as seconds.
fn duration(text: &str) -> Option<i64> {
    let text = text.strip_prefix('P')?;
    let (mut total, mut number) = (0i64, 0i64);
    for c in text.chars() {
        match c {
            '0'..='9' => number = number * 10 + i64::from(c as u8 - b'0'),
            'W' => (total, number) = (total + number * 7 * 86_400, 0),
            'D' => (total, number) = (total + number * 86_400, 0),
            'H' => (total, number) = (total + number * 3600, 0),
            'M' => (total, number) = (total + number * 60, 0),
            'S' => (total, number) = (total + number, 0),
            _ => {}
        }
    }
    (total > 0).then_some(total)
}

/// The meeting's link to join, from wherever it's written.
fn link_in(texts: &[&str]) -> Option<String> {
    const HOSTS: [&str; 5] = ["meet.google.com/", "teams.microsoft.com/", "teams.live.com/", "zoom.us/", "webex.com/"];
    for text in texts {
        for word in text.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '(' | ')')) {
            let word = word.trim_end_matches(['.', ',', ';', '\\']);
            if word.starts_with("https://") && HOSTS.iter().any(|h| word.contains(h)) {
                return Some(word.to_string());
            }
        }
    }
    None
}

/// Days since 1970 for a date, and the date for a day.
fn days_of(y: i32, m: u32, d: u32) -> i64 {
    utc_to_unix(y, m, d, 0, 0, 0).div_euclid(86_400)
}

fn date_of(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = (yoe + era * 400) as i32 + i32::from(m <= 2);
    (y, m, d)
}

/// Monday 0 to Sunday 6, for days since 1970 (1 January 1970 was a Thursday).
fn weekday(days: i64) -> u32 {
    (days + 3).rem_euclid(7) as u32
}

fn occurrences(props: &Props, zones: &HashMap<String, Zone>, changed: &HashSet<(String, i64)>, from: i64, to: i64) -> Vec<Meeting> {
    if get(props, "STATUS").is_some_and(|(.., v)| v.eq_ignore_ascii_case("CANCELLED")) {
        return Vec::new();
    }
    let Some((_, sp, sv)) = get(props, "DTSTART") else { return Vec::new() };
    let Some(start) = at(sp, sv, zones) else { return Vec::new() };
    let Some(first) = wall(sv) else { return Vec::new() };
    let tz = tz_of(sp, sv, zones);
    let end = get(props, "DTEND").and_then(|(_, p, v)| at(p, v, zones)).or_else(|| get(props, "DURATION").and_then(|(.., v)| duration(v)).map(|d| start + d)).unwrap_or(start + 1800);
    let length = (end - start).max(60);
    let title = get(props, "SUMMARY").map_or("Meeting".to_string(), |(.., v)| unescape(v));
    let place = get(props, "LOCATION").map(|(.., v)| unescape(v)).unwrap_or_default();
    let uid = get(props, "UID").map(|(.., u)| u.clone()).unwrap_or_default();
    let texts: Vec<String> = ["LOCATION", "URL", "DESCRIPTION", "X-GOOGLE-CONFERENCE"].iter().filter_map(|n| get(props, n).map(|(.., v)| unescape(v))).collect();
    let link = link_in(&texts.iter().map(String::as_str).collect::<Vec<_>>());
    let skipped: Vec<i64> = props.iter().filter(|(n, ..)| n == "EXDATE").flat_map(|(_, p, v)| v.split(',').filter_map(|x| at(p, x, zones)).collect::<Vec<_>>()).collect();
    let meeting = |start: i64| Meeting { title: title.clone(), start, end: start + length, place: place.clone(), link: link.clone() };

    // A moved or cancelled meeting of a series is its own event; this is the series.
    let Some((_, _, rule)) = get(props, "RRULE").filter(|_| get(props, "RECURRENCE-ID").is_none()) else {
        return if end >= from && start <= to { vec![meeting(start)] } else { Vec::new() };
    };
    let part = |key: &str| rule.split(';').find_map(|p| p.strip_prefix(key).and_then(|v| v.strip_prefix('=')));
    let interval = part("INTERVAL").and_then(|v| v.parse::<i64>().ok()).unwrap_or(1).max(1);
    let count = part("COUNT").and_then(|v| v.parse::<usize>().ok());
    // A date alone ends the series at that day's end.
    let until = part("UNTIL").and_then(|v| if v.len() <= 8 { at("", &format!("{v}T235959"), zones) } else { tz_of("", v, zones).unix(wall(v)?) });
    let by_day: Vec<u32> = part("BYDAY").map(|v| v.split(',').filter_map(|d| DAYS.iter().position(|x| d.ends_with(x)).map(|i| i as u32)).collect()).unwrap_or_default();
    let by_month_day: Vec<u32> = part("BYMONTHDAY").map(|v| v.split(',').filter_map(|d| d.parse().ok()).collect()).unwrap_or_default();
    let freq = part("FREQ").unwrap_or("");
    let (y0, m0, d0, h, mi, s) = first;
    let start_day = days_of(y0, m0, d0);
    let week_of = |day: i64| (day - (start_day - i64::from(weekday(start_day)))).div_euclid(7);
    // With a count, every meeting from the first counts toward it; without, only
    // the days around the window are looked at (a series may be years old).
    let begin = if count.is_some() { start_day } else { start_day.max(from.div_euclid(86_400) - 2) };
    let last = to.div_euclid(86_400) + 2;
    let mut out = Vec::new();
    let mut made = 0usize;
    for day in begin..=last {
        let k = day - start_day;
        let (y, m, d) = date_of(day);
        let fits = match freq {
            "DAILY" => k % interval == 0,
            "WEEKLY" => {
                let on = if by_day.is_empty() { weekday(day) == weekday(start_day) } else { by_day.contains(&weekday(day)) };
                on && week_of(day) % interval == 0
            }
            "MONTHLY" => {
                let months = i64::from(y - y0) * 12 + i64::from(m) - i64::from(m0);
                let on = if by_month_day.is_empty() { d == d0 } else { by_month_day.contains(&d) };
                months % interval == 0 && on
            }
            _ => k == 0,
        };
        if !fits {
            continue;
        }
        let Some(when) = tz.unix((y, m, d, h, mi, s)) else { continue };
        if until.is_some_and(|u| when > u) || count.is_some_and(|c| made >= c) || when > to {
            break;
        }
        made += 1;
        if when + length >= from && !skipped.contains(&when) && !changed.contains(&(uid.clone(), when)) {
            out.push(meeting(when));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ICS: &str = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nDTSTART:20261117T150000Z\r\nDTEND:20261117T153000Z\r\nSUMMARY:Standup\\, team\r\nDESCRIPTION:Join: https://meet.google.com/abc-defg-hij\r\n  more text\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nDTSTART:20261116T090000Z\r\nDTEND:20261116T100000Z\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE;COUNT=6\r\nEXDATE:20261118T090000Z\r\nSUMMARY:Review\r\nLOCATION:https://zoom.us/j/123456\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nDTSTART;VALUE=DATE:20261117\r\nSUMMARY:Holiday\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nDTSTART:20261117T170000Z\r\nSTATUS:CANCELLED\r\nSUMMARY:Gone\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn a_calendar_link_gives_its_meetings_and_their_links() {
        let day = utc_to_unix(2026, 11, 17, 0, 0, 0);
        let today = meetings(ICS, day, day + 86_400);
        assert_eq!(today.len(), 1, "{today:?}");
        assert_eq!(today[0].title, "Standup, team");
        assert_eq!(today[0].start, utc_to_unix(2026, 11, 17, 15, 0, 0));
        assert_eq!(today[0].link.as_deref(), Some("https://meet.google.com/abc-defg-hij"));
        // A repeating one: Mondays and Wednesdays, but not the 18th.
        let fortnight = meetings(ICS, day - 86_400, day + 14 * 86_400);
        let reviews: Vec<i64> = fortnight.iter().filter(|m| m.title == "Review").map(|m| (m.start - utc_to_unix(2026, 11, 16, 9, 0, 0)) / 86_400).collect();
        assert_eq!(reviews, [0, 7, 9, 14], "16 Nov, 23, 25, 30; the 18th was skipped");
        assert_eq!(fortnight.iter().find(|m| m.title == "Review").unwrap().link.as_deref(), Some("https://zoom.us/j/123456"));
        assert!(!fortnight.iter().any(|m| m.title == "Holiday" || m.title == "Gone"));
    }

    /// New York, as Google writes it: summer time from the second Sunday of
    /// March to the first Sunday of November.
    const NEW_YORK: &str = "BEGIN:VTIMEZONE\r\nTZID:America/New_York\r\nBEGIN:DAYLIGHT\r\nTZOFFSETFROM:-0500\r\nTZOFFSETTO:-0400\r\nTZNAME:EDT\r\nDTSTART:19700308T020000\r\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=2SU\r\nEND:DAYLIGHT\r\nBEGIN:STANDARD\r\nTZOFFSETFROM:-0400\r\nTZOFFSETTO:-0500\r\nTZNAME:EST\r\nDTSTART:19701101T020000\r\nRRULE:FREQ=YEARLY;BYMONTH=11;BYDAY=1SU\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\n";

    fn calendar(body: &str) -> String {
        format!("BEGIN:VCALENDAR\r\n{NEW_YORK}{body}END:VCALENDAR\r\n")
    }

    #[test]
    fn a_meeting_in_another_zone_is_at_its_own_hour_summer_and_winter() {
        let ics = calendar("BEGIN:VEVENT\r\nUID:w1\r\nDTSTART;TZID=America/New_York:20261026T090000\r\nDTEND;TZID=America/New_York:20261026T093000\r\nRRULE:FREQ=WEEKLY\r\nSUMMARY:Sync\r\nEND:VEVENT\r\n");
        let from = utc_to_unix(2026, 10, 25, 0, 0, 0);
        let found = meetings(&ics, from, from + 14 * 86_400);
        // 9:00 in New York: 13:00 UTC in summer time, 14:00 once the clocks go back (1 November).
        assert_eq!(found.iter().map(|m| m.start).collect::<Vec<_>>(), [utc_to_unix(2026, 10, 26, 13, 0, 0), utc_to_unix(2026, 11, 2, 14, 0, 0)]);
        assert_eq!(found[0].end - found[0].start, 1800);
    }

    #[test]
    fn a_moved_meeting_shows_once_where_it_went_and_a_cancelled_one_not_at_all() {
        let ics = calendar(concat!(
            "BEGIN:VEVENT\r\nUID:s1\r\nDTSTART:20261116T150000Z\r\nDURATION:PT45M\r\nRRULE:FREQ=DAILY;COUNT=5\r\nSUMMARY:Daily\r\nEND:VEVENT\r\n",
            // The 17th moved to 17:00; the 18th cancelled.
            "BEGIN:VEVENT\r\nUID:s1\r\nRECURRENCE-ID:20261117T150000Z\r\nDTSTART:20261117T170000Z\r\nDTEND:20261117T174500Z\r\nSUMMARY:Daily\r\nEND:VEVENT\r\n",
            "BEGIN:VEVENT\r\nUID:s1\r\nRECURRENCE-ID:20261118T150000Z\r\nDTSTART:20261118T150000Z\r\nSTATUS:CANCELLED\r\nSUMMARY:Daily\r\nEND:VEVENT\r\n",
        ));
        let from = utc_to_unix(2026, 11, 16, 0, 0, 0);
        let hours: Vec<(i64, i64)> = meetings(&ics, from, from + 4 * 86_400).iter().map(|m| ((m.start - from) / 86_400, (m.start - from) % 86_400 / 3600)).collect();
        assert_eq!(hours, [(0, 15), (1, 17), (3, 15)]);
        assert_eq!(meetings(&ics, from, from + 86_400)[0].end - from, 15 * 3600 + 45 * 60, "45 minutes long");
    }

    #[test]
    fn a_series_from_years_ago_still_comes_today() {
        let ics = calendar("BEGIN:VEVENT\r\nUID:old\r\nDTSTART:20150105T100000Z\r\nDTEND:20150105T103000Z\r\nRRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=MO\r\nSUMMARY:Planning\r\nEND:VEVENT\r\n");
        let from = utc_to_unix(2026, 11, 16, 0, 0, 0);
        let found = meetings(&ics, from, from + 14 * 86_400);
        // Every other Monday since 5 January 2015.
        let weeks = (days_of(2026, 11, 16) - days_of(2015, 1, 5)) / 7;
        let first = if weeks % 2 == 0 { utc_to_unix(2026, 11, 16, 10, 0, 0) } else { utc_to_unix(2026, 11, 23, 10, 0, 0) };
        assert_eq!(found.first().map(|m| m.start), Some(first));
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn zones_and_lengths_read_as_written() {
        assert_eq!(offset("+0530"), Some(5 * 3600 + 1800));
        assert_eq!(offset("-0800"), Some(-8 * 3600));
        assert_eq!(duration("PT1H30M"), Some(5400));
        assert_eq!(duration("P1D"), Some(86_400));
        let (events, zones) = read(&calendar(""));
        assert!(events.is_empty());
        let ny = &zones["America/New_York"];
        assert_eq!(ny.standard, -5 * 3600);
        // 2026: summer time 8 March to 1 November.
        let (_, begins, ends) = ny.summer.unwrap();
        assert_eq!(begins.on(2026), days_of(2026, 3, 8) * 86_400 + 7200);
        assert_eq!(ends.on(2026), days_of(2026, 11, 1) * 86_400 + 7200);
    }

    #[test]
    fn dates_go_both_ways() {
        for (y, m, d) in [(1970, 1, 1), (2026, 11, 17), (2024, 2, 29), (2000, 12, 31)] {
            assert_eq!(date_of(days_of(y, m, d)), (y, m, d));
        }
        assert_eq!(weekday(days_of(2026, 11, 16)), 0, "a Monday");
    }
}
