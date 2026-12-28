//! The object files of a page, alone and in archives, read side by side.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use crate::PatchError;
use crate::archive::Archive;
use crate::object::Object;

const AT_ONCE: usize = 8;
/// How the compiler ends the name of an object file.
const OBJECT: &str = ".o";

pub struct Files {
    /// Path and contents.
    read: Vec<(PathBuf, Vec<u8>)>,
    objects: Vec<OneObject>,
}

struct OneObject {
    name: String,
    file: usize,
    start: usize,
    end: usize,
}

impl Files {
    /// Of an archive only the objects count whose name `is_wanted`.
    pub fn read(paths: &[PathBuf], is_wanted: fn(&str) -> bool) -> Result<Self, PatchError> {
        let read = side_by_side(paths, |path| {
            let bytes = fs::read(path).map_err(|source| PatchError::Read {
                file: path.clone(),
                source,
            })?;
            Ok((path.clone(), bytes))
        });
        let read = read.into_iter().collect::<Result<Vec<_>, PatchError>>()?;
        let mut objects = Vec::new();
        for (file, (path, bytes)) in read.iter().enumerate() {
            if is_object(path) {
                objects.push(OneObject {
                    name: path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    file,
                    start: 0,
                    end: bytes.len(),
                });
                continue;
            }
            let archive = Archive::read(bytes)?;
            for member in &archive.members {
                if member.name.ends_with(OBJECT) && is_wanted(&member.name) {
                    let data = archive.data(member);
                    let start = data.as_ptr().addr() - bytes.as_ptr().addr();
                    objects.push(OneObject {
                        name: member.name.clone().into_owned(),
                        file,
                        start,
                        end: start + data.len(),
                    });
                }
            }
        }
        Ok(Self { read, objects })
    }

    pub fn len(&self) -> usize {
        self.objects.len()
    }

    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    pub fn name(&self, object: usize) -> &str {
        self.objects.get(object).map_or("", |object| &object.name)
    }

    pub fn bytes(&self, object: usize) -> &[u8] {
        let Some(object) = self.objects.get(object) else {
            return &[];
        };
        self.read
            .get(object.file)
            .map_or(&[], |(_, bytes)| &bytes[object.start..object.end])
    }

    /// The path of one that is a file of its own.
    pub fn path(&self, object: usize) -> Option<&Path> {
        let (path, _) = self.read.get(self.objects.get(object)?.file)?;
        is_object(path).then_some(path)
    }

    /// Reads each object and asks it.
    pub fn each<T: Send>(&self, ask: impl Fn(Object) -> T + Sync) -> Vec<Result<T, PatchError>> {
        let places: Vec<usize> = (0..self.objects.len()).collect();
        side_by_side(&places, |at| Object::read(self.bytes(*at)).map(&ask))
    }
}

fn is_object(path: &Path) -> bool {
    path.extension().is_some_and(|ending| ending == "o")
}

/// The answers in the order of the questions.
pub fn side_by_side<Q: Sync, A: Send>(questions: &[Q], answer: impl Fn(&Q) -> A + Sync) -> Vec<A> {
    let next = AtomicUsize::new(0);
    let mut answers: Vec<(usize, A)> = thread::scope(|threads| {
        let workers: Vec<_> = (0..AT_ONCE.min(questions.len()))
            .map(|_| {
                threads.spawn(|| {
                    let mut own = Vec::new();
                    loop {
                        let at = next.fetch_add(1, Ordering::Relaxed);
                        let Some(question) = questions.get(at) else {
                            return own;
                        };
                        own.push((at, answer(question)));
                    }
                })
            })
            .collect();
        let ended = workers.into_iter().map(|worker| match worker.join() {
            Ok(own) => own,
            Err(panic) => std::panic::resume_unwind(panic),
        });
        ended.flatten().collect()
    });
    answers.sort_by_key(|(at, _)| *at);
    answers.into_iter().map(|(_, answer)| answer).collect()
}
