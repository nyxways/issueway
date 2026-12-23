//! The agent skill: the folders each agent reads it from, and whether an installed file is still the one that was written.

/// The agents the skill can be installed for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agent {
    Claude,
    Codex,
    Gemini,
    Cursor,
    Copilot,
    OpenCode,
    Pi,
    Omp,
}

pub const AGENTS: &[Agent] = &[
    Agent::Claude,
    Agent::Codex,
    Agent::Gemini,
    Agent::Cursor,
    Agent::Copilot,
    Agent::OpenCode,
    Agent::Pi,
    Agent::Omp,
];

/// The repository, or the home folder of the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Project,
    /// `claude_moved`: Claude Code's folder is set to another place than `~/.claude`, which other agents do not follow.
    User {
        claude_moved: bool,
    },
}

/// A folder that agents read skills from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Folder {
    Claude,
    Shared,
}

pub const FOLDERS: &[Folder] = &[Folder::Claude, Folder::Shared];

impl Folder {
    /// Where the skill file is, from the top of the repository or from the home folder.
    #[must_use]
    pub fn file(self) -> &'static str {
        match self {
            Self::Claude => ".claude/skills/issueway/SKILL.md",
            Self::Shared => ".agents/skills/issueway/SKILL.md",
        }
    }
}

impl Agent {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Gemini => "gemini",
            Self::Cursor => "cursor",
            Self::Copilot => "copilot",
            Self::OpenCode => "opencode",
            Self::Pi => "pi",
            Self::Omp => "omp",
        }
    }

    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        AGENTS.iter().copied().find(|a| a.name() == name)
    }

    #[must_use]
    pub fn reads(self, folder: Folder, scope: Scope) -> bool {
        let claude = folder == Folder::Claude;
        match (self, scope) {
            (Self::Claude, _) => claude,
            (Self::Codex | Self::Gemini | Self::Cursor | Self::Pi, _)
            | (Self::Copilot | Self::Omp, Scope::User { .. })
            | (Self::OpenCode, Scope::User { claude_moved: true }) => !claude,
            (Self::Copilot | Self::OpenCode | Self::Omp, _) => true,
        }
    }

    /// The folders, in the repository or in the home folder, that show the agent is used there.
    #[must_use]
    pub fn signs(self, scope: Scope) -> &'static [&'static str] {
        let project = scope == Scope::Project;
        match self {
            Self::Claude => &[".claude"],
            Self::Codex if project => &[".agents"],
            Self::Codex => &[".codex", ".agents"],
            Self::Gemini => &[".gemini"],
            Self::Cursor => &[".cursor"],
            Self::Copilot if project => &[".github/skills"],
            Self::Copilot => &[".copilot"],
            Self::OpenCode if project => &[".opencode"],
            Self::OpenCode => &[".config/opencode"],
            Self::Pi => &[".pi"],
            Self::Omp => &[".omp"],
        }
    }
}

/// The fewest folders so that each of `agents` reads one of them.
#[must_use]
pub fn folders(agents: &[Agent], scope: Scope) -> Vec<Folder> {
    let mut found: Vec<Folder> = Vec::new();
    // WHY: an agent that reads one folder only decides first; the others then use what is there.
    let one = |a: &&Agent| FOLDERS.iter().filter(|f| a.reads(**f, scope)).count() == 1;
    let (fixed, free): (Vec<&Agent>, Vec<&Agent>) = agents.iter().partition(one);
    for agent in fixed.into_iter().chain(free) {
        if !found.iter().any(|f| agent.reads(*f, scope))
            && let Some(folder) = FOLDERS.iter().rev().find(|f| agent.reads(**f, scope))
        {
            found.push(*folder);
        }
    }
    found.sort_by_key(|f| FOLDERS.iter().position(|other| other == f));
    found
}

/// How an installed file differs from the one this version writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Current,
    /// Written by this or an older version and not changed since.
    Outdated,
    /// Written by a newer version and not changed since.
    Newer,
    /// Changed by hand, or not written by this tool.
    Edited,
}

const MARK: &str = "<!-- installed by issueway ";
const SUM: &str = ", checksum ";

// FNV-1a: it finds edits, it does not guard against anyone.
fn checksum(text: &str) -> String {
    let sum = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |sum, byte| {
        (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{sum:016x}")
}

/// The file that is written: the skill and a last line that says which version wrote it and what it wrote.
#[must_use]
pub fn stamp(skill: &str, version: &str) -> String {
    format!("{skill}{MARK}{version}{SUM}{} -->\n", checksum(skill))
}

fn numbers(version: &str) -> Vec<u64> {
    version
        .split(['-', '+'])
        .next()
        .unwrap_or_default()
        .split('.')
        .map(|n| n.parse().unwrap_or(0))
        .collect()
}

#[must_use]
pub fn state(installed: &str, skill: &str, version: &str) -> State {
    // WHY: git may check a committed file out with CRLF.
    let installed = installed.replace("\r\n", "\n");
    if installed == stamp(skill, version) {
        return State::Current;
    }
    let Some((body, mark)) = installed.rsplit_once(MARK) else {
        return State::Edited;
    };
    let Some((by, sum)) = mark.strip_suffix(" -->\n").and_then(|m| m.split_once(SUM)) else {
        return State::Edited;
    };
    if sum != checksum(body) {
        State::Edited
    } else if numbers(by) > numbers(version) {
        State::Newer
    } else {
        State::Outdated
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_folder_is_written_once_and_only_when_an_agent_needs_it() {
        use Agent::{Claude, Codex, Copilot, Cursor, Gemini, Omp, OpenCode, Pi};
        let project = |agents: &[Agent]| folders(agents, Scope::Project);
        assert_eq!(project(&[Claude]), [Folder::Claude]);
        assert_eq!(project(&[Codex, Gemini, Cursor]), [Folder::Shared]);
        assert_eq!(project(&[Copilot, OpenCode]), [Folder::Shared]);
        assert_eq!(project(&[Copilot, Claude, OpenCode]), [Folder::Claude]);
        assert_eq!(project(&[Pi, Omp]), [Folder::Shared]);
        assert_eq!(project(&[Omp, Claude]), [Folder::Claude]);
        assert_eq!(project(AGENTS), [Folder::Claude, Folder::Shared]);
        assert!(project(&[]).is_empty());

        let user = |agents: &[Agent], claude_moved| folders(agents, Scope::User { claude_moved });
        let both = [Folder::Claude, Folder::Shared];
        assert_eq!(user(&[Claude, Copilot], false), both);
        assert_eq!(user(&[Claude, Omp], false), both);
        assert_eq!(user(&[Claude, OpenCode], false), [Folder::Claude]);
        assert_eq!(user(&[Claude, OpenCode], true), both);
    }

    #[test]
    fn an_installed_file_is_current_old_new_or_edited() {
        let old = stamp("a\n", "0.1.0");
        assert_eq!(state(&old, "a\n", "0.1.0"), State::Current);
        assert_eq!(
            state(&old.replace('\n', "\r\n"), "a\n", "0.1.0"),
            State::Current
        );
        assert_eq!(state(&old, "b\n", "0.1.0"), State::Outdated);
        assert_eq!(state(&old, "b\n", "0.10.0"), State::Outdated);
        assert_eq!(state(&stamp("a\n", "0.2.0"), "b\n", "0.1.0"), State::Newer);
        for edited in [
            old.replacen('a', "c", 1),
            format!("{old}more\n"),
            "a\n".to_owned(),
        ] {
            assert_eq!(state(&edited, "a\n", "0.1.0"), State::Edited, "{edited}");
        }
    }
}
