//! `issues.toml`: the projects of a repository and what the priorities mean.

use crate::id::{is_prefix, prefix_of_folder, same_prefix};
use toml_edit::{DocumentMut, Item, Table, TableLike, value};

/// The file at the root of the branch.
pub const FILE: &str = "issues.toml";
/// The prefix of the project at the root of the repository when none is named.
pub const ROOT_PREFIX: &str = "REPO";

/// What `init` writes.
pub const INITIAL: &str = r#"# issueway settings. `format` is the version of what is written on this branch; every other key is optional.
format = 1
#
# default_prefix = "REPO"
#
# [projects]
# discover = ["apps/*", "libs/*"]
#
# [projects."apps/web"]
# prefix = "WEB"
#
# [priorities]
# 1 = "now"
"#;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectEntry {
    pub path: String,
    pub prefix: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Config {
    pub default_prefix: Option<String>,
    /// Patterns of folders that are projects.
    pub discover: Vec<String>,
    pub projects: Vec<ProjectEntry>,
    /// What priority 1 to 4 mean, those that are said.
    pub priorities: Vec<(u8, String)>,
}

/// A project of the repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    /// The folder, with `/`, empty for the root.
    pub path: String,
    pub prefix: String,
    /// The prefix is written in `issues.toml`.
    pub recorded: bool,
}

/// A folder path as it is compared: `/` between the folders, nothing at the ends, empty for the root.
#[must_use]
pub fn normalize(path: &str) -> String {
    path.replace('\\', "/")
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect::<Vec<_>>()
        .join("/")
}

/// Whether the name of one folder matches a pattern in which `*` is any text and `?` one character.
#[must_use]
pub fn segment_matches(pattern: &str, name: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let name: Vec<char> = name.chars().collect();
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, n));
                p += 1;
            }
            Some(c) if *c == '?' || name.get(n) == Some(c) => {
                p += 1;
                n += 1;
            }
            _ => match star {
                Some((at, taken)) => {
                    p = at + 1;
                    n = taken + 1;
                    star = Some((at, taken + 1));
                }
                None => return false,
            },
        }
    }
    pattern.iter().skip(p).all(|c| *c == '*')
}

/// Whether a path matches a pattern folder by folder.
#[must_use]
pub fn path_matches(pattern: &str, path: &str) -> bool {
    let (pattern, path) = (normalize(pattern), normalize(path));
    let mut segments = path.split('/');
    pattern
        .split('/')
        .all(|p| segments.next().is_some_and(|s| segment_matches(p, s)))
        && segments.next().is_none()
}

fn wrong(what: &str) -> String {
    format!("{FILE}: {what}")
}

fn text_of(item: &Item, key: &str) -> Result<String, String> {
    item.as_str()
        .map(str::to_owned)
        .ok_or_else(|| wrong(&format!("{key} is a string")))
}

fn prefix_of(item: &Item, key: &str) -> Result<String, String> {
    let prefix = text_of(item, key)?;
    if is_prefix(&prefix) {
        Ok(prefix)
    } else {
        Err(wrong(&format!(
            "{key} `{prefix}` is not letters, digits, - and _"
        )))
    }
}

fn table<'a>(item: &'a Item, key: &str) -> Result<&'a dyn TableLike, String> {
    item.as_table_like()
        .ok_or_else(|| wrong(&format!("{key} is a table")))
}

fn document(text: &str) -> Result<DocumentMut, String> {
    text.parse::<DocumentMut>()
        .map_err(|e| wrong(e.to_string().trim()))
}

impl Config {
    /// Reads the text of `issues.toml`.
    ///
    /// # Errors
    /// It is not TOML, or has a key or a value that is not known.
    pub fn parse(text: &str) -> Result<Self, String> {
        crate::format::of(text)?;
        let document = document(text)?;
        let mut config = Self::default();
        for (key, item) in document.iter() {
            match key {
                "format" => {}
                "default_prefix" => config.default_prefix = Some(prefix_of(item, key)?),
                "priorities" => {
                    for (number, meaning) in table(item, key)?.iter() {
                        let n = number
                            .parse::<u8>()
                            .ok()
                            .filter(|n| (1..=4).contains(n))
                            .ok_or_else(|| wrong(&format!("unknown key priorities.{number}")))?;
                        config.priorities.push((n, text_of(meaning, number)?));
                    }
                    config.priorities.sort();
                }
                "projects" => config.read_projects(table(item, key)?)?,
                _ => return Err(wrong(&format!("unknown key {key}"))),
            }
        }
        Ok(config)
    }

