use std::fmt;

/// The name of an issue: the prefix of its project and its number in the project, written `PREFIX-N`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Id {
    pub prefix: String,
    pub number: u32,
}

impl Id {
    #[must_use]
    pub fn new(prefix: &str, number: u32) -> Self {
        Self {
            prefix: prefix.to_owned(),
            number,
        }
    }

    /// Reads `PREFIX-N` or `#PREFIX-N`. A bare number (`N`, `#N`) is in the project `bare`, when there is one.
    #[must_use]
    pub fn parse(text: &str, bare: Option<&str>) -> Option<Self> {
        let text = text.trim().trim_start_matches('#');
        let (prefix, digits) = match text.rsplit_once('-') {
            Some((prefix, digits)) => (prefix, digits),
            None => (bare?, text),
        };
        if !is_prefix(prefix) || digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Some(Self::new(prefix, digits.parse().ok()?))
    }

    /// Whether both name the same issue: prefixes that differ in case only are one project.
    #[must_use]
    pub fn same(&self, other: &Id) -> bool {
        self.number == other.number && same_prefix(&self.prefix, &other.prefix)
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(&format!("{}-{}", self.prefix, self.number))
    }
}

/// Whether two prefixes are of one project.
#[must_use]
pub fn same_prefix(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}

/// Whether `text` can be a prefix: letters, digits, `-` and `_`, not starting or ending with `-`.
#[must_use]
pub fn is_prefix(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with('-')
        && !text.ends_with('-')
        && text
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
}

/// The prefix a folder name gives: upper case, `-` and `_` kept, any other sign as `-`.
#[must_use]
pub fn prefix_of_folder(name: &str) -> String {
    let mapped: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' {
                c
            } else {
                '-'
            }
        })
        .flat_map(char::to_uppercase)
        .collect();
    mapped.trim_matches('-').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_a_prefix_and_a_number() {
        assert_eq!(Id::parse("#REPO-3", None), Some(Id::new("REPO", 3)));
        assert_eq!(
            Id::parse("PEBBLE-KNIGHTS-12", None),
            Some(Id::new("PEBBLE-KNIGHTS", 12))
        );
        assert_eq!(Id::parse("#7", Some("GW")), Some(Id::new("GW", 7)));
        for bad in ["7", "REPO-", "-3", "REPO-x", "a b-1", ""] {
            assert_eq!(Id::parse(bad, None), None, "{bad}");
        }
        assert!(Id::new("Gw", 1).same(&Id::new("GW", 1)));
    }

    #[test]
    fn a_folder_name_gives_a_prefix() {
        assert_eq!(prefix_of_folder("pebble-knights"), "PEBBLE-KNIGHTS");
        assert_eq!(prefix_of_folder("my_tool"), "MY_TOOL");
        assert_eq!(prefix_of_folder("web.app "), "WEB-APP");
        assert_eq!(prefix_of_folder("game-2"), "GAME-2");
    }
}
