//! What `update` reads: the install receipt of the install script, and the tags of the releases.

/// The parts of an install receipt that are used.
#[derive(Debug, PartialEq, Eq)]
pub struct Receipt {
    /// The folder the script installed under; the program is in its `bin`.
    pub prefix: String,
    /// The script added the folder to `PATH`.
    pub modify_path: bool,
}

/// What follows `"key":` in `text`.
fn after<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(&format!("\"{key}\""))?;
    Some(rest.trim_start().strip_prefix(':')?.trim_start())
}

/// The JSON string that `text` starts with.
fn string(text: &str) -> Option<String> {
    let mut chars = text.strip_prefix('"')?.chars();
    let mut found = String::new();
    loop {
        match chars.next()? {
            '"' => return Some(found),
            '\\' => found.push(match chars.next()? {
                c @ ('"' | '\\' | '/') => c,
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?
                }
                _ => return None,
            }),
            c => found.push(c),
        }
    }
}

/// None when the text is not a receipt that names a folder.
#[must_use]
pub fn receipt(text: &str) -> Option<Receipt> {
    Some(Receipt {
        prefix: string(after(text, "install_prefix")?).filter(|p| !p.is_empty())?,
        modify_path: after(text, "modify_path").is_none_or(|v| !v.starts_with("false")),
    })
}

/// A version of a release: `X.Y.Z`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u64, u64, u64);

impl Version {
    /// None for anything else, a pre-release included.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.').map(|p| {
            p.bytes()
                .all(|b| b.is_ascii_digit())
                .then(|| p.parse().ok())
                .flatten()
        });
        let version = Self(parts.next()??, parts.next()??, parts.next()??);
        parts.next().is_none().then_some(version)
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// The newest release among the tags that `git ls-remote --tags` lists.
#[must_use]
pub fn newest(listing: &str) -> Option<Version> {
    listing
        .lines()
        .filter_map(|line| line.split_once("refs/tags/v"))
        .filter_map(|(_, tag)| Version::parse(tag.trim().trim_end_matches("^{}")))
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_of_a_receipt_is_read_with_its_escapes() {
        let text = r#"{"install_prefix":"C:\\Users\\a \"b\"\u00e9","modify_path":false}"#;
        assert_eq!(
            receipt(text),
            Some(Receipt {
                prefix: "C:\\Users\\a \"b\"é".to_owned(),
                modify_path: false
            })
        );
        assert!(receipt(r#"{"install_prefix": "/home/a/.cargo"}"#).is_some_and(|r| r.modify_path));
        for bad in [
            "",
            "{}",
            r#"{"install_prefix":""}"#,
            r#"{"install_prefix":"a"#,
        ] {
            assert_eq!(receipt(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_newest_release_is_the_highest_version_that_is_not_a_pre_release() {
        let listing = "a\trefs/tags/v0.9.0\nb\trefs/tags/v0.10.0\nc\trefs/tags/v0.10.0^{}\nd\trefs/tags/v1.0.0-rc.1\ne\trefs/tags/other\n";
        assert_eq!(newest(listing), Version::parse("0.10.0"));
        assert_eq!(newest("d\trefs/tags/v1.0.0-rc.1\n"), None);
        for bad in ["1.0", "1.0.0.0", "1.0.x", "1..0", "+1.0.0"] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
    }
}