    fn read_projects(&mut self, projects: &dyn TableLike) -> Result<(), String> {
        for (key, item) in projects.iter() {
            if key == "discover" {
                let not_strings = || wrong("projects.discover is an array of strings");
                for pattern in item.as_array().ok_or_else(not_strings)? {
                    let pattern = pattern.as_str().ok_or_else(not_strings)?;
                    self.discover.push(normalize(pattern));
                }
                continue;
            }
            let mut entry = ProjectEntry {
                path: normalize(key),
                prefix: None,
            };
            for (field, item) in table(item, &format!("projects.{key}"))?.iter() {
                match field {
                    "path" => entry.path = normalize(&text_of(item, field)?),
                    "prefix" => entry.prefix = Some(prefix_of(item, field)?),
                    _ => return Err(wrong(&format!("unknown key projects.{key}.{field}"))),
                }
            }
            self.projects.push(entry);
        }
        Ok(())
    }

    /// The projects: the root, those the file names, and `folders` (the folders of the code that `discover` matches).
    #[must_use]
    pub fn projects(&self, folders: &[String]) -> Vec<Project> {
        let mut found = vec![Project {
            path: String::new(),
            prefix: self
                .default_prefix
                .clone()
                .unwrap_or_else(|| ROOT_PREFIX.to_owned()),
            recorded: self.default_prefix.is_some(),
        }];
        let named = self
            .projects
            .iter()
            .map(|e| (e.path.clone(), e.prefix.clone()));
        let discovered = folders.iter().map(|f| (normalize(f), None));
        for (path, prefix) in named.chain(discovered) {
            if let Some(project) = found.iter_mut().find(|p| p.path == path) {
                if let Some(prefix) = prefix {
                    project.prefix = prefix;
                    project.recorded = true;
                }
                continue;
            }
            let recorded = prefix.is_some();
            let prefix =
                prefix.unwrap_or_else(|| prefix_of_folder(path.rsplit('/').next().unwrap_or("")));
            if !prefix.is_empty() {
                found.push(Project {
                    path,
                    prefix,
                    recorded,
                });
            }
        }
        found
    }
}

/// The project a folder of the code is in: the one with the longest path at or above it.
#[must_use]
pub fn project_at<'a>(projects: &'a [Project], folder: &str) -> Option<&'a Project> {
    let folder = normalize(folder);
    projects
        .iter()
        .filter(|p| {
            p.path.is_empty()
                || folder == p.path
                || folder
                    .strip_prefix(&p.path)
                    .is_some_and(|rest| rest.starts_with('/'))
        })
        .max_by_key(|p| p.path.len())
}

/// The projects that keep `project` from using its prefix: a written prefix wins over one made from a folder name.
#[must_use]
pub fn clashes<'a>(projects: &'a [Project], project: &Project) -> Vec<&'a Project> {
    projects
        .iter()
        .filter(|o| o.path != project.path && same_prefix(&o.prefix, &project.prefix))
        .filter(|o| o.recorded || !project.recorded)
        .collect()
}

/// What to add to `issues.toml` so that `project` has a prefix of its own.
#[must_use]
pub fn line_to_add(project: &Project) -> String {
    if project.path.is_empty() {
        format!("default_prefix = \"{}2\"", project.prefix)
    } else {
        format!(
            "[projects.\"{}\"]\nprefix = \"{}2\"",
            project.path, project.prefix
        )
    }
}

fn set_prefix(document: &mut DocumentMut, path: &str, prefix: &str) -> Result<(), String> {
    if path.is_empty() {
        document.insert("default_prefix", value(prefix));
        return Ok(());
    }
    let projects = document
        .entry("projects")
        .or_insert_with(|| {
            let mut table = Table::new();
            table.set_implicit(true);
            Item::Table(table)
        })
        .as_table_like_mut()
        .ok_or_else(|| wrong("projects is a table"))?;
    let key = projects
        .iter()
        .find(|(key, item)| {
            item.as_table_like().is_some_and(|t| {
                let at = t.get("path").and_then(Item::as_str).unwrap_or(key);
                normalize(at) == path
            })
        })
        .map_or_else(|| path.to_owned(), |(key, _)| key.to_owned());
    if projects.get(&key).is_none() {
        projects.insert(&key, Item::Table(Table::new()));
    }
    let entry = projects
        .get_mut(&key)
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| wrong(&format!("projects.{key} is a table")))?;
    entry.insert("prefix", value(prefix));
    Ok(())
}

