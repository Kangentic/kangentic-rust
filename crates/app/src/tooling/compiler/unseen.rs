//! An edit that the crates which use the edited one cannot see.
//!
//! The compiler writes a new description of a crate (its metadata) for every edit, also when only the body of a function changed.
//! Each crate that uses it then counts as changed, which is 13 for `ui-board`. When all that they see of the sources is as before,
//! the earlier description still says the truth. So it is put back, and none of them is compiled.
//!
//! A description also names the ones of the crates it uses. When one of those is new, the earlier one is wrong whatever the sources
//! say, and the compiler then finds "no such crate".

use std::fs::{self, File};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::PathBuf;
use std::time::SystemTime;

use kangentic_page_patch::{Archive, outline};

use super::{Repeat, sources_in};

/// What a crate said of itself before an edit that nobody else sees.
pub struct Unseen {
    /// What was written down of it. It holds again once the description is back.
    note: String,
    metadata: Vec<u8>,
    written: SystemTime,
    /// The crate itself, which has the description in it too.
    library: Vec<u8>,
}

impl Unseen {
    /// `None` when others see the edit, or when nobody wrote down what they saw before it.
    pub fn edit_of(repeat: &Repeat) -> Option<Self> {
        let note = fs::read_to_string(note_of(repeat)).ok()?;
        (note == note_for(repeat)?).then_some(())?;
        let metadata = repeat.output("rmeta");
        Some(Self {
            written: fs::metadata(&metadata).ok()?.modified().ok()?,
            metadata: fs::read(metadata).ok()?,
            library: fs::read(repeat.output("rlib")).ok()?,
            note,
        })
    }

    /// After the compile of the edit.
    pub fn put_back(&self, repeat: &Repeat) -> io::Result<()> {
        let library = repeat.output("rlib");
        let compiled = fs::read(&library)?;
        let mixed = Archive::read(&compiled)
            .and_then(|compiled| compiled.with_metadata_of(&Archive::read(&self.library)?))
            .map_err(io::Error::other)?;
        fs::write(library, mixed)?;
        let metadata = repeat.output("rmeta");
        fs::write(&metadata, &self.metadata)?;
        // The crates that use it know it by its time.
        File::options()
            .write(true)
            .open(&metadata)?
            .set_modified(self.written)?;
        // Never of the sources as they are now: one that was saved a moment ago is not in the description.
        fs::write(note_of(repeat), &self.note)
    }
}

/// Writes down what others see of the crate that was just compiled.
pub fn write_note(repeat: &Repeat) {
    // Without it the next edit compiles all crates that use this one, which is slow and never wrong. An old one that stays
    // is of another edit and is not taken for this one.
    let _ = match note_for(repeat) {
        Some(note) => fs::write(note_of(repeat), note),
        None => fs::remove_file(note_of(repeat)),
    };
}

/// The sources changed while they were compiled, so nobody knows what others see of the crate now.
pub fn forget_note(repeat: &Repeat) {
    // One that stays can hide an edit from the crates that use this one, until the next edit of it.
    let _ = fs::remove_file(note_of(repeat));
}

fn note_of(repeat: &Repeat) -> PathBuf {
    PathBuf::from(format!("{}.seen", repeat.stem.display()))
}

