use crate::id::{Id, is_prefix};
use std::fmt::Write as _;

/// Where an issue is in its life; the folder it is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    Open,
    /// Somebody works on it: it names the branch.
    Working,
    /// Not buildable yet: it names the issues it waits on.
    Waiting,
    Done,
    Dropped,
}

impl Status {
    pub const ALL: [Status; 5] = [
        Status::Open,
        Status::Working,
        Status::Waiting,
        Status::Done,
        Status::Dropped,
    ];

    #[must_use]
    pub const fn folder(self) -> &'static str {
        match self {
            Status::Open => "open",
            Status::Working => "working",
            Status::Waiting => "waiting",
            Status::Done => "done",
            Status::Dropped => "dropped",
        }
    }

    #[must_use]
    pub fn from_folder(name: &str) -> Option<Status> {
        Status::ALL.into_iter().find(|s| s.folder() == name)
    }

    #[must_use]
    pub const fn closed(self) -> bool {
        matches!(self, Status::Done | Status::Dropped)
    }
}

/// What kind of work it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bug,
    Design,
    Feature,
    Perf,
    /// A question an experiment or a study answers, where it is not known yet that anything will be built.
    Research,
    Debt,
    Docs,
    /// An issue that is its sub-issues: it is done when all of them are closed.
    Tracking,
}

impl Kind {
    pub const ALL: [Kind; 8] = [
        Kind::Bug,
        Kind::Design,
        Kind::Feature,
        Kind::Perf,
        Kind::Research,
        Kind::Debt,
        Kind::Docs,
        Kind::Tracking,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Kind::Bug => "bug",
            Kind::Design => "design",
            Kind::Feature => "feature",
            Kind::Perf => "perf",
            Kind::Research => "research",
            Kind::Debt => "debt",
            Kind::Docs => "docs",
            Kind::Tracking => "tracking",
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.name() == text)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub id: Id,
    pub slug: String,
    pub status: Status,
    pub title: String,
    /// 1 is the most urgent, 4 the least.
    pub priority: u8,
    pub kind: Kind,
    /// The component or the topic.
    pub area: String,
    /// The issue this is a part of, if any.
    pub parent: Option<Id>,
    /// Free labels, lower case words joined by `-`.
    pub tags: Vec<String>,
    /// The issues that must be done first, for an issue that is `Waiting`.
    pub waits_on: Vec<Id>,
    /// Documents it is recorded in or follows from (paths or links).
    pub refs: Vec<String>,
    /// Names it had before it was moved to another project.
    pub aliases: Vec<Id>,
    /// Who started it.
    pub owner: Option<String>,
    /// The branch the work is on, for an issue that is `Working`; a `Done` one keeps it as a record.
    pub branch: Option<String>,
    pub body: String,
}

impl Issue {
    /// The path of its file on the branch.
    #[must_use]
    pub fn path(&self) -> String {
        format!(
            "{}/{}/{:04}-{}.md",
            self.id.prefix,
            self.status.folder(),
            self.id.number,
            self.slug
        )
    }

    /// Whether `id` is its name or one it had.
    #[must_use]
    pub fn is_named(&self, id: &Id) -> bool {
        self.id.same(id) || self.aliases.iter().any(|a| a.same(id))
    }
}

/// A path `PREFIX/state/NNNN-slug.md` as the name, the slug and the state of the issue in it.
#[must_use]
pub fn split_path(path: &str) -> Option<(Id, &str, Status)> {
    let mut parts = path.split('/');
    let (prefix, folder, file) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || !is_prefix(prefix) {
        return None;
    }
    let status = Status::from_folder(folder)?;
    let (number, slug) = file.strip_suffix(".md")?.split_once('-')?;
    if number.len() < 4 || slug.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((Id::new(prefix, number.parse().ok()?), slug, status))
}

