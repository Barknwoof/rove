//! The dates of the API: ISO 8601, with any number of decimals and with or without a time zone.

/// Unix milliseconds. A date without a zone is taken as UTC.
pub(crate) fn parse_ms(text: &str) -> Option<i64> {
    let (date, time) = text.trim().split_once(['T', ' '])?;
    let mut date = date.splitn(3, '-').map(digits);
    let (year, month, day) = (date.next()??, date.next()??, date.next()??);
    let (time, offset_min) = split_zone(time)?;
    let (time, fraction) = time.split_once('.').unwrap_or((time, ""));
    let mut time = time.splitn(3, ':').map(digits);
    let (hour, minute) = (time.next()??, time.next()??);
    let second = time.next().unwrap_or(Some(0))?;
    // Year 1 is how some servers write "never".
    let in_range = (1900..=9999).contains(&year)
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && hour <= 23
        && minute <= 59
        && second <= 60;
    if !in_range || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let millis = digits(&format!("{fraction:0<3}")[..3])?;
    let minutes = (days_since_1970(year, month, day) * 24 + hour) * 60 + minute - offset_min;
    Some((minutes * 60 + second) * 1000 + millis)
}

/// Splits `12:00:00+02:00` into the time and the offset in minutes.
fn split_zone(time: &str) -> Option<(&str, i64)> {
    if let Some(time) = time.strip_suffix(['Z', 'z']) {
        return Some((time, 0));
    }
    let Some(at) = time.find(['+', '-']) else {
        return Some((time, 0));
    };
    let (time, zone) = time.split_at(at);
    let (sign, zone) = zone.split_at(1);
    let zone = zone.replace(':', "");
    let (hours, minutes) = (digits(zone.get(..2)?)?, digits(zone.get(2..)?).unwrap_or(0));
    let offset = hours * 60 + minutes;
    Some((time, if sign == "-" { -offset } else { offset }))
}

fn digits(text: &str) -> Option<i64> {
    let plain = (1..=9).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
    plain.then(|| text.parse().ok())?
}

/// Days in the Gregorian calendar, counted in years that begin in March so that a leap day is last.
fn days_since_1970(year: i64, month: i64, day: i64) -> i64 {
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let leap_days = year / 4 - year / 100 + year / 400;
    365 * year + leap_days + (153 * month + 2) / 5 + day - 719_469
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_of_real_servers_are_read() {
        for (text, ms) in [
            ("1970-01-01T00:00:00Z", 0),
            ("2000-02-29T12:00:00.000Z", 951_825_600_000),
            ("2027-01-02T07:06:08.69Z", 1_798_873_568_690),
            ("2027-01-02T07:06:08.687123456Z", 1_798_873_568_687),
            ("2027-01-02T09:06:08+02:00", 1_798_873_568_000),
            ("2027-01-02T01:36:08-0530", 1_798_873_568_000),
            ("2027-01-02T07:06:08", 1_798_873_568_000),
            ("2027-01-02 07:06", 1_798_873_560_000),
        ] {
            assert_eq!(parse_ms(text), Some(ms), "{text}");
        }
    }

    #[test]
    fn nonsense_is_no_date() {
        for text in [
            "",
            "T",
            "2027-01-02",
            "0001-01-01T00:00:00Z",
            "2027-13-02T00:00:00Z",
            "2027-01-02T25:00:00Z",
            "2027-01-02T00:00:00.ä",
            "2027-01-02T00:00:00+",
            "2027-01-02T00:00:00+é0",
            "-1-1-1T0:0:0",
        ] {
            assert_eq!(parse_ms(text), None, "{text}");
        }
    }
}
