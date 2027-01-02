//! Comparing titles and names that different people typed.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Words that mark a bracket at the end of a title as the edition, not as a part of the title.
const EDITION: [&str; 18] = [
    "anniversary",
    "bonus",
    "cd",
    "clean",
    "deluxe",
    "digital",
    "disc",
    "edition",
    "expanded",
    "explicit",
    "mono",
    "reissue",
    "remaster",
    "remastered",
    "special",
    "stereo",
    "version",
    "vinyl",
];

/// The words of a name without case, accents and punctuation. Two names are the same when their keys are.
pub fn key(name: &str) -> String {
    let mut key = String::with_capacity(name.len());
    let mut gap = false;
    let mut push = |text: &str, apart: bool, gap: &mut bool| {
        if (apart || *gap) && !key.is_empty() && !key.ends_with(' ') {
            key.push(' ');
        }
        key.push_str(text);
        *gap = apart;
    };
    for letter in name.nfkd().filter(|letter| !is_combining_mark(*letter)) {
        match letter {
            // "Don't" and "Dont" are the same word.
            '\'' | '\u{2019}' | '\u{2018}' | '`' => {}
            '&' | '+' => push("and", true, &mut gap),
            letter if letter.is_alphanumeric() => {
                let lower: String = letter.to_lowercase().collect();
                push(&lower, false, &mut gap);
            }
            _ => gap = true,
        }
    }
    if key.is_empty() {
        // A name of signs alone, such as "!!!", is compared as it is.
        return name.trim().to_lowercase();
    }
    key
}

/// The title without what names its edition: `OK Computer (Remastered 2017)` becomes `OK Computer`.
pub fn without_edition(title: &str) -> &str {
    let mut rest = title.trim();
    loop {
        let shorter = [" - Single", " - EP"]
            .iter()
            .find_map(|end| rest.strip_suffix(end))
            .or_else(|| without_bracket(rest));
        match shorter.map(str::trim_end) {
            Some(shorter) if !shorter.is_empty() => rest = shorter,
            _ => return rest,
        }
    }
}

fn without_bracket(title: &str) -> Option<&str> {
    let open = match title.chars().next_back()? {
        ')' => '(',
        ']' => '[',
        _ => return None,
    };
    let (before, inside) = title.rsplit_once(open)?;
    let inside = key(inside);
    inside
        .split(' ')
        .any(|word| EDITION.contains(&word))
        .then_some(before)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spelling_does_not_matter() {
        for (a, b) in [
            ("Björk", "bjork"),
            ("Don’t  Stop", "Dont Stop"),
            ("Simon & Garfunkel", "Simon and Garfunkel"),
            ("Simon&Garfunkel", "Simon and Garfunkel"),
            ("AC/DC", "AC-DC"),
            ("Sigur Rós", "SIGUR ROS"),
        ] {
            assert_eq!(key(a), key(b));
        }
        assert_ne!(key("Low"), key("Lows"));
        assert_ne!(key("!!!"), key("???"));
        assert_eq!(key("東京"), "東京");
    }

    #[test]
    fn only_editions_are_cut() {
        for (title, short) in [
            ("OK Computer (Remastered 2017)", "OK Computer"),
            ("Abbey Road [Super Deluxe Edition] (Disc 2)", "Abbey Road"),
            ("Hello - Single", "Hello"),
            (
                "(What's the Story) Morning Glory?",
                "(What's the Story) Morning Glory?",
            ),
            ("Weezer (Blue Album)", "Weezer (Blue Album)"),
            ("(Deluxe)", "(Deluxe)"),
            (")", ")"),
            ("", ""),
        ] {
            assert_eq!(without_edition(title), short);
        }
    }
}
