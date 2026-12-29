//! The list of a build's files with names, which lies beside them, and the check that they are all there.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{SymbolsError, of_file, unreadable};
use crate::number::number_of;
use crate::page::Functions;
use crate::whole::names_functions;

const LIST: &str = "symbols.json";

/// How the list calls the page, which is no program of its own.
pub const PAGE: &str = "page";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Symbols {
    pub version: String,
    /// None when nobody said which one.
    pub commit: Option<String>,
    pub system: String,
    pub files: Vec<Entry>,
}

/// One program and its file with names, by their places in the folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// `kangentic-app`, without an ending.
    pub name: String,
    /// As it is shipped. The server walks a stack with it.
    pub program: String,
    pub names: String,
    pub number: String,
}

impl Symbols {
    pub fn read(folder: &Path) -> Result<Self, SymbolsError> {
        let path = folder.join(LIST);
        let text = fs::read_to_string(&path).map_err(of_file(&path))?;
        serde_json::from_str(&text).map_err(|error| unreadable(&path, error))
    }

    pub fn write(&self, folder: &Path) -> Result<(), SymbolsError> {
        let path = folder.join(LIST);
        let text = serde_json::to_string_pretty(self).map_err(|error| unreadable(&path, error))?;
        fs::write(&path, text + "\n").map_err(of_file(&path))
    }

    /// One that is there already is of an earlier try.
    pub fn put(&mut self, entry: Entry) {
        self.files.retain(|other| other.name != entry.name);
        self.files.push(entry);
        self.files.sort_by(|one, other| one.name.cmp(&other.name));
    }

    /// Where the file with names is that belongs to this number.
    pub fn names_of(&self, folder: &Path, number: &str) -> Option<PathBuf> {
        let entry = self.files.iter().find(|entry| entry.number == number)?;
        Some(folder.join(&entry.names))
    }
}

/// Fails unless each of the needed programs has its names here, of the same build and with functions in them.
pub fn check(folder: &Path, needed: &[String]) -> Result<Symbols, SymbolsError> {
    let list = Symbols::read(folder)?;
    let mut faults = Vec::new();
    if needed.is_empty() {
        faults.push("nobody said which programs have to be here".to_owned());
    }
    if list.commit.is_none() {
        faults.push("the build does not say its commit".to_owned());
    }
    for name in needed {
        if !list.files.iter().any(|entry| entry.name == *name) {
            faults.push(format!("{name} has no file with names"));
        }
    }
    for entry in &list.files {
        faults.extend(faults_of(folder, entry));
    }
    if faults.is_empty() {
        Ok(list)
    } else {
        Err(SymbolsError::NotWhole(faults))
    }
}

fn faults_of(folder: &Path, entry: &Entry) -> Vec<String> {
    let mut faults = Vec::new();
    // The page is both at once.
    let files = BTreeSet::from([&entry.program, &entry.names]);
    for file in files {
        match number_of(&folder.join(file)) {
            Ok(number) if number == entry.number => {}
            Ok(number) => faults.push(format!(
                "{file} is of another build: {number} in place of {}",
                entry.number
            )),
            Err(error) => faults.push(error.to_string()),
        }
    }
    if faults.is_empty() {
        let names = folder.join(&entry.names);
        match has_what_it_is_for(entry, &names) {
            Ok(true) => {}
            Ok(false) => faults.push(format!("{} has no names in it", entry.names)),
            Err(error) => faults.push(error.to_string()),
        }
    }
    faults
}

fn has_what_it_is_for(entry: &Entry, names: &Path) -> Result<bool, SymbolsError> {
    if entry.name != PAGE {
        return names_functions(names);
    }
    let page = fs::read(names).map_err(of_file(names))?;
    let functions = Functions::read(&page).map_err(|error| unreadable(names, error))?;
    Ok(functions.has_names())
}
