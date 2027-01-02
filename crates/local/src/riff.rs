//! The INFO tags of a WAV file. Symphonia 0.6.1 reads those before the sound and then drops them, and does not look
//! for those after it, where many programs write them.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// More text than any real file has. A damaged length must not fill the memory.
const MOST: u64 = 1024 * 1024;

/// The tags by their four letters, such as `INAM`, in the order of the file. Empty if it is not a WAV file or has none.
pub(crate) fn info(path: &Path) -> Vec<([u8; 4], String)> {
    let mut tags = Vec::new();
    // A file that ends too early still gives the tags found so far.
    let _ = File::open(path).and_then(|mut file| read(&mut file, &mut tags));
    tags
}

fn read(file: &mut (impl Read + Seek), tags: &mut Vec<([u8; 4], String)>) -> std::io::Result<()> {
    let mut start = [0; 12];
    file.read_exact(&mut start)?;
    if !start.starts_with(b"RIFF") || !start.ends_with(b"WAVE") {
        return Ok(());
    }
    loop {
        let mut head = [0; 8];
        file.read_exact(&mut head)?;
        let (name, length) = split(head);
        // Chunks start at even places.
        let next = file.stream_position()? + u64::from(length) + u64::from(length % 2);
        if &name == b"LIST" {
            let mut list = Vec::new();
            file.take(u64::from(length).min(MOST))
                .read_to_end(&mut list)?;
            if let Some(entries) = list.strip_prefix(b"INFO") {
                take(entries, tags);
            }
        }
        file.seek(SeekFrom::Start(next))?;
    }
}

fn take(mut entries: &[u8], tags: &mut Vec<([u8; 4], String)>) {
    while let Some((head, rest)) = entries.split_first_chunk::<8>() {
        let (name, length) = split(*head);
        let length = length as usize;
        let Some(value) = rest.get(..length) else {
            return;
        };
        let value = value.split(|byte| *byte == 0).next().unwrap_or_default();
        tags.push((name, text(value)));
        entries = rest.get(length + length % 2..).unwrap_or_default();
    }
}

fn split(head: [u8; 8]) -> ([u8; 4], u32) {
    let [a, b, c, d, length @ ..] = head;
    ([a, b, c, d], u32::from_le_bytes(length))
}

/// The format names no encoding. Newer programs write UTF-8, older ones Latin-1.
fn text(value: &[u8]) -> String {
    match std::str::from_utf8(value) {
        Ok(value) => value.to_owned(),
        Err(_) => value.iter().copied().map(char::from).collect(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::io::Cursor;

    use super::*;

    fn chunk(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let length = u32::try_from(data.len()).unwrap().to_le_bytes();
        let mut all = [name.as_slice(), &length, data].concat();
        if data.len() % 2 == 1 {
            all.push(0);
        }
        all
    }

    fn tags(chunks: &[Vec<u8>]) -> Vec<(String, String)> {
        let file = [b"RIFF\0\0\0\0WAVE".to_vec(), chunks.concat()].concat();
        let mut tags = Vec::new();
        let _ = read(&mut Cursor::new(file), &mut tags);
        tags.into_iter()
            .map(|(name, value)| (String::from_utf8(name.to_vec()).unwrap(), value))
            .collect()
    }

    #[test]
    fn tags_are_found_before_and_after_the_sound() {
        let list = |name, value| chunk(b"LIST", &[b"INFO".to_vec(), chunk(name, value)].concat());
        let found = tags(&[
            list(b"INAM", b"Odd\0"),
            chunk(b"data", &[1, 2, 3]),
            list(b"IART", b"Bj\xf6rk\0"),
            list(b"IPRD", "Début".as_bytes()),
        ]);
        let expected = [("INAM", "Odd"), ("IART", "Björk"), ("IPRD", "Début")];
        assert_eq!(found, expected.map(|(a, b)| (a.to_owned(), b.to_owned())));
    }

    #[test]
    fn a_wrong_length_does_no_harm() {
        let mut list = chunk(b"LIST", b"INFOINAM\xff\xff\xff\xffabc");
        assert!(tags(&[list.clone()]).is_empty());
        list[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(tags(&[list]).is_empty());
    }

    #[test]
    fn other_lists_are_passed_over() {
        assert!(tags(&[chunk(b"LIST", b"adtlINAM\x01\0\0\0a\0")]).is_empty());
    }
}
