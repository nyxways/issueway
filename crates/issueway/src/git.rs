//! Processes of git that are started before what they are asked is known. Starting one takes most of the time it runs, so those a command will need start together.
// WHY: this is a driver; it runs `git`.
#![allow(clippy::disallowed_methods)]

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

/// A run of git that waits for its input, or that has none and runs already.
pub(crate) struct Started {
    child: Option<Child>,
    name: String,
}

impl Started {
    /// # Errors
    /// `git` could not be run.
    pub(crate) fn new(repo: &Path, args: &[&str]) -> Result<Self, String> {
        let child = Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot run git: {e}"))?;
        Ok(Self {
            child: Some(child),
            name: args.first().copied().unwrap_or("").to_owned(),
        })
    }

    /// Gives it its input and waits for what it says.
    ///
    /// # Errors
    /// `git` failed.
    pub(crate) fn finish(mut self, input: &[u8]) -> Result<Vec<u8>, String> {
        let mut child = self.child.take().ok_or("git: it has ended")?;
        let pipe = child.stdin.take();
        // WHY: git can answer while it reads, so writing all of the input before reading any output can stop both sides.
        let (written, out) = std::thread::scope(|scope| {
            let writer = scope.spawn(move || match pipe {
                Some(mut pipe) if !input.is_empty() => pipe.write_all(input),
                _ => Ok(()),
            });
            let out = child.wait_with_output();
            (writer.join(), out)
        });
        let out = out.map_err(|e| format!("git: {e}"))?;
        if out.status.success() {
            written
                .map_err(|_| "git: the thread that writes its input stopped".to_owned())?
                .map_err(|e| format!("git: {e}"))?;
            Ok(out.stdout)
        } else {
            Err(format!(
                "git {}: {}",
                self.name,
                String::from_utf8_lossy(&out.stderr).trim()
            ))
        }
    }

    /// The same as text, without the space around it.
    ///
    /// # Errors
    /// `git` failed.
    pub(crate) fn text(self) -> Result<String, String> {
        Ok(String::from_utf8_lossy(&self.finish(&[])?)
            .trim()
            .to_owned())
    }
}

impl Drop for Started {
    /// WHY: it ends by itself and removes its files when its input ends; one that is killed leaves them.
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            drop(child.stdin.take());
            let _ = child.wait();
        }
    }
}

/// An object as git gives it: its id and its content.
pub(crate) struct Object {
    pub oid: String,
    pub content: Vec<u8>,
}

/// A `git cat-file` that answers one question after the other. Each answer is read before the next question, so neither side waits for the other.
pub(crate) struct Reader {
    child: Child,
    questions: Option<ChildStdin>,
    answers: BufReader<ChildStdout>,
}

impl Reader {
    /// # Errors
    /// `git` could not be run.
    pub(crate) fn new(repo: &Path) -> Result<Self, String> {
        let mut child = Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("cannot run git: {e}"))?;
        let answers = child
            .stdout
            .take()
            .ok_or("git cat-file: it has no output")?;
        Ok(Self {
            questions: child.stdin.take(),
            answers: BufReader::new(answers),
            child,
        })
    }

    /// The object that `name` (an id, a ref, or `ref:path`) is now, or none.
    ///
    /// # Errors
    /// `git` failed.
    pub(crate) fn ask(&mut self, name: &str) -> Result<Option<Object>, String> {
        let failed = |e: std::io::Error| format!("git cat-file: {e}");
        let questions = self
            .questions
            .as_mut()
            .ok_or("git cat-file: it has ended")?;
        questions
            .write_all(format!("{name}\n").as_bytes())
            .and_then(|()| questions.flush())
            .map_err(failed)?;
        let mut header = String::new();
        self.answers.read_line(&mut header).map_err(failed)?;
        let header = header.trim_end();
        if header.is_empty() {
            return Err("git cat-file: it gave no answer".to_owned());
        }
        if header.strip_prefix(name) == Some(" missing") {
            return Ok(None);
        }
        let mut words = header.split(' ');
        let (Some(oid), Some(_), Some(Ok(size)), None) = (
            words.next(),
            words.next(),
            words.next().map(str::parse::<usize>),
            words.next(),
        ) else {
            return Err(format!("git cat-file: \"{header}\""));
        };
        let mut content = vec![0; size + 1];
        self.answers.read_exact(&mut content).map_err(failed)?;
        content.pop();
        Ok(Some(Object {
            oid: oid.to_owned(),
            content,
        }))
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        drop(self.questions.take());
        let _ = self.child.wait();
    }
}
