//! The reports the server has not taken yet, and the counts of this run. They wait beside the records of the spool.
//!
//! Each file is an envelope as it would have gone out, so nothing of the user is in it either.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use uuid::Uuid;

/// While so many wait, a new one is lost.
const MOST: usize = 30;
const KIND: &str = "envelope";

#[derive(Debug, Clone)]
pub struct Unsent(PathBuf);

impl Unsent {
    /// In the folder of the spool, which goes as a whole when a user turns reports off.
    pub fn beside(spool: &Path) -> Self {
        Self(spool.to_owned())
    }

    fn path(&self, id: Uuid, kind: &str) -> PathBuf {
        self.0.join(format!("{}.{kind}", id.simple()))
    }

    /// Writes over one of the same number. Gives its path.
    pub fn keep(&self, id: Uuid, envelope: &[u8]) -> io::Result<PathBuf> {
        let path = self.path(id, KIND);
        if !path.exists() && self.all().len() >= MOST {
            return Err(io::Error::other("enough reports wait already"));
        }
        fs::create_dir_all(&self.0)?;
        let unfinished = self.path(id, "part");
        fs::write(&unfinished, envelope)?;
        fs::rename(unfinished, &path)?;
        Ok(path)
    }

    pub fn all(&self) -> Vec<PathBuf> {
        let Ok(entries) = fs::read_dir(&self.0) else {
            return Vec::new();
        };
        let paths = entries.filter_map(|entry| Some(entry.ok()?.path()));
        paths
            .filter(|path| path.extension().is_some_and(|kind| kind == KIND))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_no_more_than_so_many_and_one_of_each() {
        let folder = tempfile::tempdir().unwrap();
        let unsent = Unsent::beside(&folder.path().join("crash-records"));
        assert!(unsent.all().is_empty());
        let id = Uuid::new_v4();
        unsent.keep(id, b"1").unwrap();
        unsent.keep(id, b"2").unwrap();
        assert_eq!(fs::read(&unsent.all()[0]).unwrap(), b"2");
        for _ in 1..MOST {
            unsent.keep(Uuid::new_v4(), b"").unwrap();
        }
        assert!(unsent.keep(Uuid::new_v4(), b"").is_err());
        unsent.keep(id, b"3").unwrap();
        assert_eq!(unsent.all().len(), MOST);
    }
}