/// A title as the slug of a file name: lower case words joined by `-`, letters of any language, at most 60 characters.
#[must_use]
pub fn slugify(title: &str) -> String {
    let mut slug = String::new();
    for c in title.chars() {
        if c.is_alphanumeric() {
            slug.extend(c.to_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    let cut: String = slug.chars().take(60).collect();
    let cut = cut.trim_matches('-');
    if cut.is_empty() {
        "issue".to_owned()
    } else {
        cut.to_owned()
    }
}

/// Whether `text` can be a tag: lower case letters and digits in words joined by single `-`.
#[must_use]
pub fn is_tag(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with('-')
        && !text.ends_with('-')
        && !text.contains("--")
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn list(text: &str) -> impl Iterator<Item = &str> {
    text.split(',').map(str::trim).filter(|s| !s.is_empty())
}

/// Reads the text of the file at `path`.
///
/// # Errors
/// A path that is not `PREFIX/state/NNNN-slug.md`, a front matter that is missing or lacks a field, or a value that the field does not take.
pub fn parse(path: &str, text: &str) -> Result<Issue, String> {
    let (id, slug, status) =
        split_path(path).ok_or_else(|| format!("{path}: the name is not NNNN-slug.md"))?;
    // WHY: an editor on Windows writes CRLF.
    let text = text.replace("\r\n", "\n");
    let rest = text
        .strip_prefix("---\n")
        .ok_or_else(|| format!("{path}: the file does not start with ---"))?;
    let (front, body) = rest
        .split_once("\n---\n")
        .ok_or_else(|| format!("{path}: the front matter is not closed by ---"))?;
    let mut fields: Vec<(&str, &str)> = Vec::new();
    for line in front.lines() {
        let (key, value) = line
            .split_once(':')
            .ok_or_else(|| format!("{path}: \"{line}\" is not key: value"))?;
        fields.push((key.trim(), value.trim()));
    }
    let get = |key: &str| {
        fields
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| *v)
            .filter(|v| !v.is_empty())
    };
    let need = |key: &str| get(key).ok_or_else(|| format!("{path}: {key} is missing"));
    let priority: u8 = need("priority")?
        .parse()
        .ok()
        .filter(|p| (1..=4).contains(p))
        .ok_or_else(|| format!("{path}: priority is 1, 2, 3 or 4"))?;
    let kind_text = need("kind")?;
    let kind =
        Kind::parse(kind_text).ok_or_else(|| format!("{path}: kind `{kind_text}` is not known"))?;
    let name = |field: &str, text: &str| {
        Id::parse(text, Some(&id.prefix))
            .ok_or_else(|| format!("{path}: {field} `{text}` is not #PREFIX-N"))
    };
    let names = |field: &str| {
        list(get(field).unwrap_or(""))
            .map(|n| name(field, n))
            .collect::<Result<Vec<_>, _>>()
    };
    let waits_on = names("waits-on")?;
    let aliases = names("aliases")?;
    let parent = get("parent").map(|v| name("parent", v)).transpose()?;
    let tags = list(get("tags").unwrap_or(""))
        .map(|t| {
            if is_tag(t) {
                Ok(t.to_owned())
            } else {
                Err(format!(
                    "{path}: tag `{t}` is not lower case words joined by -"
                ))
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Issue {
        slug: slug.to_owned(),
        status,
        title: need("title")?.to_owned(),
        priority,
        kind,
        area: need("area")?.to_owned(),
        parent,
        tags,
        waits_on,
        refs: list(get("refs").unwrap_or("")).map(str::to_owned).collect(),
        aliases,
        owner: get("owner").map(str::to_owned),
        branch: get("branch").map(str::to_owned),
        body: body.trim_start_matches('\n').to_owned(),
        id,
    })
}

fn names(ids: &[Id]) -> String {
    ids.iter()
        .map(|i| format!("#{i}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The text of the file of an issue.
#[must_use]
pub fn render(issue: &Issue) -> String {
    let mut out = String::from("---\n");
    let _ = writeln!(out, "title: {}", issue.title);
    let _ = writeln!(out, "priority: {}", issue.priority);
    let _ = writeln!(out, "kind: {}", issue.kind.name());
    let _ = writeln!(out, "area: {}", issue.area);
    if let Some(parent) = &issue.parent {
        let _ = writeln!(out, "parent: #{parent}");
    }
    if !issue.tags.is_empty() {
        let _ = writeln!(out, "tags: {}", issue.tags.join(", "));
    }
    if !issue.waits_on.is_empty() {
        let _ = writeln!(out, "waits-on: {}", names(&issue.waits_on));
    }
    if !issue.refs.is_empty() {
        let _ = writeln!(out, "refs: {}", issue.refs.join(", "));
    }
    if !issue.aliases.is_empty() {
        let _ = writeln!(out, "aliases: {}", names(&issue.aliases));
    }
    if let Some(owner) = &issue.owner {
        let _ = writeln!(out, "owner: {owner}");
    }
    if let Some(branch) = &issue.branch {
        let _ = writeln!(out, "branch: {branch}");
    }
    out.push_str("---\n\n");
    out.push_str(issue.body.trim_start_matches('\n'));
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Issue {
        Issue {
            id: Id::new("GW", 7),
            slug: "a-title".to_owned(),
            status: Status::Working,
            title: "A title".to_owned(),
            priority: 2,
            kind: Kind::Perf,
            area: "core".to_owned(),
            parent: Some(Id::new("REPO", 1)),
            tags: vec!["m4".to_owned()],
            waits_on: vec![Id::new("GW", 3), Id::new("REPO", 4)],
            refs: vec!["docs/ir.md".to_owned()],
            aliases: vec![Id::new("REPO", 9)],
            owner: Some("sam".to_owned()),
            branch: Some("feat/x".to_owned()),
            body: "## Why\n\nBecause.\n".to_owned(),
        }
    }

    #[test]
    fn an_issue_survives_being_written_and_read() {
        let one = sample();
        assert_eq!(one.path(), "GW/working/0007-a-title.md");
        assert_eq!(parse(&one.path(), &render(&one)), Ok(one.clone()));
        let crlf = render(&one).replace('\n', "\r\n");
        assert_eq!(parse(&one.path(), &crlf), Ok(one));
    }

    #[test]
    fn a_bare_number_in_a_file_is_in_its_own_project() {
        let text = render(&sample()).replace("#GW-3", "#3");
        let back = parse("GW/open/0007-x.md", &text).map(|i| i.waits_on);
        assert_eq!(
            back.ok().and_then(|w| w.first().cloned()),
            Some(Id::new("GW", 3))
        );
    }

    #[test]
    fn what_is_wrong_in_a_file_is_said() {
        let good = render(&sample());
        for (path, text, wanted) in [
            ("GW/open/7-x.md", good.clone(), "the name"),
            (
                "GW/open/0001-x.md",
                good.replace("---\n", ""),
                "does not start",
            ),
            (
                "GW/open/0001-x.md",
                good.replacen("priority: 2", "priority: 5", 1),
                "priority",
            ),
            (
                "GW/open/0001-x.md",
                good.replacen("kind: perf", "kind: nope", 1),
                "kind",
            ),
            (
                "GW/open/0001-x.md",
                good.replacen("area: core\n", "", 1),
                "area is missing",
            ),
            (
                "GW/open/0001-x.md",
                good.replacen("#REPO-1\n", "one\n", 1),
                "parent",
            ),
            (
                "GW/open/0001-x.md",
                good.replacen("\n---\n", "\n", 1),
                "not closed",
            ),
        ] {
            let error = parse(path, &text).err().unwrap_or_default();
            assert!(error.contains(wanted), "{path}: {error}");
        }
    }

    #[test]
    fn a_path_is_a_project_a_state_and_a_name() {
        assert_eq!(
            split_path("GW/open/0012-a-b.md"),
            Some((Id::new("GW", 12), "a-b", Status::Open))
        );
        assert!(split_path("GW/open/12345-a.md").is_some());
        for bad in [
            "open/0001-a.md",
            "GW/nope/0001-a.md",
            "GW/open/12-a.md",
            "GW/open/0012-.md",
            "GW/open/0012-a.txt",
            "a/b/open/0012-a.md",
        ] {
            assert_eq!(split_path(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_title_of_any_language_becomes_a_slug() {
        assert_eq!(
            slugify("Panic's Buffer: 1 KiB, fixed!"),
            "panic-s-buffer-1-kib-fixed"
        );
        assert_eq!(
            slugify("Caf\u{e9} \u{65e5}\u{672c}"),
            "caf\u{e9}-\u{65e5}\u{672c}"
        );
        assert_eq!(slugify("  --  "), "issue");
        assert!(slugify(&"word ".repeat(40)).len() <= 60);
    }
}
