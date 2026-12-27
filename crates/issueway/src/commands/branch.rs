//! The branch as a command sees it: the projects, and every issue without its body (which is what the cache keeps).
// WHY: this is a driver; it walks the folders of the code.
#![allow(clippy::disallowed_methods)]

use super::Args;
use crate::store::{Change, Store, TRACKING};
use issueway_core::cache::Listing;
use issueway_core::config::{self, Config, Project};
use issueway_core::format::{self, Access};
use issueway_core::{Id, Issue, github, split_path};
use std::path::Path;

pub(crate) struct Ctx<'a> {
    pub store: &'a Store,
    /// The top of the working tree.
    pub root: &'a Path,
    /// Where in it the command is run.
    pub folder: &'a str,
}

/// A file of the branch that is named like an issue.
struct File {
    path: String,
    oid: String,
    id: Id,
}

pub(crate) struct Branch<'a> {
    store: &'a Store,
    folder: &'a str,
    /// There is no branch yet.
    pub fresh: bool,
    pub config: Config,
    pub config_text: String,
    pub projects: Vec<Project>,
    /// The issues with their front matter and no body, links as they are written.
    pub issues: Vec<Issue>,
    /// What is wrong with the files that are not issues.
    pub problems: Vec<String>,
    files: Vec<File>,
    /// The commit all of this was read from.
    head: Option<String>,
}

/// The folders of the code that one of the patterns matches.
fn folders(root: &Path, patterns: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    for pattern in patterns {
        let mut at = vec![String::new()];
        for segment in pattern.split('/') {
            let mut next = Vec::new();
            for folder in &at {
                let Ok(entries) = std::fs::read_dir(root.join(folder)) else {
                    continue;
                };
                for entry in entries.filter_map(Result::ok) {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if entry.path().is_dir()
                        && !name.starts_with('.')
                        && config::segment_matches(segment, &name)
                    {
                        next.push(if folder.is_empty() {
                            name
                        } else {
                            format!("{folder}/{name}")
                        });
                    }
                }
            }
            at = next;
        }
        found.extend(at);
    }
    found.sort();
    found.dedup();
    found
}

impl<'a> Branch<'a> {
    pub(crate) fn load(ctx: &Ctx<'a>) -> Result<Self, String> {
        let store = ctx.store;
        let head = store.first_head();
        let fresh = head.is_none();
        let listing = head
            .as_deref()
            .map_or_else(|| Ok(Listing::default()), |at| store.listing(at))?;
        let config_text = if fresh {
            config::INITIAL.to_owned()
        } else {
            listing.config
        };
        // WHY: before the rest is read: a newer format may hold what is not known here.
        format::gate(format::of(&config_text)?, format::FORMAT, Access::Read)?;
        let config = Config::parse(&config_text)?;
        let projects = config.projects(&folders(ctx.root, &config.discover));
        let files: Vec<File> = listing
            .files
            .into_iter()
            .filter_map(|(oid, path)| {
                let (id, _, _) = split_path(&path)?;
                Some(File { path, oid, id })
            })
            .collect();
        let tree: Vec<&str> = files.iter().map(|f| f.oid.as_str()).collect();
        let summaries = store.summaries(&tree, &tree)?;
        let mut issues = Vec::new();
        let mut problems = Vec::new();
        for (file, summary) in files.iter().zip(summaries) {
            // WHY: a file with no closed front matter is read whole, to say what is wrong with it as the file says it.
            let text = match issueway_core::cache::text(&summary) {
                Some(text) => text,
                None => store.read(&[file.oid.as_str()])?.join(""),
            };
            match issueway_core::parse(&file.path, &text) {
                Ok(issue) => issues.push(issue),
                Err(problem) => problems.push(problem),
            }
        }
        issues.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(Self {
            store,
            folder: ctx.folder,
            fresh,
            config,
            config_text,
            projects,
            issues,
            problems,
            files,
            head,
        })
    }

    /// The issues with links to old names written as the names they have now.
    pub(crate) fn resolved(&self) -> Vec<Issue> {
        let mut issues = self.issues.clone();
        issueway_core::resolve_aliases(&mut issues);
        issues
    }

    /// Every name in use, old ones included.
    pub(crate) fn names(&self) -> Vec<&Id> {
        self.files
            .iter()
            .map(|f| &f.id)
            .chain(self.issues.iter().flat_map(|i| &i.aliases))
            .collect()
    }

