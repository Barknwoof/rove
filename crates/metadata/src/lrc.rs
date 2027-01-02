//! Lyrics in the LRC format: each line begins with the time at which it is sung.

use rove_types::{LyricLine, Lyrics};

/// Longer than any song. What comes after them is left out.
const MAX_LINES: usize = 5_000;
/// How often one line may be sung again. Chorus lines carry a time for each.
const MAX_TIMES: usize = 50;

/// Reads lyrics with or without times. `None` if there is no text in them.
pub fn parse(text: &str) -> Option<Lyrics> {
    let mut offset: i64 = 0;
    let (mut timed, mut plain) = (Vec::new(), Vec::new());
    for line in text.lines().take(MAX_LINES) {
        let mut rest = line.trim();
        let mut times = Vec::new();
        let mut tag = false;
        while let Some((inside, after)) = bracket(rest) {
            if let Some(time) = time_ms(inside) {
                times.push(time);
            } else if let Some(value) = inside.strip_prefix("offset:") {
                offset = value.trim().parse().unwrap_or(0);
                tag = true;
            } else if times.is_empty() && is_tag(inside) {
                tag = true;
            } else {
                // For example "[Chorus]".
                break;
            }
            rest = after.trim_start();
        }
        if tag {
            continue;
        }
        let words = without_word_times(rest);
        times.truncate(MAX_TIMES);
        timed.extend(times.into_iter().map(|time| (time, words.clone())));
        plain.push(words);
    }
    let synced = !timed.is_empty();
    let lines: Vec<LyricLine> = if synced {
        timed.truncate(MAX_LINES);
        timed.sort_by_key(|(time, _)| *time);
        let shift = |time: i64| u64::try_from(time.saturating_sub(offset)).unwrap_or(0);
        timed
            .into_iter()
            .map(|(time, text)| LyricLine {
                start_ms: Some(shift(time)),
                text,
            })
            .collect()
    } else {
        plain
            .into_iter()
            .map(|text| LyricLine {
                start_ms: None,
                text,
            })
            .collect()
    };
    let some = lines.iter().any(|line| !line.text.is_empty());
    some.then_some(Lyrics {
        lang: None,
        synced,
        lines,
    })
}

fn bracket(text: &str) -> Option<(&str, &str)> {
    text.strip_prefix('[')?.split_once(']')
}

/// `ar:Queen` and the like, which say something about the file.
fn is_tag(inside: &str) -> bool {
    let name = inside.split_once(':').map(|(name, _)| name);
    name.is_some_and(|name| {
        matches!(
            name,
            "al" | "ar" | "au" | "by" | "id" | "la" | "length" | "re" | "ti" | "tool" | "ve"
        )
    })
}

/// `mm:ss`, `mm:ss.x`, `mm:ss.xx` or `mm:ss.xxx`, also with a colon before the fraction.
fn time_ms(text: &str) -> Option<i64> {
    let digits = |text: &str| -> Option<i64> {
        let fine = (1..=4).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit());
        fine.then(|| text.parse().ok())?
    };
    let (minutes, rest) = text.split_once(':')?;
    let (seconds, fraction) = rest.split_once(['.', ':']).unwrap_or((rest, "0"));
    let scale = match fraction.len() {
        1 => 100,
        2 => 10,
        3 => 1,
        _ => return None,
    };
    Some(digits(minutes)? * 60_000 + digits(seconds)? * 1_000 + digits(fraction)? * scale)
}

/// Some files also give a time for each word, as `<00:12.34>`.
fn without_word_times(text: &str) -> String {
    let mut words = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('<') {
        words.push_str(before);
        match after.split_once('>') {
            Some((inside, after)) if time_ms(inside).is_some() => rest = after,
            _ => {
                words.push('<');
                rest = after;
            }
        }
    }
    words.push_str(rest);
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<(Option<u64>, String)> {
        let lyrics = parse(text).unwrap();
        (lyrics.lines.into_iter())
            .map(|line| (line.start_ms, line.text))
            .collect()
    }

    #[test]
    fn times_are_read_and_sorted() {
        let text = "[ar:Band]\n[00:10.50][00:30.5]Again\n[00:20.123] Once\n[01:00]\n";
        assert_eq!(
            lines(text),
            [
                (Some(10_500), "Again".to_owned()),
                (Some(20_123), "Once".to_owned()),
                (Some(30_500), "Again".to_owned()),
                (Some(60_000), String::new()),
            ]
        );
    }

    #[test]
    fn an_offset_moves_all_lines() {
        let text = "[offset:+500]\n[00:00.20]a\n[00:02.00]b";
        let times: Vec<_> = lines(text).into_iter().map(|line| line.0).collect();
        assert_eq!(times, [Some(0), Some(1_500)]);
    }

    #[test]
    fn plain_text_keeps_its_empty_lines_and_headings() {
        let found = parse("[Chorus]\nLa la\n\nEnd <3").unwrap();
        assert!(!found.synced);
        let text: Vec<_> = found.lines.iter().map(|line| &*line.text).collect();
        assert_eq!(text, ["[Chorus]", "La la", "", "End <3"]);
    }

    #[test]
    fn times_of_words_are_left_out() {
        assert_eq!(
            lines("[00:01.00]<00:01.00>One <00:01.50>two")[0].1,
            "One two"
        );
    }

    #[test]
    fn strange_text_does_no_harm() {
        for text in ["", "\n\n", "[00:01.00]", "[ti:x]"] {
            assert_eq!(parse(text), None, "{text:?}");
        }
        for text in ["[", "[99999:00]x", "[é:1]x", "<", "[00:0é]x", "[-1:00]x"] {
            assert!(!parse(text).unwrap().synced, "{text:?}");
        }
    }
}
