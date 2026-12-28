//! Which object files a patch needs.
//!
//! A page calls each component through `HotFunction::call_it`, and a patch only swaps those. So whatever leads from
//! there to a changed function has to be in the patch, and all else can stay in the page. The linker leaves what it does not
//! find to `dx`, which takes it from the first build by its name.
//!
//! Each patch replaces the one before it. So it is compared with the first build of the page, never with the last patch.

use std::collections::{BTreeSet, HashSet};
use std::sync::Mutex;

use crate::PatchError;
use crate::files::{Files, side_by_side};
use crate::first_build::{FirstBuild, counts};
use crate::object::{Object, Symbol};

/// What a patch is linked from.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Needed {
    /// Their places among the files, in order.
    pub objects: Vec<usize>,
    /// What the linker has to keep. It throws away what none of them uses.
    pub kept: BTreeSet<String>,
    /// How many functions and named data are not those of the first build.
    pub changed: usize,
}

/// The names that a round has reached, and whether each counts as an entry.
type Names = HashSet<(u64, bool)>;

pub fn needed(files: &Files, first: &FirstBuild) -> Result<Needed, PatchError> {
    let begun = files.each(|object| Climb::begin(object, first));
    let mut climbs = Vec::new();
    let mut names = Names::new();
    let mut changed = 0;
    for one in begun {
        let (climb, reached) = one?;
        changed += climb.changed;
        climbs.push(Mutex::new(climb));
        names.extend(reached);
    }
    while !names.is_empty() {
        let reached = side_by_side(&climbs, |climb| {
            let mut climb = climb
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            climb.go_on(&names)
        });
        names = reached.into_iter().flatten().collect();
    }
    let mut needed = Needed {
        changed,
        ..Needed::default()
    };
    let mut spare = None;
    for (at, climb) in climbs.into_iter().enumerate() {
        let climb = climb
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if climb.is_needed {
            needed.objects.push(at);
        }
        needed.kept.extend(climb.kept);
        if needed.kept.is_empty() && spare.is_none() {
            spare = climb
                .object
                .puts_one_in_the_table()
                .map(|name| (at, name.to_owned()));
        }
    }
    // An edit that was taken back, or one that no entry leads to. The patch has to be there, because it replaces the last one, and
    // `dx` refuses one that puts nothing in the table of functions. The page asks the table only for entries, so any other
    // function will do.
    if needed.kept.is_empty()
        && let Some((object, name)) = spare
    {
        if let Err(place) = needed.objects.binary_search(&object) {
            needed.objects.insert(place, object);
        }
        needed.kept.insert(name);
    }
    Ok(needed)
}

/// Where the page looks for a newer function: <https://docs.rs/subsecond>.
pub fn is_entry(symbol: &Symbol) -> bool {
    symbol.is_function && symbol.name.contains("HotFunction") && symbol.name.contains("call_it")
}

/// The way up inside one object.
struct Climb {
    object: Object,
    /// Who names each symbol. Most objects are never climbed in, so it is made when it is asked for.
    users: Option<Vec<Vec<u32>>>,
    /// Each symbol as itself, and as one that only leads to an entry.
    reached: Vec<[bool; 2]>,
    changed: usize,
    is_needed: bool,
    kept: BTreeSet<String>,
}

impl Climb {
    fn begin(object: Object, first: &FirstBuild) -> (Self, Names) {
        let is_changed = |at: usize, symbol: &Symbol| {
            symbol.is_defined && counts(symbol) && !first.has(&object, at)
        };
        let symbols = object.symbols.iter().enumerate();
        let changed: Vec<usize> = symbols
            .filter(|(at, symbol)| is_changed(*at, symbol))
            .map(|(at, _)| at)
            .collect();
        let mut climb = Self {
            users: None,
            reached: vec![[false; 2]; object.symbols.len()],
            changed: changed.len(),
            is_needed: !changed.is_empty(),
            kept: BTreeSet::new(),
            object,
        };
        let names = climb.climb(Vec::new(), changed);
        (climb, names)
    }

    /// From what other objects have reached.
    fn go_on(&mut self, names: &Names) -> Names {
        let symbols = self.object.symbols.iter().enumerate();
        let named = symbols.filter(|(_, symbol)| !symbol.is_local);
        let from = named
            .flat_map(|(at, symbol)| {
                let as_one = [false, true]
                    .map(|is_entry| (is_entry, names.contains(&(symbol.name_hash, is_entry))));
                let reached = as_one.into_iter().filter(|(_, is_reached)| *is_reached);
                reached.map(move |(is_entry, _)| (at, is_entry))
            })
            .collect();
        self.climb(from, Vec::new())
    }