/// What others see of the sources, what the crate uses, and the description that says so.
fn note_for(repeat: &Repeat) -> Option<String> {
    let listed = fs::read_to_string(format!("{}.d", repeat.stem.display())).ok()?;
    let mut seen = DefaultHasher::new();
    repeat.arguments.hash(&mut seen);
    for file in sources_in(&listed) {
        let bytes = fs::read(&file).ok()?;
        let text = std::str::from_utf8(&bytes).ok();
        let is_rust = file.extension().is_some_and(|ending| ending == "rs");
        file.hash(&mut seen);
        match text.filter(|_| is_rust).and_then(outline) {
            Some(outline) => outline.hash(&mut seen),
            None => bytes.hash(&mut seen),
        }
    }
    for library in &repeat.libraries {
        let about = fs::metadata(library).ok()?;
        (library, about.len(), about.modified().ok()?).hash(&mut seen);
    }
    let about = fs::metadata(repeat.output("rmeta")).ok()?;
    let written = about
        .modified()
        .ok()?
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()?;
    Some(format!(
        "{:x} {} {}",
        seen.finish(),
        about.len(),
        written.as_nanos()
    ))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{Compile, one_compile};
    use super::*;

    const BEFORE: &str = "pub fn number() -> u32 { 1 }";

    /// One archive member of a crate, as the compiler writes it.
    fn library(metadata: &str) -> String {
        format!(
            "!<arch>\n{:<48}{:<10}`\n{metadata}",
            "lib.rmeta/",
            metadata.len()
        )
    }

    struct Edited {
        compile: Compile,
        found: bool,
    }

    /// Compiles `BEFORE`, saves `after`, and compiles that when it is an edit that nobody else sees.
    fn save(after: &str) -> Edited {
        let compile = one_compile();
        let repeat = &compile.repeat;
        let source = compile.folder.path().join("my screen.rs");
        let compiled = |metadata: &str| {
            fs::write(repeat.output("rmeta"), metadata).unwrap();
            fs::write(repeat.output("rlib"), library(metadata)).unwrap();
        };
        fs::write(&source, BEFORE).unwrap();
        compiled("says one");
        write_note(repeat);
        fs::write(&source, after).unwrap();
        let unseen = Unseen::edit_of(repeat);
        compiled("says two");
        let found = unseen.is_some();
        if let Some(unseen) = unseen {
            unseen.put_back(repeat).unwrap();
            let about = fs::metadata(repeat.output("rmeta")).unwrap();
            assert_eq!(about.modified().unwrap(), unseen.written);
        }
        Edited { compile, found }
    }

    #[test]
    fn puts_back_what_the_crate_said_before_an_edit_that_nobody_sees() {
        let edited = save("pub fn number() -> u32 { 2 }");
        assert!(edited.found);
        let repeat = &edited.compile.repeat;
        assert_eq!(
            fs::read_to_string(repeat.output("rmeta")).unwrap(),
            "says one"
        );
        assert_eq!(
            fs::read_to_string(repeat.output("rlib")).unwrap(),
            library("says one")
        );
        assert!(Unseen::edit_of(repeat).is_some(), "and the next one");
    }

    /// The next save can come before the description of the last one is back.
    #[test]
    fn a_save_meanwhile_is_not_taken_for_what_was_put_back() {
        let edited = save("pub fn number() -> u32 { 2 }");
        let repeat = &edited.compile.repeat;
        let unseen = Unseen::edit_of(repeat).unwrap();
        let source = edited.compile.folder.path().join("my screen.rs");
        fs::write(source, "pub fn number() -> u64 { 2 }").unwrap();
        unseen.put_back(repeat).unwrap();
        assert!(Unseen::edit_of(repeat).is_none(), "others see that one");
    }

    #[test]
    fn leaves_what_others_see() {
        for after in [
            "pub fn number() -> u64 { 1 }",
            "pub fn number() -> u32 { 1 } pub fn more() {}",
            "pub fn number( {",
        ] {
            let edited = save(after);
            assert!(!edited.found, "{after}");
            assert_eq!(
                fs::read_to_string(edited.compile.repeat.output("rmeta")).unwrap(),
                "says two"
            );
        }
    }

    /// Two saves of a crate in a row: the first compile is not whole, so what it says of itself is new to all that use it.
    #[test]
    fn puts_nothing_back_when_a_crate_it_uses_says_something_new() {
        let Compile { folder, repeat } = one_compile();
        write_note(&repeat);
        assert!(Unseen::edit_of(&repeat).is_some());
        let used = folder.path().join("libother-2.rmeta");
        let written = fs::metadata(&used).unwrap().modified().unwrap();
        fs::write(&used, "says two").unwrap();
        assert!(Unseen::edit_of(&repeat).is_none());
        // The same words at another time are another compile.
        fs::write(&used, "one").unwrap();
        let used = File::options().write(true).open(&used).unwrap();
        used.set_modified(written + std::time::Duration::from_secs(1))
            .unwrap();
        assert!(Unseen::edit_of(&repeat).is_none());
        used.set_modified(written).unwrap();
        assert!(Unseen::edit_of(&repeat).is_some());
    }

    #[test]
    fn knows_nothing_after_a_compile_that_was_not_written_down() {
        let Compile { folder, repeat } = one_compile();
        assert!(Unseen::edit_of(&repeat).is_none());
        write_note(&repeat);
        assert!(Unseen::edit_of(&repeat).is_some());
        fs::write(
            folder.path().join("libscreen-1.rmeta"),
            "of another compile",
        )
        .unwrap();
        assert!(Unseen::edit_of(&repeat).is_none());
    }
}
