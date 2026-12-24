//! The version of what is written on the branch, `format` in `issues.toml`. It goes up with any change of the layout, the fields, the keys of `issues.toml` or the
//! rules of numbering, so that tools of different versions never mix on one repository.

use crate::config;
use crate::github;
use crate::id::same_prefix;
use crate::merge::Files;
use toml_edit::{DocumentMut, value};

/// The format this tool reads and writes.
pub const FORMAT: u32 = 2;

/// What a command is about to do with the branch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
}

fn document(text: &str) -> Result<DocumentMut, String> {
    text.parse::<DocumentMut>()
        .map_err(|e| format!("{}: {}", config::FILE, e.to_string().trim()))
}

/// The format that the text of `issues.toml` names. Nothing else of the file is looked at: a newer format may have keys that are not known here.
///
/// # Errors
/// The file is not TOML, or `format` is missing or is not a whole number from 1.
pub fn of(text: &str) -> Result<u32, String> {
    let document = document(text)?;
    let Some(item) = document.get("format") else {
        return Err(format!("{}: format is missing", config::FILE));
    };
    item.as_integer()
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0)
        .ok_or_else(|| format!("{}: format is a whole number from 1", config::FILE))
}

/// Whether a tool that writes format `current` may do `access` on a branch of format `found`: a newer one not at all, an older one only read.
///
/// # Errors
/// It may not; the message says what to do.
pub fn gate(found: u32, current: u32, access: Access) -> Result<(), String> {
    if found > current {
        Err(format!(
            "the issues branch has format {found}, newer than format {current} of this issueway: update issueway"
        ))
    } else if found < current && access == Access::Write {
        Err(format!(
            "the issues branch has format {found}, older than format {current} of this issueway; run: issueway migrate"
        ))
    } else {
        Ok(())
    }
}

/// Turns the files of one format into those of the next.
pub struct Step {
    /// The format it starts from; it gives `from + 1`.
    pub from: u32,
    pub run: fn(&mut Files) -> Result<(), String>,
}

/// Format 2: `GH-N` in `waits-on` and `refs` names a GitHub issue, so no project has the prefix `GH`.
fn github_names(files: &mut Files) -> Result<(), String> {
    let used = files.keys().any(|path| {
        path.split_once('/')
            .is_some_and(|(prefix, _)| same_prefix(prefix, github::PREFIX))
    });
    if used {
        return Err(
            "GH now names GitHub issues, and this branch has issues of a project GH; move them with the old issueway: issueway move GH-N -p <project>"
                .to_owned(),
        );
    }
    Ok(())
}

/// The chain of steps up to [`FORMAT`].
pub const STEPS: &[Step] = &[Step {
    from: 1,
    run: github_names,
}];

/// The files of format `from` as files of format `to`, one step after the other, with the new format written in `issues.toml`.
///
/// # Errors
/// A step is missing from the chain, or one of them fails.
pub fn migrate(mut files: Files, from: u32, to: u32, steps: &[Step]) -> Result<Files, String> {
    for at in from..to {
        let step = steps
            .iter()
            .find(|s| s.from == at)
            .ok_or_else(|| format!("there is no step from format {at}"))?;
        (step.run)(&mut files)?;
    }
    let mut document = document(files.get(config::FILE).map_or("", String::as_str))?;
    // WHY: an assignment to the item keeps the comment above the key; `insert` drops it.
    match document.get_mut("format") {
        Some(item) => *item = value(i64::from(to)),
        None => {
            document.insert("format", value(i64::from(to)));
        }
    }
    files.insert(config::FILE.to_owned(), document.to_string());
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_format_is_read_alone() {
        assert_eq!(of("format = 1\n"), Ok(1));
        assert_eq!(of("format = 7\nfrom_the_future = true\n"), Ok(7));
        for bad in ["", "format = 0", "format = -1", "format = \"1\"", "= 1"] {
            assert!(of(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn newer_is_refused_and_older_is_only_read() {
        for access in [Access::Read, Access::Write] {
            assert_eq!(gate(2, 2, access), Ok(()));
            let newer = gate(3, 2, access).err().unwrap_or_default();
            assert!(newer.contains("update issueway"), "{newer}");
        }
        assert_eq!(gate(1, 2, Access::Read), Ok(()));
        let older = gate(1, 2, Access::Write).err().unwrap_or_default();
        assert!(older.contains("issueway migrate"), "{older}");
    }

    fn add(files: &mut Files, line: &str) {
        files.entry("log".to_owned()).or_default().push_str(line);
    }

    #[test]
    fn the_steps_run_in_order_and_the_format_is_written() -> Result<(), String> {
        const CHAIN: &[Step] = &[
            Step {
                from: 2,
                run: |f| {
                    add(f, "b");
                    Ok(())
                },
            },
            Step {
                from: 1,
                run: |f| {
                    add(f, "a");
                    Ok(())
                },
            },
        ];
        let files = Files::from([(config::FILE.to_owned(), "# kept\nformat = 1\n".to_owned())]);
        let done = migrate(files.clone(), 1, 3, CHAIN)?;
        assert_eq!(done.get("log").map(String::as_str), Some("ab"));
        assert_eq!(
            done.get(config::FILE).map(String::as_str),
            Some("# kept\nformat = 3\n")
        );
        assert!(migrate(files, 1, 4, CHAIN).is_err());
        Ok(())
    }
}
