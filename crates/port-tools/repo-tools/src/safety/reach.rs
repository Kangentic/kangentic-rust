//! Which tests can reach a process, or every network address.

use std::collections::HashMap;
use std::fmt;

use indexmap::IndexSet;

use super::crates::{RustCrate, RustFile};
use super::functions::{Function, Used, functions_of};
use crate::at_once::at_once;

/// A test that has to change.
#[derive(Debug, PartialEq, Eq)]
pub struct Unsafe {
    pub file: String,
    pub line: usize,
    pub test: String,
    pub does: &'static str,
    /// The name through which it gets there.
    pub via: String,
}

impl fmt::Display for Unsafe {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            file,
            line,
            test,
            does,
            via,
        } = self;
        write!(to, "{file}:{line}: {test} can {does}, through {via}")
    }
}

/// What does it: every method of these types, and these free functions.
#[derive(Clone, Default)]
struct Names<'code> {
    types: IndexSet<&'code str>,
    functions: IndexSet<&'code str>,
}

/// The first of the names that a piece of code uses.
fn first<'code>(names: &IndexSet<&'code str>, used: &IndexSet<String>) -> Option<&'code str> {
    let places = used
        .iter()
        .filter_map(|word| names.get_index_of(word.as_str()));
    names.get_index(places.min()?).copied()
}

impl<'code> Names<'code> {
    fn via(&self, used: &Used) -> Option<&'code str> {
        first(&self.types, &used.words).or_else(|| first(&self.functions, &used.called))
    }

    /// Takes in every free function that uses one of the names, until there is none left.
    fn follow(&mut self, functions: &[&'code Function<'_>]) {
        loop {
            let size = self.functions.len();
            for function in functions {
                if function.owner.is_none() && self.via(&function.used).is_some() {
                    self.functions.insert(&function.name);
                }
            }
            if self.functions.len() == size {
                return;
            }
        }
    }
}

struct Reach<'code> {
    crates: &'code [RustCrate],
    places: HashMap<&'code str, usize>,
    functions: &'code [Vec<Function<'code>>],
    /// What the crates above can reach through each crate, as far as it was asked for.
    known: HashMap<usize, Names<'code>>,
}

impl<'code> Reach<'code> {
    /// The functions of a crate that a test can call.
    fn own(&self, place: usize) -> Vec<&'code Function<'code>> {
        let all = self.functions[place].iter();
        all.filter(|function| !function.is_test && function.name != "main")
            .collect()
    }

    /// What starts or ends a process in a crate and below it.
    fn processes(&mut self, place: usize, in_tests: bool) -> Names<'code> {
        if let Some(names) = self.known.get(&place).filter(|_| !in_tests) {
            return names.clone();
        }
        if !in_tests {
            self.known.insert(place, Names::default());
        }
        let mut names = Names::default();
        for dependency in &self.crates[place].depends_on {
            if dependency.is_only_in_tests && !in_tests {
                continue;
            }
            if let Some(other) = self.places.get(dependency.name.as_str()).copied() {
                let theirs = self.processes(other, false);
                names.types.extend(theirs.types);
                names.functions.extend(theirs.functions);
            }
        }
        let own = self.own(place);
        for function in own.iter().filter(|function| function.is_direct) {
            match &function.owner {
                Some(owner) => names.types.insert(owner),
                None => names.functions.insert(&function.name),
            };
        }
        names.follow(&own);
        if !in_tests {
            self.known.insert(place, names.clone());
        }
        names
    }

    /// What listens on every address. It is followed through the free functions of one crate only: a real server may
    /// listen everywhere when it is asked to.
    fn listeners(&self, place: usize) -> Names<'code> {
        let mut own = self.own(place);
        own.retain(|function| function.owner.is_none());
        let mut names = Names::default();
        let listening = own.iter().filter(|function| function.listens);
        names
            .functions
            .extend(listening.map(|function| function.name.as_str()));
        names.follow(&own);
        names
    }
}

/// The functions of these files, each with the place of its crate.
fn functions_in<'code>(
    files: &'code [(usize, &'code RustFile)],
) -> Vec<(usize, Vec<Function<'code>>)> {
    files
        .iter()
        .map(|(place, file)| (*place, functions_of(file)))
        .collect()
}

/// The tests that run on this computer and must not.
pub fn unsafe_tests(crates: &[RustCrate]) -> Vec<Unsafe> {
    let files: Vec<(usize, &RustFile)> = crates
        .iter()
        .enumerate()
        .flat_map(|(place, one)| one.files.iter().map(move |file| (place, file)))
        .collect();
    let mut functions: Vec<Vec<Function<'_>>> = crates.iter().map(|_| Vec::new()).collect();
    for (place, of_file) in at_once(&files, functions_in).into_iter().flatten() {
        functions[place].extend(of_file);
    }
    let places = crates.iter().enumerate().rev();
    let mut reach = Reach {
        crates,
        places: places
            .map(|(place, one)| (one.name.as_str(), place))
            .collect(),
        functions: &functions,
        known: HashMap::new(),
    };
    let mut found = Vec::new();
    for (place, own) in functions.iter().enumerate() {
        let tests = own.iter();
        let tests = tests.filter(|one| one.is_test && !one.is_ignored && !one.says_why);
        let tests: Vec<&Function<'_>> = tests.collect();
        let mut report = |does, is_direct: fn(&Function<'_>) -> bool, names: &Names<'_>| {
            for test in &tests {
                let through = names.via(&test.used);
                if let Some(via) = is_direct(test).then_some("its own code").or(through) {
                    found.push(Unsafe {
                        file: test.file.to_owned(),
                        line: test.line,
                        test: test.name.clone(),
                        does,
                        via: via.to_owned(),
                    });
                }
            }
        };
        let processes = reach.processes(place, true);
        report("start or end a process", |test| test.is_direct, &processes);
        report(
            "listen on every network address, which opens a firewall prompt",
            |test| test.listens,
            &reach.listeners(place),
        );
    }
    found
}
