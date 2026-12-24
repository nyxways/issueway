//! The issues of a repository: one `.md` file each at `PREFIX/state/NNNN-slug.md`, and `issues.toml`. This crate is pure: the text of files in, values out, and the
//! reverse. The `issueway` crate reads and writes them with git.

pub mod cache;
pub mod config;
pub mod format;
pub mod github;
mod graph;
mod id;
mod issue;
pub mod json;
pub mod merge;
pub mod report;
pub mod skill;
pub mod update;

pub use graph::{
    Filter, check, children, dependents, impact, is_under, next_number, prerequisites, progress,
    ready, resolve_aliases, select, todos,
};
pub use id::{Id, is_prefix, prefix_of_folder};
pub use issue::{Issue, Kind, Status, is_tag, parse, render, slugify, split_path};
