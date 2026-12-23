//! What the commands keep of a file by the id of its blob: its front matter. A blob id names its content, so what is kept is never out of date.

use std::collections::HashMap;
use std::fmt::Write as _;

/// The first line of the file of the cache: what is in it, and which version of the format.
const HEADER: &str = "issueway-cache 1";

/// What is kept of one file: the lines between the two `---` that start it, or none when it has no front matter that is closed.
pub type Summary = Option<String>;

/// The file as it is without its body: it reads as the issue it is, with an empty body.
#[must_use]
pub fn text(summary: &Summary) -> Option<String> {
    summary.as_ref().map(|f| format!("---\n{f}\n---\n"))
}

/// What the text of a file says.
#[must_use]
pub fn summarize(text: &str) -> Summary {
    text.replace("\r\n", "\n")
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n"))
        .map(|(front, _)| front.to_owned())
}

/// FNV-1a over the bytes: it finds a file that is cut or torn, which is all it is for.
fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The text of the file of the cache: for each, `<blob id> <length of the front matter, or ->`, the front matter on the next line, and the sum of all of it at the end.
#[must_use]
pub fn encode(summaries: &[(&str, &Summary)]) -> String {
    let mut out = format!("{HEADER}\n");
    for (oid, summary) in summaries {
        match summary {
            Some(front) => {
                let _ = writeln!(out, "{oid} {}\n{front}", front.len());
            }
            None => {
                let _ = writeln!(out, "{oid} -");
            }
        }
    }
    let sum = checksum(out.as_bytes());
    let _ = writeln!(out, "end {sum:016x}");
    out
}

/// The summaries in the text of a file of the cache, or none if the text is not one: another version, cut, torn, or changed by hand.
#[must_use]
pub fn decode(text: &str) -> Option<HashMap<String, Summary>> {
    let mut rest = text.strip_prefix(HEADER)?.strip_prefix('\n')?;
    let mut found = HashMap::new();
    loop {
        let (line, after) = rest.split_once('\n')?;
        if let Some(sum) = line.strip_prefix("end ") {
            let body = text.get(..text.len() - rest.len())?;
            let wanted = u64::from_str_radix(sum, 16).ok()?;
            return (after.is_empty() && checksum(body.as_bytes()) == wanted).then_some(found);
        }
        let (oid, length) = line.split_once(' ')?;
        if oid.is_empty() || !oid.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        if length == "-" {
            found.insert(oid.to_owned(), None);
            rest = after;
        } else {
            let length: usize = length.parse().ok()?;
            let front = after.get(..length)?;
            rest = after.get(length..)?.strip_prefix('\n')?;
            found.insert(oid.to_owned(), Some(front.to_owned()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> [(&'static str, Summary); 2] {
        [
            (
                "0123abcd",
                summarize("---\ntitle: A\npriority: 1\n---\n\nbody\n"),
            ),
            ("beef", summarize("# Notes\n")),
        ]
    }

    fn encoded() -> String {
        let all = sample();
        let refs: Vec<(&str, &Summary)> = all.iter().map(|(o, s)| (*o, s)).collect();
        encode(&refs)
    }

    #[test]
    fn what_is_written_is_read_back() {
        let wanted: HashMap<String, Summary> = sample()
            .into_iter()
            .map(|(o, s)| (o.to_owned(), s))
            .collect();
        assert_eq!(decode(&encoded()), Some(wanted));
        assert_eq!(decode(&encode(&[])), Some(HashMap::new()));
        assert!(summarize("---\nx\n").is_none());
    }

    #[test]
    fn a_file_that_is_cut_changed_or_of_another_version_is_not_read() {
        let good = encoded();
        for end in 0..good.len() {
            if let Some(cut) = good.get(..end) {
                assert_eq!(decode(cut), None, "cut at {end}");
            }
        }
        for (from, to) in [
            ("title: A", "title: B"),
            ("0123abcd", "0123abce"),
            ("issueway-cache 1", "issueway-cache 2"),
        ] {
            assert_eq!(decode(&good.replacen(from, to, 1)), None, "{from}");
        }
        assert_eq!(decode(&format!("{good}more")), None);
    }
}
