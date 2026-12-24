//! GitHub issues, named `GH-N`: what is read from `gh`, and the links an issue holds to them. Nothing of GitHub is kept but the link.

use crate::id::{Id, same_prefix};
use crate::issue::Issue;

/// The prefix of GitHub issues; no project may use it.
pub const PREFIX: &str = "GH";

/// Before the address of the GitHub issue an issue is published as, in its `refs`.
pub const PUBLISHED: &str = "published:";

/// Whether `id` names a GitHub issue.
#[must_use]
pub fn is_github(id: &Id) -> bool {
    same_prefix(&id.prefix, PREFIX)
}

/// The number of `GH-N` or `#GH-N`.
#[must_use]
pub fn number(text: &str) -> Option<u32> {
    Id::parse(text, None).filter(is_github).map(|id| id.number)
}

/// `host/owner/name`, as `gh -R` takes it, from the address of a remote.
#[must_use]
pub fn repository(url: &str) -> Option<String> {
    let url = url.trim();
    let (host, path) = if let Some((scheme, rest)) = url.split_once("://") {
        if !["https", "http", "ssh", "git"].contains(&scheme) {
            return None;
        }
        rest.split_once('/')?
    } else {
        url.split_once(':')?
    };
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    let host = host.split_once(':').map_or(host, |(host, _)| host);
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, name) = path.split_once('/')?;
    // WHY: one letter before `:` is a drive of Windows.
    let ok = host.len() > 1 && !owner.is_empty() && !name.is_empty() && !name.contains('/');
    ok.then(|| format!("{host}/{owner}/{name}"))
}

/// The number at the end of the address of an issue or a pull request.
#[must_use]
pub fn number_of_url(url: &str) -> Option<u32> {
    url.trim().rsplit_once('/')?.1.parse().ok()
}

/// The issue of `repository` that `refs` say this one is published as.
#[must_use]
pub fn published(refs: &[String], repository: &str) -> Option<u32> {
    let wanted = format!("https://{repository}/issues/").to_lowercase();
    refs.iter().find_map(|r| {
        r.strip_prefix(PUBLISHED)?
            .to_lowercase()
            .strip_prefix(&wanted)?
            .parse()
            .ok()
    })
}

/// The GitHub issues `issue` names: what it waits on, its refs, and where it is published.
#[must_use]
pub fn linked(issue: &Issue, repository: Option<&str>) -> Vec<u32> {
    let mut found: Vec<u32> = issue
        .waits_on
        .iter()
        .filter(|id| is_github(id))
        .map(|id| id.number)
        .chain(issue.refs.iter().filter_map(|r| number(r)))
        .chain(repository.and_then(|r| published(&issue.refs, r)))
        .collect();
    found.sort_unstable();
    found.dedup();
    found
}

/// The fields of a line of `jq`'s `@tsv`, without the control characters that could act on a terminal.
#[must_use]
pub fn fields(line: &str) -> Vec<String> {
    line.split('\t')
        .map(|field| {
            let mut out = String::new();
            let mut chars = field.chars();
            while let Some(c) = chars.next() {
                let c = match c {
                    '\\' => match chars.next() {
                        Some('n') => '\n',
                        Some('t') => '\t',
                        Some('r') => '\r',
                        Some(other) => other,
                        None => break,
                    },
                    c => c,
                };
                if !c.is_control() || c == '\n' || c == '\t' {
                    out.push(c);
                }
            }
            out
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_of_github_is_told_apart() {
        assert_eq!(number("#gh-12"), Some(12));
        assert_eq!(number("GH-3"), Some(3));
        for other in ["12", "REPO-12", "GH-", "published:GH-1"] {
            assert_eq!(number(other), None, "{other}");
        }
    }

    #[test]
    fn a_remote_gives_its_repository() {
        for url in [
            "https://github.com/acme/widgets.git",
            "https://user@github.com/acme/widgets/",
            "git@github.com:acme/widgets.git",
            "ssh://git@github.com:22/acme/widgets",
        ] {
            assert_eq!(
                repository(url).as_deref(),
                Some("github.com/acme/widgets"),
                "{url}"
            );
        }
        for url in ["../bare.git", "C:/repos/bare.git", "file:///a/b", "x"] {
            assert_eq!(repository(url), None, "{url}");
        }
    }

    #[test]
    fn a_published_link_is_of_one_repository() {
        let refs = vec![
            "https://github.com/acme/widgets/issues/1".to_owned(),
            "published:https://github.com/Acme/Widgets/issues/7".to_owned(),
        ];
        assert_eq!(published(&refs, "github.com/acme/widgets"), Some(7));
        assert_eq!(published(&refs, "github.com/acme/other"), None);
    }

    #[test]
    fn a_line_of_gh_is_read_and_cleaned() {
        assert_eq!(
            fields("1\ta\\nb\\\\n\u{1b}[31m\\r\tz"),
            ["1", "a\nb\\n[31m", "z"]
        );
    }
}