    /// `from` was reached before, by the name it has everywhere. `found` is new. Answers the names that others may use.
    fn climb(&mut self, from: Vec<(usize, bool)>, found: Vec<usize>) -> Names {
        let mut names = Names::new();
        let mut open = from;
        for at in found {
            self.reach(at, &mut open, &mut names);
        }
        while let Some((at, is_entry)) = open.pop() {
            for user in self.users_of(at) {
                let user = user as usize;
                self.is_needed = true;
                if !is_entry {
                    self.reach(user, &mut open, &mut names);
                    continue;
                }
                // The page finds the new one by its place in the table of functions, and it is there because these name it. The
                // linker finds only a function that others can name. For any other one it has to keep what uses that.
                match self.object.symbols.get(user) {
                    Some(user) if user.is_function && !user.is_local => {
                        self.kept.insert(user.name.clone());
                    }
                    _ => self.reach_as(user, true, &mut open, &mut names),
                }
            }
        }
        names
    }

    fn reach(&mut self, at: usize, open: &mut Vec<(usize, bool)>, names: &mut Names) {
        let is_entry = self.object.symbols.get(at).is_some_and(is_entry);
        self.reach_as(at, is_entry, open, names);
    }

    fn reach_as(
        &mut self,
        at: usize,
        is_entry: bool,
        open: &mut Vec<(usize, bool)>,
        names: &mut Names,
    ) {
        let (Some(reached), Some(symbol)) = (self.reached.get_mut(at), self.object.symbols.get(at))
        else {
            return;
        };
        if std::mem::replace(&mut reached[usize::from(is_entry)], true) {
            return;
        }
        open.push((at, is_entry));
        if !symbol.is_local {
            names.insert((symbol.name_hash, is_entry));
        }
    }

