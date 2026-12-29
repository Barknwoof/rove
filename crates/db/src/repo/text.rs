//! Small normalisations of what tags and servers send.

/// Tags hold empty and upper-case ids too.
pub(super) fn clean_mbid(mbid: Option<&str>) -> Option<String> {
    mbid.map(|mbid| mbid.trim().to_ascii_lowercase())
        .filter(|mbid| !mbid.is_empty())
}

pub(super) fn sort_text(sort: Option<&str>, shown: &str) -> String {
    sort.filter(|sort| !sort.trim().is_empty())
        .unwrap_or(shown)
        .trim()
        .to_lowercase()
}

/// Makes `Hip-Hop`, `hip hop` and `HIP  HOP` one genre.
pub(super) fn genre_key(name: &str) -> String {
    let lower = name.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    if words.is_empty() {
        lower
    } else {
        words.join(" ")
    }
}