    /// The prefixes that files of the branch are under.
    pub(crate) fn branch_prefixes(&self) -> Vec<&str> {
        let mut found: Vec<&str> = self.files.iter().map(|f| f.id.prefix.as_str()).collect();
        found.sort_unstable();
        found.dedup();
        found
    }

    fn here(&self) -> Option<&Project> {
        config::project_at(&self.projects, self.folder)
    }

    /// The prefixes that `-p` names.
    fn named(&self, patterns: &[String]) -> Result<Vec<String>, String> {
        let mut found: Vec<String> = Vec::new();
        for pattern in patterns {
            let matches = |prefix: &str| prefix.to_lowercase() == pattern.to_lowercase();
            let mut hits: Vec<&str> = self
                .projects
                .iter()
                .filter(|p| matches(&p.prefix) || config::path_matches(pattern, &p.path))
                .map(|p| p.prefix.as_str())
                .collect();
            if hits.is_empty() {
                hits = self
                    .branch_prefixes()
                    .into_iter()
                    .filter(|p| matches(p))
                    .collect();
            }
            if hits.is_empty() {
                return Err(format!(
                    "no project matches `{pattern}`; see: issueway projects"
                ));
            }
            found.extend(hits.into_iter().map(str::to_owned));
        }
        found.sort();
        found.dedup();
        Ok(found)
    }

    /// The projects a listing covers: none for all of them.
    pub(crate) fn scope(&self, args: &Args) -> Result<Option<Vec<String>>, String> {
        if !args.projects.is_empty() {
            return self.named(&args.projects).map(Some);
        }
        if args.all_projects {
            return Ok(None);
        }
        Ok(self
            .here()
            .filter(|p| !p.path.is_empty())
            .map(|p| vec![p.prefix.clone()]))
    }

    /// The project of a bare number: the one `-p` names when it names one, else the one of the current folder.
    pub(crate) fn bare(&self, patterns: &[String]) -> Result<String, String> {
        if !patterns.is_empty()
            && let [one] = self.named(patterns)?.as_slice()
        {
            return Ok(one.clone());
        }
        Ok(self
            .here()
            .map_or_else(|| config::ROOT_PREFIX.to_owned(), |p| p.prefix.clone()))
    }

    /// The one project a new or moved issue goes to.
    pub(crate) fn target(&self, patterns: &[String]) -> Result<Project, String> {
        let project = if patterns.is_empty() {
            self.here()
        } else {
            let named = self.named(patterns)?;
            let [one] = named.as_slice() else {
                return Err(format!("name one project, not {}", named.join(", ")));
            };
            self.projects.iter().find(|p| {
                p.prefix == *one
                    && patterns.iter().any(|x| {
                        x.to_lowercase() == one.to_lowercase() || config::path_matches(x, &p.path)
                    })
            })
        };
        let project = project.ok_or("no such project; see: issueway projects")?;
        if project.prefix.eq_ignore_ascii_case(github::PREFIX) {
            return Err(format!(
                "GH names GitHub issues; add to issues.toml on the issues branch:\n{}",
                config::line_to_add(project)
            ));
        }
        let clashes = config::clashes(&self.projects, project);
        if clashes.is_empty() {
            return Ok(project.clone());
        }
        let folder = |p: &Project| {
            if p.path.is_empty() {
                "the root".to_owned()
            } else {
                p.path.clone()
            }
        };
        let others: Vec<String> = clashes.iter().map(|p| folder(p)).collect();
        Err(format!(
            "{} is the prefix of {} and of {}; add to issues.toml on the issues branch:\n{}",
            project.prefix,
            folder(project),
            others.join(", "),
            config::line_to_add(project)
        ))
    }

    /// The issue that has the name `text`, or had it.
    pub(crate) fn find(&self, text: &str, patterns: &[String]) -> Result<Id, String> {
        let bare = self.bare(patterns)?;
        let wanted = Id::parse(text, Some(&bare))
            .ok_or_else(|| format!("`{text}` is not an issue name (PREFIX-N)"))?;
        self.issues
            .iter()
            .find(|i| i.id.same(&wanted))
            .or_else(|| self.issues.iter().find(|i| i.is_named(&wanted)))
            .map(|i| i.id.clone())
            .or_else(|| {
                self.files
                    .iter()
                    .find(|f| f.id.same(&wanted))
                    .map(|f| f.id.clone())
            })
            .ok_or_else(|| format!("there is no issue {wanted}"))
    }