/// The text of `issues.toml` with the prefix of `project` written in it; comments and the rest stay.
///
/// # Errors
/// The text is not a valid file.
pub fn record(text: &str, project: &Project) -> Result<String, String> {
    let mut document = document(text)?;
    set_prefix(&mut document, &project.path, &project.prefix)?;
    Ok(document.to_string())
}

/// The text after a merge of `issues.toml`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Merged {
    pub text: String,
    /// The prefixes (ours, theirs) that differ for one folder.
    pub renamed: Vec<(String, String)>,
    /// The keys both sides changed, where ours was kept.
    pub conflicts: Vec<String>,
}

fn same(a: Option<&Item>, b: Option<&Item>) -> bool {
    let text = |i: &Item| i.to_string().trim().to_owned();
    a.map(text) == b.map(text)
}

/// Puts what `ours` changed since `base` into `theirs`, key by key.
fn merge_tables(
    at: &str,
    base: Option<&dyn TableLike>,
    ours: &dyn TableLike,
    theirs: &mut dyn TableLike,
    merged: &mut Merged,
) {
    let was = |key: &str| base.and_then(|b| b.get(key));
    for (key, mine) in ours.iter() {
        let before = was(key);
        if same(Some(mine), before) {
            continue;
        }
        let name = if at.is_empty() {
            key.to_owned()
        } else {
            format!("{at}.{key}")
        };
        if let Some(table) = mine.as_table_like()
            && let Some(other) = theirs.get_mut(key).and_then(Item::as_table_like_mut)
        {
            let before = before.and_then(Item::as_table_like);
            merge_tables(&name, before, table, other, merged);
            continue;
        }
        let other = theirs.get(key);
        let changed_there = !same(other, before) && !same(other, Some(mine));
        if changed_there && (key == "prefix" || key == "default_prefix") {
            if let (Some(a), Some(b)) = (mine.as_str(), other.and_then(Item::as_str)) {
                merged.renamed.push((a.to_owned(), b.to_owned()));
            }
            continue;
        }
        if changed_there {
            merged
                .conflicts
                .push(format!("{FILE}: {name} changed on both sides; kept yours"));
        }
        match theirs.get_mut(key) {
            Some(item) => *item = mine.clone(),
            None => {
                theirs.insert(key, mine.clone());
            }
        }
    }
    let removed: Vec<String> = base
        .map(|b| {
            b.iter()
                .filter(|(key, _)| ours.get(key).is_none())
                .map(|(key, _)| key.to_owned())
                .collect()
        })
        .unwrap_or_default();
    for key in removed {
        theirs.remove(&key);
    }
}

