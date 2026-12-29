//! Times as the log shows them, in the settings' formats (S19).

/// When `time` (seconds since the epoch) was, as IntelliJ shows it in a
/// zone `offset` seconds from UTC: `Today 14:02`, `Yesterday 09:30`, else
/// `22/11/2026` (`now`: the current time). Also Local History's (D-219).
pub fn when(time: i64, offset: i32, now: i64) -> String {
    let local = time + offset as i64;
    let (day, secs) = (local.div_euclid(86_400), local.rem_euclid(86_400));
    let today = (now + offset as i64).div_euclid(86_400);
    let (date_pat, time_pat, pretty) = date_format();
    let hm = format_time(&time_pat, secs);
    let (y, m, d) = civil(day);
    if !pretty {
        format!("{} {hm}", format_date(&date_pat, y, m, d))
    } else if day == today {
        format!("Today {hm}")
    } else if day == today - 1 {
        format!("Yesterday {hm}")
    } else {
        format_date(&date_pat, y, m, d)
    }
}

/// The date and time formats (S19, IntelliJ's Date Formats settings):
/// patterns (empty: `dd/MM/yyyy` and `HH:mm`) and whether to say
/// `Today` and `Yesterday` (and `3 minutes ago` where that's shown).
static DATE_FORMAT: std::sync::RwLock<(String, String, bool)> =
    std::sync::RwLock::new((String::new(), String::new(), true));

pub fn set_date_format(date: &str, time: &str, pretty: bool) {
    if let Ok(mut f) = DATE_FORMAT.write() {
        *f = (date.trim().to_string(), time.trim().to_string(), pretty);
    }
}

fn date_format() -> (String, String, bool) {
    DATE_FORMAT
        .read()
        .map(|f| f.clone())
        .unwrap_or_else(|_| (String::new(), String::new(), true))
}

/// Whether dates are pretty (`Today`, `5 minutes ago`).
pub fn pretty_dates() -> bool {
    date_format().2
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// `pattern`'s letters replaced (Java's: `yyyy`, `yy`, `MMMM`, `MMM`, `MM`,
/// `M`, `dd`, `d`, `HH`, `H`, `hh`, `h`, `mm`, `ss`, `a`; text in `'…'`
/// kept as it is) by the date (`y`, `m`, `d`) and time (`secs` into the
/// day).
fn format_pattern(pattern: &str, ymd: (i64, u32, u32), secs: i64) -> String {
    let (y, mo, d) = ymd;
    let (h, mi, s) = (secs / 3600, secs % 3600 / 60, secs % 60);
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            let end = chars[i + 1..]
                .iter()
                .position(|&x| x == '\'')
                .map_or(chars.len(), |e| i + 1 + e);
            out.extend(&chars[i + 1..end]);
            i = end + 1;
            continue;
        }
        let mut n = 1;
        while i + n < chars.len() && chars[i + n] == c {
            n += 1;
        }
        let h12 = if h % 12 == 0 { 12 } else { h % 12 };
        let piece = match (c, n) {
            ('y', 2) => format!("{:02}", y.rem_euclid(100)),
            ('y', _) => y.to_string(),
            ('M', 1) => mo.to_string(),
            ('M', 2) => format!("{mo:02}"),
            ('M', 3) => MONTHS[(mo as usize).saturating_sub(1).min(11)][..3].to_string(),
            ('M', _) => MONTHS[(mo as usize).saturating_sub(1).min(11)].to_string(),
            ('d', 1) => d.to_string(),
            ('d', _) => format!("{d:02}"),
            ('H', 1) => h.to_string(),
            ('H', _) => format!("{h:02}"),
            ('h', 1) => h12.to_string(),
            ('h', _) => format!("{h12:02}"),
            ('m', _) => format!("{mi:02}"),
            ('s', _) => format!("{s:02}"),
            ('a', _) => if h < 12 { "AM" } else { "PM" }.to_string(),
            _ => chars[i..i + n].iter().collect(),
        };
        out.push_str(&piece);
        i += n;
    }
    out
}

fn format_date(pattern: &str, y: i64, m: u32, d: u32) -> String {
    let p = if pattern.is_empty() {
        "dd/MM/yyyy"
    } else {
        pattern
    };
    format_pattern(p, (y, m, d), 0)
}

fn format_time(pattern: &str, secs: i64) -> String {
    let p = if pattern.is_empty() { "HH:mm" } else { pattern };
    format_pattern(p, (1970, 1, 1), secs)
}

/// The day `time` (seconds since the epoch) falls on in a zone `offset`
/// seconds from UTC, as `24/11/2026` (the Build window's times, D-253).
pub fn date_of(time: i64, offset: i32) -> String {
    let (y, m, d) = civil((time + offset as i64).div_euclid(86_400));
    format_date(&date_format().0, y, m, d)
}

/// `time` in a zone `offset` seconds from UTC, as `pattern` says whatever
/// the settings do (Java's letters: `d MMM yyyy HH:mm`).
pub fn time_as(pattern: &str, time: i64, offset: i32) -> String {
    let local = time + offset as i64;
    let date = civil(local.div_euclid(86_400));
    format_pattern(pattern, date, local.rem_euclid(86_400))
}

/// The calendar date of a day number since 1970-01-01 (Howard Hinnant's
/// `civil_from_days`).
fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Commit;

    #[test]
    fn date_patterns_as_java_writes_them() {
        let at = (2026, 3, 7);
        let secs = 14 * 3600 + 5 * 60 + 9;
        assert_eq!(format_pattern("dd/MM/yyyy", at, 0), "07/03/2026");
        assert_eq!(format_pattern("yyyy-MM-dd", at, 0), "2026-03-07");
        assert_eq!(format_pattern("MMM d, yy", at, 0), "Mar 7, 26");
        assert_eq!(format_pattern("MMMM d", at, 0), "March 7");
        assert_eq!(format_pattern("HH:mm:ss", at, secs), "14:05:09");
        assert_eq!(format_pattern("h:mm a", at, secs), "2:05 PM");
        assert_eq!(format_pattern("'at' HH'h'", at, secs), "at 14h");
    }

    #[test]
    fn dates_as_the_log_shows_them() {
        let mut c = Commit {
            id: "x".into(),
            parents: vec![],
            author: String::new(),
            email: String::new(),
            time: 1_795_828_920, // 2026-11-28 01:22 UTC
            offset: 3600,
            summary: String::new(),
            change: None,
            message: String::new(),
        };
        assert_eq!(c.when(1_795_840_000), "Today 02:22");
        assert_eq!(c.when(1_795_840_000 + 86_400), "Yesterday 02:22");
        assert_eq!(c.when(1_795_840_000 + 3 * 86_400), "28/11/2026");
        c.time = 0;
        c.offset = 0;
        assert_eq!(c.when(1_795_840_000), "01/01/1970");
    }
}
