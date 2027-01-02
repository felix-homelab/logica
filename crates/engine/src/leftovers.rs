//! Working files and the end of a program: the ones it removes when it quits, and the ones an
//! earlier run left in the folder of working captures (`docs/architecture.md`, "Quitting").

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use logica_core::lacap::{self, LacapError};
use logica_formats::fs::StdFile;

use crate::engine::Engine;

/// The capture a name in the working folder belongs to, `c12` for `c12.lacap` and for a ring
/// capture's segment `c12.lacap.3`, and whether it is a segment.
fn working_name(name: &str) -> Option<(&str, bool)> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let (id, rest) = name.split_once(".lacap")?;
    // no capture comes to a number longer than that
    let ours = id.strip_prefix('c').is_some_and(|n| digits(n) && n.len() < 16);
    let segment = rest.strip_prefix('.').is_some_and(digits);
    (ours && (rest.is_empty() || segment)).then_some((id, segment))
}

/// The ids whose working files, or a segment of them, are in `dir`.
pub(crate) fn ids(dir: &Path) -> Vec<String> {
    let names = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.file_name());
    names.filter_map(|n| n.to_str().and_then(working_name).map(|(id, _)| id.to_string())).collect()
}

/// A file's length and when it was last written.
fn state(path: &Path) -> Option<(u64, SystemTime)> {
    let m = std::fs::symlink_metadata(path).ok().filter(std::fs::Metadata::is_file)?;
    Some((m.len(), m.modified().ok()?))
}

/// A working file of an earlier run.
#[derive(Clone, Debug)]
pub struct Leftover {
    id: String,
    path: PathBuf,
}

/// A leftover that holds no save, as it was when that was found out.
pub struct Worthless {
    leftover: Leftover,
    seen: (u64, SystemTime),
}

impl Leftover {
    pub fn name(&self) -> String {
        format!("{}.lacap", self.id)
    }

    /// Finds out that nobody can open the file, as no save was ever completed in it; else says why
    /// it stays. Reads a file without a save whole, so it takes as long as that does.
    pub fn check(self) -> Result<Worthless, String> {
        let left = |why: &str| format!("{} stays in the folder of working captures: {why}", self.name());
        let Some(seen) = state(&self.path) else { return Err(left("it is not a file that can be read.")) };
        let file = StdFile::open(&self.path).map_err(|x| left(&format!("it could not be read ({x}).")))?;
        match lacap::read_index(&file) {
            Err(LacapError::NoCompleteSave) => Ok(Worthless { leftover: self, seen }),
            Ok(_) => Err(left("a capture is saved in it. It can be opened like any other file.")),
            Err(x) => Err(left(&format!("it is not certain that nothing is saved in it ({x})."))),
        }
    }
}

impl Engine {
    /// The working files that were in the folder when this engine started. Its own captures never
    /// take their numbers.
    pub fn leftovers(&self) -> Vec<Leftover> {
        let Some(dir) = &self.cfg.data_dir else { return Vec::new() };
        let files = self
            .leftovers
            .iter()
            .map(|id| Leftover { id: id.clone(), path: dir.join(format!("{id}.lacap")) });
        files.filter(|l| l.path.exists()).collect()
    }

    /// Removes a leftover, unless it was written to since it was checked. Only for the one program
    /// that uses the folder. Returns why it stays.
    pub fn remove_leftover(&mut self, found: &Worthless) -> Result<(), String> {
        let Leftover { id, path } = &found.leftover;
        let stays = |why: &str| Err(format!("{id}.lacap stays in the folder of working captures: {why}"));
        if state(path) != Some(found.seen) {
            return stays("it was changed a moment ago.");
        }
        if let Err(x) = std::fs::remove_file(path) {
            return stays(&format!("it could not be removed ({x})."));
        }
        self.leftovers.remove(id);
        Ok(())
    }

    /// The last step of quitting: lets go of the captures still open and removes their working
    /// files. One that [`Engine::keep_captures`] was to keep and did not, or that still runs, keeps
    /// its file. Call it after that, as the program ends.
    pub fn remove_working_files(&mut self) {
        let running = self.running.iter().map(|r| &r.capture);
        let stay: Vec<String> = running.chain(&self.quit_ended).chain(&self.unkept).cloned().collect();
        for id in self.working.iter().filter(|id| !stay.contains(id)).cloned().collect::<Vec<_>>() {
            // the capture first, as it holds the file open
            drop(self.captures.remove(&id));
            crate::cmd::files::remove_working(self, &id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_names_the_engine_gives_are_working_files() {
        for (name, is) in [
            ("c1.lacap", Some(("c1", false))),
            ("c12.lacap.3", Some(("c12", true))),
            ("c1.lacap.", None),
            ("c1.lacap.old", None),
            ("c1.lacap.1.lacap", None),
            ("c.lacap", None),
            ("c1x.lacap", None),
            ("capture.lacap", None),
            ("1.lacap", None),
            ("C1.lacap", None),
            ("c1 (2).lacap", None),
            ("c99999999999999999999.lacap", None),
        ] {
            assert_eq!(working_name(name), is, "{name}");
        }
    }
}