    /// The issues that the comma separated names of `text` are.
    pub(crate) fn find_all(&self, text: &str, patterns: &[String]) -> Result<Vec<Id>, String> {
        text.split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|n| match github::number(n) {
                Some(number) => Ok(Id::new(github::PREFIX, number)),
                None => self.find(n, patterns),
            })
            .collect()
    }

    /// The whole file of an issue.
    pub(crate) fn full(&self, id: &Id) -> Result<Issue, String> {
        let file = self
            .files
            .iter()
            .find(|f| f.id == *id)
            .ok_or_else(|| format!("there is no issue {id}"))?;
        let text = self.store.read(&[file.oid.as_str()])?.join("");
        issueway_core::parse(&file.path, &text)
    }

    /// Every issue whole.
    pub(crate) fn all_full(&self) -> Result<Vec<Issue>, String> {
        let oids: Vec<&str> = self.files.iter().map(|f| f.oid.as_str()).collect();
        Ok(self
            .files
            .iter()
            .zip(self.store.texts(&oids)?)
            .filter_map(|(file, text)| issueway_core::parse(&file.path, &text).ok())
            .collect())
    }

    /// The change that writes `new` where `old` was (none: it is new), if nothing is wrong with `new` itself.
    pub(crate) fn replace(&self, old: Option<&Issue>, new: &Issue) -> Result<Vec<Change>, String> {
        let mut all = self.issues.clone();
        if let Some(old) = old {
            all.retain(|i| i.id != old.id);
        }
        all.push(new.clone());
        issueway_core::resolve_aliases(&mut all);
        if let Some((_, problem)) = issueway_core::check(&all)
            .into_iter()
            .find(|(id, _)| *id == new.id)
        {
            return Err(problem);
        }
        let mut changes = vec![Change::Write {
            path: new.path(),
            text: issueway_core::render(new),
        }];
        if let Some(old) = old
            && old.path() != new.path()
        {
            changes.push(Change::Remove { path: old.path() });
        }
        Ok(changes)
    }

    /// The change that writes the prefix of `project` in `issues.toml`, when it is not there.
    pub(crate) fn record(&self, project: &Project) -> Result<Option<Change>, String> {
        if project.recorded {
            return Ok(None);
        }
        Ok(Some(Change::Write {
            path: config::FILE.to_owned(),
            text: config::record(&self.config_text, project)?,
        }))
    }
}

/// One change to the branch, made from the files as they are now and tried again from what they are then if someone else changed the branch first.
pub(crate) fn transact<T>(
    ctx: &Ctx,
    plan: impl Fn(&Branch) -> Result<(Vec<Change>, String, T), String>,
) -> Result<T, String> {
    let mut at = None;
    let mut last = String::new();
    for attempt in 0..40_u64 {
        // WHY: those that lost the race wait a little, each a different time, so that they do not meet again at once.
        std::thread::sleep(std::time::Duration::from_millis(
            attempt * 3 + u64::from(std::process::id() % 7),
        ));
        ctx.store.prepare();
        let branch = Branch::load(ctx)?;
        format::gate(
            format::of(&branch.config_text)?,
            format::FORMAT,
            Access::Write,
        )?;
        // WHY: what origin was last seen to have counts too: nothing is written that a newer tool there would be mixed with.
        if ctx.store.revision(TRACKING).is_some() {
            ctx.store.require_format(TRACKING, Access::Read)?;
        }
        let (mut changes, message, result) = plan(&branch)?;
        if changes.is_empty() {
            return Ok(result);
        }
        let has_config = changes
            .iter()
            .any(|c| matches!(c, Change::Write { path, .. } if path == config::FILE));
        if branch.fresh && !has_config {
            changes.push(Change::Write {
                path: config::FILE.to_owned(),
                text: config::INITIAL.to_owned(),
            });
        }
        // WHY: where in the code the change was made goes in its commit, so the files carry no record that changes with every edit.
        let at = match &mut at {
            Some(at) => at,
            none => none.insert(ctx.store.provenance()?),
        };
        // WHY: the commit goes on what the plan was made from; on the head of now, a change made since would be planned over.
        match ctx.store.commit_from(
            branch.head.as_deref(),
            &changes,
            &format!("{message}\n\n{}", at.trailers()),
        ) {
            Ok(_) => return Ok(result),
            Err(e) if e.starts_with("conflict") => last = e,
            Err(e) => return Err(e),
        }
    }
    Err(last)
}
