//! What the commands keep of a file by the id of its blob: its front matter. A blob id names its content, so what is kept is never out of date.

use crate::id::Id;
use std::collections::{BTreeMap, HashMap};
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

/// The first line of the file with what one commit has.
const LISTING: &str = "issueway-listing 1";

/// What a commit of the branch has: the text of its `issues.toml` (empty when there is none), and every file as its blob id and its path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    pub config: String,
    pub files: Vec<(String, String)>,
}

/// The text of the file that keeps the listing of `commit`: the length of the config and the config, a line `<blob id> <path>` for each file, and the sum at the end.
#[must_use]
pub fn encode_listing(commit: &str, listing: &Listing) -> Option<String> {
    let mut out = format!(
        "{LISTING}\n{commit} {}\n{}\n",
        listing.config.len(),
        listing.config
    );
    for (oid, path) in &listing.files {
        if path.contains('\n') {
            return None;
        }
        let _ = writeln!(out, "{oid} {path}");
    }
    let sum = checksum(out.as_bytes());
    let _ = writeln!(out, "end {sum:016x}");
    Some(out)
}

/// The listing in the text of such a file, or none if it is of another commit or damaged.
#[must_use]
pub fn decode_listing(text: &str, commit: &str) -> Option<Listing> {
    let rest = text.strip_prefix(LISTING)?.strip_prefix('\n')?;
    let rest = rest.strip_prefix(commit)?.strip_prefix(' ')?;
    let end = text.strip_suffix('\n')?.rfind('\n')? + 1;
    let (body, sum) = text.split_at_checked(end)?;
    let sum = sum.strip_prefix("end ")?.strip_suffix('\n')?;
    if u64::from_str_radix(sum, 16).ok()? != checksum(body.as_bytes()) {
        return None;
    }
    let (length, rest) = rest.split_once('\n')?;
    let (config, rest) = rest.split_at_checked(length.parse().ok()?)?;
    let files = rest.strip_prefix('\n')?.strip_suffix(text.get(end..)?)?;
    let files = files
        .lines()
        .map(|line| {
            let (oid, path) = line.split_once(' ')?;
            Some((oid.to_owned(), path.to_owned()))
        })
        .collect::<Option<_>>()?;
    Some(Listing {
        config: config.to_owned(),
        files,
    })
}

/// The first line of the file with the issues that commits changed.
const TOUCHED: &str = "issueway-history 1";

/// The text of the file that keeps which issues each commit changed: a line `<commit> <name> …` for each, and the sum at the end.
#[must_use]
pub fn encode_touched(touched: &BTreeMap<String, Vec<Id>>) -> String {
    let mut out = format!("{TOUCHED}\n");
    for (commit, ids) in touched {
        out.push_str(commit);
        for id in ids {
            let _ = write!(out, " {id}");
        }
        out.push('\n');
    }
    let sum = checksum(out.as_bytes());
    let _ = writeln!(out, "end {sum:016x}");
    out
}

/// What such a file says, or none if it is damaged.
#[must_use]
pub fn decode_touched(text: &str) -> Option<BTreeMap<String, Vec<Id>>> {
    let end = text.strip_suffix('\n')?.rfind('\n')? + 1;
    let (body, sum) = text.split_at_checked(end)?;
    let sum = sum.strip_prefix("end ")?.strip_suffix('\n')?;
    if u64::from_str_radix(sum, 16).ok()? != checksum(body.as_bytes()) {
        return None;
    }
    body.strip_prefix(TOUCHED)?
        .strip_prefix('\n')?
        .lines()
        .map(|line| {
            let mut words = line.split(' ');
            let commit = words.next()?.to_owned();
            let ids = words.map(|w| Id::parse(w, None)).collect::<Option<_>>()?;
            Some((commit, ids))
        })
        .collect()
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

    #[test]
    fn a_listing_is_read_back_for_its_commit_only() {
        let listing = Listing {
            config: "format = 2\nend x\n".to_owned(),
            files: vec![
                ("beef".to_owned(), "issues.toml".to_owned()),
                ("0123".to_owned(), "R/open/0001-a b.md".to_owned()),
            ],
        };
        for listing in [Listing::default(), listing] {
            let good = encode_listing("abc1", &listing).unwrap_or_default();
            assert_eq!(decode_listing(&good, "abc1"), Some(listing));
            assert_eq!(decode_listing(&good, "abc"), None);
            assert_eq!(decode_listing(&good, "abc2"), None);
            for end in 0..good.len() {
                assert_eq!(decode_listing(good.get(..end).unwrap_or(""), "abc1"), None);
            }
            assert_eq!(decode_listing(&format!("{good}more\n"), "abc1"), None);
        }
        let odd = Listing {
            files: vec![("1".to_owned(), "a\nb".to_owned())],
            ..Listing::default()
        };
        assert_eq!(encode_listing("abc1", &odd), None);
    }

    #[test]
    fn the_issues_of_commits_are_read_back() {
        let touched = BTreeMap::from([
            (
                "abc".to_owned(),
                vec![Id::new("R", 1), Id::new("MY-APP", 20)],
            ),
            ("def".to_owned(), Vec::new()),
        ]);
        let good = encode_touched(&touched);
        assert_eq!(decode_touched(&good), Some(touched));
        for end in 0..good.len() {
            assert_eq!(decode_touched(good.get(..end).unwrap_or("")), None);
        }
        assert_eq!(decode_touched(&good.replace("R-1", "R-2")), None);
    }
}