/// Puts what `ours` changed since `base` into `theirs`. Where `theirs` names the prefix of a folder otherwise it wins, and the issues of `ours` take its name.
///
/// # Errors
/// One of the texts is not TOML.
pub fn merge(base: &str, ours: &str, theirs: &str) -> Result<Merged, String> {
    if base == theirs {
        return Ok(Merged {
            text: ours.to_owned(),
            ..Merged::default()
        });
    }
    let (was, mine, mut other) = (document(base)?, document(ours)?, document(theirs)?);
    let mut merged = Merged::default();
    merge_tables(
        "",
        Some(was.as_table()),
        mine.as_table(),
        other.as_table_mut(),
        &mut merged,
    );
    merged.text = other.to_string();
    Config::parse(&merged.text)?;
    Ok(merged)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = r#"# keep me
format = 1
default_prefix = "ALL"

[projects]
discover = ["games/*/*", "modules/*"]

[projects."engine"]
path = "engine"
prefix = "EN"

[projects."games/studio/pebble-knights"]
prefix = "PK"

[priorities]
2 = "next"
1 = "now"
"#;

    fn folders() -> Vec<String> {
        [
            "games/studio/pebble-knights",
            "games/studio/toast",
            "modules/ui",
        ]
        .map(str::to_owned)
        .into()
    }

    #[test]
    fn projects_are_the_root_the_named_and_the_discovered() -> Result<(), String> {
        let config = Config::parse(TEXT)?;
        let projects = config.projects(&folders());
        let found: Vec<(&str, &str, bool)> = projects
            .iter()
            .map(|p| (p.path.as_str(), p.prefix.as_str(), p.recorded))
            .collect();
        assert_eq!(
            found,
            [
                ("", "ALL", true),
                ("engine", "EN", true),
                ("games/studio/pebble-knights", "PK", true),
                ("games/studio/toast", "TOAST", false),
                ("modules/ui", "UI", false),
            ]
        );
        assert_eq!(
            config.priorities,
            [(1, "now".to_owned()), (2, "next".to_owned())]
        );
        let at = |folder: &str| project_at(&projects, folder).map(|p| p.prefix.as_str());
        assert_eq!(at("modules/ui/src/x"), Some("UI"));
        assert_eq!(at("modules/uix"), Some("ALL"));
        assert_eq!(at(""), Some("ALL"));
        let plain = Config::default().projects(&[]);
        assert_eq!(plain.first().map(|p| p.prefix.as_str()), Some("REPO"));
        Ok(())
    }

    #[test]
    fn unknown_keys_are_errors() {
        for (text, wanted) in [
            ("colour = 1", "colour"),
            ("[projects.\"a\"]\nnick = \"x\"", "nick"),
            ("[priorities]\n5 = \"x\"", "priorities.5"),
            ("default_prefix = \"a b\"", "a b"),
            ("= 1", "issues.toml"),
        ] {
            let text = format!("format = 1\n{text}");
            let error = Config::parse(&text).err().unwrap_or_default();
            assert!(error.contains(wanted), "{text}: {error}");
        }
        assert_eq!(Config::parse(INITIAL), Ok(Config::default()));
    }

    #[test]
    fn a_prefix_is_written_and_the_rest_stays() -> Result<(), String> {
        let project = |path: &str, prefix: &str| Project {
            path: path.to_owned(),
            prefix: prefix.to_owned(),
            recorded: false,
        };
        let text = record(TEXT, &project("modules/ui", "UI"))?;
        assert!(text.starts_with("# keep me\n"), "{text}");
        assert!(
            text.contains("[projects.\"modules/ui\"]\nprefix = \"UI\""),
            "{text}"
        );
        let root = record(INITIAL, &project("", "REPO"))?;
        assert_eq!(
            Config::parse(&root)?.default_prefix.as_deref(),
            Some("REPO")
        );
        let first = record("", &project("a", "A"))?;
        assert_eq!(first, "[projects.a]\nprefix = \"A\"\n");
        Ok(())
    }

    #[test]
    fn a_prefix_that_clashes_is_refused_for_the_one_that_did_not_write_it() -> Result<(), String> {
        let config = Config::parse("format = 1\n[projects.\"a/x\"]\nprefix = \"X\"")?;
        let projects = config.projects(&["b/x".to_owned()]);
        let find = |path: &str| projects.iter().find(|p| p.path == path);
        let written = find("a/x").ok_or("a/x")?;
        let made = find("b/x").ok_or("b/x")?;
        assert!(clashes(&projects, written).is_empty());
        assert_eq!(clashes(&projects, made).len(), 1);
        assert_eq!(line_to_add(made), "[projects.\"b/x\"]\nprefix = \"X2\"");
        Ok(())
    }

    #[test]
    fn two_changes_of_the_file_are_merged() -> Result<(), String> {
        let ours = "format = 1\n[projects.a]\nprefix = \"A\"\n\n[projects.b]\nprefix = \"B\"\n";
        let theirs = "format = 1\ndefault_prefix = \"REPO\"\n[projects.b]\nprefix = \"BEE\"\n";
        let merged = merge("", ours, theirs)?;
        let (text, renamed) = (merged.text, merged.renamed);
        let config = Config::parse(&text)?;
        assert_eq!(config.projects.len(), 2, "{text}");
        assert_eq!(config.default_prefix.as_deref(), Some("REPO"));
        assert_eq!(renamed, [("B".to_owned(), "BEE".to_owned())]);

        let base = "format = 1\n[priorities]\n1 = \"now\"\n";
        let ours = "format = 1\n[priorities]\n1 = \"soon\"\n[projects]\ndiscover = [\"a/*\"]\n";
        let theirs = "format = 1\n[priorities]\n1 = \"today\"\n2 = \"later\"\n";
        let merged = merge(base, ours, theirs)?;
        let config = Config::parse(&merged.text)?;
        assert_eq!(config.discover, ["a/*"]);
        assert_eq!(
            config.priorities,
            [(1, "soon".to_owned()), (2, "later".to_owned())]
        );
        assert_eq!(merged.conflicts.len(), 1, "{:?}", merged.conflicts);
        Ok(())
    }

    #[test]
    fn patterns_match_folder_by_folder() {
        assert!(path_matches("games/studio/*", "games/studio/toast"));
        assert!(path_matches(
            "games/*/pebble-*",
            "games/studio/pebble-knights"
        ));
        assert!(!path_matches("games/*", "games/studio/toast"));
        assert!(segment_matches("a?c*", "abcdef") && !segment_matches("a?c", "abcd"));
    }
}
