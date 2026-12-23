//! The `--json` output.

use crate::issue::Issue;
use std::fmt::Write as _;

/// `text` as a JSON string.
#[must_use]
pub fn string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn strings<T: ToString>(items: &[T]) -> String {
    let items: Vec<String> = items.iter().map(|i| string(&i.to_string())).collect();
    array(&items)
}

fn optional<T: ToString>(value: Option<&T>) -> String {
    value.map_or_else(|| "null".to_owned(), |v| string(&v.to_string()))
}

/// An array of the values, each already JSON.
#[must_use]
pub fn array(values: &[String]) -> String {
    format!("[{}]", values.join(","))
}

/// An object; the values are already JSON.
#[must_use]
pub fn object(fields: &[(&str, String)]) -> String {
    let fields: Vec<String> = fields
        .iter()
        .map(|(k, v)| format!("{}:{v}", string(k)))
        .collect();
    format!("{{{}}}", fields.join(","))
}

/// One issue as an object; `extra` adds keys, each value already JSON.
#[must_use]
pub fn issue(issue: &Issue, extra: &[(&str, String)]) -> String {
    let mut fields = vec![
        ("name", string(&issue.id.to_string())),
        ("project", string(&issue.id.prefix)),
        ("number", issue.id.number.to_string()),
        ("status", string(issue.status.folder())),
        ("title", string(&issue.title)),
        ("priority", issue.priority.to_string()),
        ("kind", string(issue.kind.name())),
        ("area", string(&issue.area)),
        ("parent", optional(issue.parent.as_ref())),
        ("tags", strings(&issue.tags)),
        ("waits_on", strings(&issue.waits_on)),
        ("refs", strings(&issue.refs)),
        ("aliases", strings(&issue.aliases)),
        ("owner", optional(issue.owner.as_ref())),
        ("branch", optional(issue.branch.as_ref())),
    ];
    fields.extend(extra.iter().cloned());
    object(&fields)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_string_is_escaped() {
        assert_eq!(
            super::string("a\"b\\c\nd\u{1}\u{e9}"),
            "\"a\\\"b\\\\c\\nd\\u0001\u{e9}\""
        );
    }
}
