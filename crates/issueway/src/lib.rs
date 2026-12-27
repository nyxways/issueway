//! `issueway`: the issues of a repository, kept as files on their own branch, `issues`. `issueway-core` reads and checks them; here are git and the commands.

pub mod commands;
mod git;
pub mod github;
pub mod remote;
pub mod store;
pub mod sync;
