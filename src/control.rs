//! Requests to a run from outside it, taken only at a safe point: between
//! two tool calls, when no effect is half done (D-182).
//!
//! A request is a one-word file `control` in the execution's folder, which
//! the sandbox never sees (design rule 9). The run reads it before it asks
//! its agent for the next action. The file is left in place: a run that is
//! killed after reading it and then resumed reads it again, so a request
//! survives a crash without a record of its own.

use std::path::Path;

use anyhow::{Context, Result};

use crate::workspace::ExecDir;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// End the run at the next safe point, as `cancelled` (`norn queue cancel`).
    Cancel,
    /// Stop at the next safe point and stay stopped until `norn unpause`
    /// removes the request (`norn pause`, D-185).
    Pause,
}

impl Request {
    fn word(self) -> &'static str {
        match self {
            Request::Cancel => "cancel",
            Request::Pause => "pause",
        }
    }
}

/// Leave a request for the run of this execution. Written to a temporary
/// file and renamed, so the run never reads half a word.
pub fn ask(dir: &ExecDir, req: Request) -> Result<()> {
    let tmp = dir.root.join("control.tmp");
    std::fs::write(&tmp, req.word()).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, dir.control()).with_context(|| format!("writing {}", dir.control().display()))
}

/// The request waiting for this execution, if any. An unknown word is
/// ignored, as no request (a later version may know more words).
pub fn read(dir: &ExecDir) -> Option<Request> {
    read_at(&dir.control())
}

/// Take back a pause request (`norn unpause`). Only a pause is removed: a
/// cancel asked meanwhile stays. Returns whether there was one.
pub fn unpause(dir: &ExecDir) -> Result<bool> {
    if read(dir) != Some(Request::Pause) {
        return Ok(false);
    }
    std::fs::remove_file(dir.control()).with_context(|| format!("removing {}", dir.control().display()))?;
    Ok(true)
}

fn read_at(path: &Path) -> Option<Request> {
    match std::fs::read_to_string(path).ok()?.trim() {
        "cancel" => Some(Request::Cancel),
        "pause" => Some(Request::Pause),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_read_back_and_an_unknown_word_is_none() {
        let tmp = std::env::temp_dir().join(format!("norn-control-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let dir = ExecDir { root: tmp.clone(), id: "x".into() };
        assert_eq!(read(&dir), None);
        ask(&dir, Request::Cancel).unwrap();
        assert_eq!(read(&dir), Some(Request::Cancel));
        assert!(!unpause(&dir).unwrap(), "a cancel is not taken back by unpause");
        ask(&dir, Request::Pause).unwrap();
        assert_eq!(read(&dir), Some(Request::Pause));
        assert!(unpause(&dir).unwrap());
        assert_eq!(read(&dir), None);
        std::fs::write(dir.control(), "launch\n").unwrap();
        assert_eq!(read(&dir), None);
        std::fs::remove_dir_all(&tmp).unwrap();
    }
}