    fn users_of(&mut self, at: usize) -> Vec<u32> {
        let symbols = &self.object.symbols;
        let users = self.users.get_or_insert_with(|| {
            let mut users = vec![Vec::new(); symbols.len()];
            for (user, symbol) in (0..).zip(symbols) {
                for used in &symbol.uses {
                    if let Some(users) = users.get_mut(*used as usize) {
                        users.push(user);
                    }
                }
            }
            users
        });
        users.get(at).cloned().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::archive::tests::archive_of;
    use crate::object::tests::{Data, Function, object_of};

    const ENTRY: &str = "the call_it of a HotFunction";

    /// The objects of a page in one archive, each with its functions and data.
    struct Page(tempfile::TempDir);

    impl Page {
        fn write(&self, objects: &[(&[Function], &[Data])]) -> Files {
            let bytes: Vec<Vec<u8>> = objects
                .iter()
                .map(|(functions, data)| object_of(functions, data))
                .collect();
            let names: Vec<String> = (0..bytes.len())
                .map(|number| format!("{number}.o"))
                .collect();
            let members: Vec<_> = names
                .iter()
                .map(String::as_str)
                .zip(bytes.iter().map(Vec::as_slice))
                .collect();
            let file: PathBuf = self.0.path().join("page.rlib");
            std::fs::write(&file, archive_of(&members)).unwrap();
            Files::read(&[file], |_| true).unwrap()
        }
    }

    fn function<'a>(name: &'a str, number: i32, uses: &'a [&'a str]) -> Function<'a> {
        Function { name, number, uses }
    }

    fn names(kept: &BTreeSet<String>) -> Vec<&str> {
        kept.iter().map(String::as_str).collect()
    }

    #[test]
    fn climbs_from_a_change_to_the_entry_and_no_further() {
        let page = Page(tempfile::tempdir().unwrap());
        let helper = |number| {
            [
                function("helper", number, &[]),
                function("beside it", 1, &[]),
            ]
        };
        let screen = [
            function("screen", 1, &["helper"]),
            function(ENTRY, 1, &["screen"]),
        ];
        let caller = [function("try_call", 1, &[ENTRY])];
        let above = [function("the page", 1, &["try_call"])];
        let other = [function("other", 1, &["beside it"])];
        let first = page.write(&[
            (&helper(1), &[]),
            (&screen, &[]),
            (&caller, &[]),
            (&above, &[]),
            (&other, &[]),
        ]);
        let first = FirstBuild::of(&first).unwrap();
        let after = |number| {
            page.write(&[
                (&helper(number), &[]),
                (&screen, &[]),
                (&caller, &[]),
                (&above, &[]),
                (&other, &[]),
            ])
        };

        assert_eq!(needed(&after(1), &first).unwrap(), Needed::default());
        let found = needed(&after(2), &first).unwrap();
        assert_eq!(
            (found.objects, names(&found.kept), found.changed),
            (vec![0, 1, 2], vec!["try_call"], 1)
        );
    }

    #[test]
    fn a_text_belongs_to_the_function_that_shows_it() {
        let page = Page(tempfile::tempdir().unwrap());
        let write = |text: &str| {
            let text = Data {
                name: "a text",
                is_local: true,
                bytes: text.as_bytes(),
                uses: &[],
            };
            // As a closure is found: by a table that only this object can name.
            let table = Data {
                name: "a table",
                is_local: true,
                bytes: &[0; 4],
                uses: &["shows"],
            };
            page.write(&[
                (
                    &[
                        function("shows", 1, &["a text"]),
                        function("makes", 1, &["a table"]),
                        function(ENTRY, 1, &["makes"]),
                    ],
                    &[text, table],
                ),
                (&[function("try_call", 1, &[ENTRY])], &[]),
                (&[function("other", 1, &[])], &[]),
            ])
        };
        let first = FirstBuild::of(&write("one")).unwrap();
        assert_eq!(needed(&write("one"), &first).unwrap(), Needed::default());
        let found = needed(&write("two"), &first).unwrap();
        assert_eq!(
            (found.objects, names(&found.kept)),
            (vec![0, 1], vec!["try_call"])
        );
        // `shows` by its text, and `makes` by the table, which nobody has counted by itself.
        assert_eq!(found.changed, 1);
    }

    #[test]
    fn an_edit_that_was_taken_back_still_makes_a_patch() {
        let page = Page(tempfile::tempdir().unwrap());
        let write = |number| {
            page.write(&[
                (
                    &[
                        function("helper", number, &[]),
                        function("calls", 1, &["helper"]),
                    ],
                    &[],
                ),
                (
                    &[
                        function(ENTRY, 1, &["helper"]),
                        function("try_call", 1, &["&the call_it of a HotFunction"]),
                    ],
                    &[],
                ),
                (
                    &[function("shown", 1, &[]), function("shows", 1, &["&shown"])],
                    &[],
                ),
            ])
        };
        let first = FirstBuild::of(&write(1)).unwrap();
        let found = needed(&write(1), &first).unwrap();
        assert_eq!(
            (found.objects, names(&found.kept), found.changed),
            (vec![2], vec!["shows"], 0)
        );
        let found = needed(&write(2), &first).unwrap();
        assert_eq!(
            (found.objects, names(&found.kept), found.changed),
            (vec![0, 1], vec!["try_call"], 1)
        );
    }

    /// Only what is no part of any component has changed, such as what runs once at the start.
    #[test]
    fn a_change_that_no_entry_leads_to_still_makes_a_patch() {
        let page = Page(tempfile::tempdir().unwrap());
        let write = |number| {
            page.write(&[
                (&[function("main", number, &[])], &[]),
                (
                    &[function("shown", 1, &[]), function("shows", 1, &["&shown"])],
                    &[],
                ),
            ])
        };
        let first = FirstBuild::of(&write(1)).unwrap();
        let found = needed(&write(2), &first).unwrap();
        assert_eq!(
            (found.objects, names(&found.kept), found.changed),
            (vec![0, 1], vec!["shows"], 1)
        );
        // The object that has changed can be the one with such a function.
        let write = |number| {
            page.write(&[(
                &[
                    function("shown", number, &[]),
                    function("shows", 1, &["&shown"]),
                ],
                &[],
            )])
        };
        let first = FirstBuild::of(&write(1)).unwrap();
        let found = needed(&write(2), &first).unwrap();
        assert_eq!(
            (found.objects, names(&found.kept)),
            (vec![0], vec!["shows"])
        );
    }

    /// The linker finds only a function by its name.
    #[test]
    fn a_table_that_names_an_entry_is_kept_by_what_uses_it() {
        let page = Page(tempfile::tempdir().unwrap());
        for is_local in [true, false] {
            let write = |number| {
                let table = Data {
                    name: "a table",
                    is_local,
                    bytes: &[0; 8],
                    // The way up goes through it too.
                    uses: &[ENTRY, "helper"],
                };
                page.write(&[(
                    &[
                        function("helper", number, &[]),
                        function(ENTRY, 1, &["helper"]),
                        function("uses the table", 1, &["a table"]),
                        function("another call_it of a HotFunction", 1, &["uses the table"]),
                        function("try_call", 1, &["another call_it of a HotFunction"]),
                    ],
                    &[table],
                )])
            };
            let first = FirstBuild::of(&write(1)).unwrap();
            let found = needed(&write(2), &first).unwrap();
            assert_eq!(names(&found.kept), ["try_call", "uses the table"]);
        }
    }

    #[test]
    fn a_circle_ends() {
        let page = Page(tempfile::tempdir().unwrap());
        let write = |number| {
            page.write(&[
                (&[function("one", number, &["two"])], &[]),
                (&[function("two", 1, &["one"])], &[]),
            ])
        };
        let first = FirstBuild::of(&write(1)).unwrap();
        let found = needed(&write(2), &first).unwrap();
        assert_eq!((found.objects, found.kept.len()), (vec![0, 1], 0));
    }

    #[test]
    fn the_note_of_the_first_build_can_be_read_again() {
        let page = Page(tempfile::tempdir().unwrap());
        let write = |number| page.write(&[(&[function("one", number, &[])], &[])]);
        let note = page.0.path().join("note");
        FirstBuild::of(&write(1)).unwrap().write(&note).unwrap();
        let first = FirstBuild::read(&note).unwrap();
        assert_eq!(needed(&write(1), &first).unwrap().changed, 0);
        assert_eq!(needed(&write(2), &first).unwrap().changed, 1);
        std::fs::write(&note, "another kind of note").unwrap();
        assert!(FirstBuild::read(&note).is_err());
    }
}
