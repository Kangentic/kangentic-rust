//! What one object file of wasm defines and uses. The format: <https://github.com/WebAssembly/tool-conventions/blob/main/Linking.md>.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

use wasmparser::{
    KnownCustom, Linking, Parser, Payload, RelocationEntry, RelocationType, SymbolFlags,
    SymbolInfo, TypeRef,
};

use crate::PatchError;
use crate::reach::is_entry;

/// A function or a piece of data.
#[derive(Default)]
pub struct Symbol {
    pub name: String,
    pub name_hash: u64,
    pub is_function: bool,
    /// No other object can name it.
    pub is_local: bool,
    pub is_defined: bool,
    /// Of a function, what it takes and answers.
    own_type: Option<u64>,
    /// Its bytes without the places that the linker fills in, and what each of those is.
    contents: u64,
    /// What it names, by place in the same object.
    pub uses: Vec<u32>,
    /// The functions whose place in the table it asks for. The linker puts them there.
    in_table: Vec<u32>,
}

pub struct Object {
    pub symbols: Vec<Symbol>,
}

/// Where something lies in the file, and its symbol.
struct Place {
    range: Range<usize>,
    symbol: usize,
}

struct Use {
    range: Range<usize>,
    kind: RelocationType,
    addend: i64,
    index: u32,
}

/// The parts of the file, as they come.
#[derive(Default)]
struct Parts {
    /// Of each type.
    types: Vec<u64>,
    imported: Vec<String>,
    /// The type of each function that is defined here.
    declared: Vec<u32>,
    bodies: Vec<Range<usize>>,
    segments: Vec<Range<usize>>,
    section: u32,
    /// Number of the section and where its contents begin.
    code: Option<(u32, usize)>,
    data: Option<(u32, usize)>,
    symbols: Vec<Symbol>,
    places: Vec<Place>,
    uses: Vec<Use>,
}

impl Object {
    pub fn read(bytes: &[u8]) -> Result<Self, PatchError> {
        let mut parts = Parts::default();
        for payload in Parser::new(0).parse_all(bytes) {
            let payload = payload?;
            parts.take(&payload)?;
            if payload.as_section().is_some() {
                parts.section += 1;
            }
        }
        Ok(parts.object(bytes))
    }

    /// The name of a function that puts another one into the table, and that one is no entry.
    pub fn puts_one_in_the_table(&self) -> Option<&str> {
        let is_plain = |used: &u32| {
            let used = self.symbols.get(*used as usize);
            used.is_some_and(|used| used.is_defined && !is_entry(used))
        };
        let puts = |symbol: &&Symbol| symbol.is_function && !symbol.is_local && !is_entry(symbol);
        let mut functions = self.symbols.iter().filter(puts);
        let found = functions
            .find(|symbol| !symbol.in_table.is_empty() && symbol.in_table.iter().all(is_plain))?;
        Some(&found.name)
    }

    /// What a symbol is, so that two builds can be compared. Data that no other object can name has no lasting name, so what
    /// uses it counts its contents.
    pub fn identity(&self, symbol: usize) -> u64 {
        let mut hash = DefaultHasher::new();
        // Data can name itself in a circle. So each counts once, and after that by its place in here.
        let mut within = vec![symbol];
        let mut looked_at = 0;
        while let Some(it) = within.get(looked_at).and_then(|at| self.symbols.get(*at)) {
            looked_at += 1;
            (it.own_type, it.contents, it.uses.len()).hash(&mut hash);
            for used in &it.uses {
                let used = *used as usize;
                match self.symbols.get(used) {
                    Some(data) if data.is_local && data.is_defined && !data.is_function => {
                        let place = within.iter().position(|one| *one == used);
                        place.unwrap_or(within.len()).hash(&mut hash);
                        if place.is_none() {
                            within.push(used);
                        }
                    }
                    Some(named) if named.is_local && !named.is_function => 0.hash(&mut hash),
                    Some(named) => named.name_hash.hash(&mut hash),
                    None => 0.hash(&mut hash),
                }
            }
        }
        hash.finish()
    }
}

impl Parts {
    fn take(&mut self, payload: &Payload) -> Result<(), PatchError> {
        match payload {
            Payload::TypeSection(reader) => {
                for group in reader.clone() {
                    let mut hash = DefaultHasher::new();
                    group?.hash(&mut hash);
                    self.types.push(hash.finish());
                }
            }
            Payload::ImportSection(reader) => {
                for import in reader.clone().into_imports() {
                    let import = import?;
                    if matches!(import.ty, TypeRef::Func(_)) {
                        self.imported.push(import.name.to_owned());
                    }
                }
            }
            Payload::FunctionSection(reader) => {
                for declared in reader.clone() {
                    self.declared.push(declared?);
                }
            }
            Payload::CodeSectionStart { range, .. } => {
                self.code = Some((self.section, range.start))
            }
            Payload::CodeSectionEntry(body) => self.bodies.push(body.range()),
            Payload::DataSection(reader) => {
                self.data = Some((self.section, reader.range().start));
                for segment in reader.clone() {
                    let segment = segment?;
                    self.segments
                        .push(segment.range.end - segment.data.len()..segment.range.end);
                }
            }
            Payload::CustomSection(custom) => match custom.as_known() {
                KnownCustom::Linking(linking) => {
                    for part in linking.subsections() {
                        if let Linking::SymbolTable(table) = part? {
                            for symbol in table {
                                self.take_symbol(&symbol?);
                            }
                        }
                    }
                }
                KnownCustom::Reloc(uses) => {
                    let section = uses.section_index();
                    let of = [self.code, self.data]
                        .into_iter()
                        .flatten()
                        .find(|(number, _)| *number == section);
                    if let Some((_, start)) = of {
                        for entry in uses.entries() {
                            self.uses.push(use_of(&entry?, start));
                        }
                    }
                }
                _ => {}
            },
            _ => {}
        }
        Ok(())
    }

    fn take_symbol(&mut self, symbol: &SymbolInfo) {
        let mut taken = Symbol::default();
        let mut range = None;
        match symbol {
            SymbolInfo::Func { flags, index, name } => {
                taken.is_function = true;
                taken.is_local = flags.contains(SymbolFlags::BINDING_LOCAL);
                let imported = self.imported.get(*index as usize);
                // One that is defined elsewhere can have its name only among the imports.
                taken.name = name
                    .map(str::to_owned)
                    .or_else(|| imported.cloned())
                    .unwrap_or_default();
                let own = (*index as usize).checked_sub(self.imported.len());
                range = own.and_then(|own| self.bodies.get(own).cloned());
                let declared = own.and_then(|own| self.declared.get(own));
                taken.own_type =
                    declared.and_then(|declared| self.types.get(*declared as usize).copied());
            }
            SymbolInfo::Data {
                flags,
                name,
                symbol,
            } => {
                taken.name = (*name).to_owned();
                taken.is_local = flags.contains(SymbolFlags::BINDING_LOCAL);
                range = symbol.and_then(|place| {
                    let start =
                        self.segments.get(place.index as usize)?.start + place.offset as usize;
                    Some(start..start + place.size as usize)
                });
            }
            _ => {}
        }
        let mut hash = DefaultHasher::new();
        taken.name.hash(&mut hash);
        taken.name_hash = hash.finish();
        taken.is_defined = range.is_some();
        if let Some(range) = range {
            self.places.push(Place {
                range,
                symbol: self.symbols.len(),
            });
        }
        self.symbols.push(taken);
    }

    /// Gives each place what the linker fills in there.
    fn object(mut self, bytes: &[u8]) -> Object {
        self.places
            .sort_by_key(|place| (place.range.start, place.range.end));
        self.uses.sort_by_key(|one| one.range.start);
        let mut first = 0;
        for place in &self.places {
            while self
                .uses
                .get(first)
                .is_some_and(|one| one.range.start < place.range.start)
            {
                first += 1;
            }
            let own = self.uses[first..]
                .iter()
                .take_while(|one| one.range.end <= place.range.end);
            let mut hash = DefaultHasher::new();
            let mut from = place.range.start;
            let (mut uses, mut in_table) = (Vec::new(), Vec::new());
            for one in own {
                bytes.get(from..one.range.start).hash(&mut hash);
                (one.kind as u8, one.addend).hash(&mut hash);
                from = one.range.end;
                if one.kind == RelocationType::TypeIndexLeb {
                    self.types.get(one.index as usize).hash(&mut hash);
                } else {
                    uses.push(one.index);
                    if one.kind == RelocationType::TableIndexRelSleb {
                        in_table.push(one.index);
                    }
                }
            }
            bytes.get(from..place.range.end).hash(&mut hash);
            if let Some(symbol) = self.symbols.get_mut(place.symbol) {
                symbol.contents = hash.finish();
                symbol.uses = uses;
                symbol.in_table = in_table;
            }
        }
        Object {
            symbols: self.symbols,
        }
    }
}

fn use_of(entry: &RelocationEntry, start: usize) -> Use {
    let range = entry.relocation_range();
    Use {
        range: range.start + start..range.end + start,
        kind: entry.ty,
        addend: entry.addend,
        index: entry.index,
    }
}

#[cfg(test)]
pub mod tests {
    use wasm_encoder::{
        CodeSection, ConstExpr, CustomSection, DataSection, EntityType, Function as Body,
        FunctionSection, ImportSection, LinkingSection, MemoryType, Module, SymbolTable,
        TypeSection,
    };

    use super::*;

    /// A function with one number in it, which calls each of `uses`, or takes its address when it is data. `&` before the name of a
    /// function takes the address of that one.
    pub struct Function<'a> {
        pub name: &'a str,
        pub number: i32,
        pub uses: &'a [&'a str],
    }

    pub struct Data<'a> {
        pub name: &'a str,
        pub is_local: bool,
        pub bytes: &'a [u8],
        /// It begins with the address of each.
        pub uses: &'a [&'a str],
    }

    const CALL: u8 = 0x10;
    const NUMBER: u8 = 0x41;
    const DROP: u8 = 0x1a;

    fn number_of(value: usize) -> u32 {
        u32::try_from(value).unwrap()
    }

    fn leb(mut value: u32, bytes: &mut Vec<u8>) {
        while value >= 0x80 {
            bytes.push((value & 0x7f) as u8 | 0x80);
            value >>= 7;
        }
        bytes.push(value as u8);
    }

    /// An object file as the compiler writes one. What is used and not defined comes from elsewhere.
    pub fn object_of(functions: &[Function], data: &[Data]) -> Vec<u8> {
        let is_data = |name: &str| data.iter().position(|one| one.name == name);
        let own = |name: &str| {
            functions
                .iter()
                .position(|one| one.name == name.trim_start_matches('&'))
        };
        let used = functions
            .iter()
            .flat_map(|one| one.uses)
            .chain(data.iter().flat_map(|one| one.uses));
        let mut imported: Vec<&str> = Vec::new();
        for name in used {
            if is_data(name).is_none() && own(name).is_none() && !imported.contains(name) {
                imported.push(name);
            }
        }
        // Symbols: what is imported, the functions, the data.
        let symbol_of = |name: &str| {
            let place = imported.iter().position(|one| *one == name);
            let place = place.or_else(|| Some(imported.len() + own(name)?));
            number_of(
                place.unwrap_or_else(|| imported.len() + functions.len() + is_data(name).unwrap()),
            )
        };

        let mut types = TypeSection::new();
        types.ty().function([], []);
        let mut imports = ImportSection::new();
        imports.import(
            "env",
            "__linear_memory",
            EntityType::Memory(MemoryType {
                minimum: 0,
                maximum: None,
                memory64: false,
                shared: false,
                page_size_log2: None,
            }),
        );
        for name in &imported {
            imports.import("env", name, EntityType::Function(0));
        }
        let mut declared = FunctionSection::new();
        let mut code = CodeSection::new();
        // Kind, place in the section, symbol.
        let mut in_code: Vec<(RelocationType, usize, u32)> = Vec::new();
        let mut section = Vec::new();
        leb(number_of(functions.len()), &mut section);
        for one in functions {
            declared.function(0);
            let mut bytes = vec![NUMBER];
            bytes.extend([one.number.to_le_bytes()[0] & 0x3f, DROP]);
            let mut places = Vec::new();
            for used in one.uses {
                let kind = match (is_data(used), used.starts_with('&')) {
                    (Some(_), _) => RelocationType::MemoryAddrSleb,
                    (None, true) => RelocationType::TableIndexRelSleb,
                    (None, false) => RelocationType::FunctionIndexLeb,
                };
                let is_call = kind == RelocationType::FunctionIndexLeb;
                bytes.push(if is_call { CALL } else { NUMBER });
                places.push((kind, bytes.len(), symbol_of(used)));
                bytes.extend([0x80, 0x80, 0x80, 0x80, 0]);
                if !is_call {
                    bytes.push(DROP);
                }
            }
            bytes.push(0x0b);
            let mut body = Body::new([]);
            body.raw(bytes.iter().copied());
            code.function(&body);
            // Its size, and that it has no variables.
            leb(number_of(bytes.len() + 1), &mut section);
            section.push(0);
            in_code.extend(
                places
                    .into_iter()
                    .map(|(kind, at, symbol)| (kind, section.len() + at, symbol)),
            );
            section.extend(bytes);
        }
        let mut segments = DataSection::new();
        let mut in_data = Vec::new();
        let mut section = Vec::new();
        leb(number_of(data.len()), &mut section);
        for one in data {
            segments.active(0, &ConstExpr::i32_const(0), one.bytes.iter().copied());
            // Active, at the constant zero.
            section.extend([0, NUMBER, 0, 0x0b]);
            leb(number_of(one.bytes.len()), &mut section);
            for (number, used) in one.uses.iter().enumerate() {
                in_data.push((
                    RelocationType::TableIndexI32,
                    section.len() + number * 4,
                    symbol_of(used),
                ));
            }
            section.extend(one.bytes);
        }

        let mut table = SymbolTable::new();
        for (number, _) in imported.iter().enumerate() {
            table.function(SymbolTable::WASM_SYM_UNDEFINED, number_of(number), None);
        }
        for (number, one) in functions.iter().enumerate() {
            table.function(0, number_of(imported.len() + number), Some(one.name));
        }
        for (number, one) in data.iter().enumerate() {
            let flags = if one.is_local {
                SymbolTable::WASM_SYM_BINDING_LOCAL
            } else {
                0
            };
            let definition = wasm_encoder::DataSymbolDefinition {
                index: number_of(number),
                offset: 0,
                size: number_of(one.bytes.len()),
            };
            table.data(flags, one.name, Some(definition));
        }
        let mut linking = LinkingSection::new();
        linking.symbol_table(&table);

        let mut module = Module::new();
        module
            .section(&types)
            .section(&imports)
            .section(&declared)
            .section(&code);
        if !data.is_empty() {
            module.section(&segments);
        }
        module.section(&linking);
        for (name, number, entries) in [("reloc.CODE", 3, &in_code), ("reloc.DATA", 4, &in_data)] {
            let mut bytes = Vec::new();
            leb(number, &mut bytes);
            leb(number_of(entries.len()), &mut bytes);
            for (kind, at, symbol) in entries {
                bytes.push(*kind as u8);
                leb(number_of(*at), &mut bytes);
                leb(*symbol, &mut bytes);
                if *kind == RelocationType::MemoryAddrSleb {
                    bytes.push(0);
                }
            }
            if !entries.is_empty() {
                module.section(&CustomSection {
                    name: name.into(),
                    data: bytes.into(),
                });
            }
        }
        module.finish()
    }

    #[test]
    fn reads_names_and_who_names_whom() {
        let shows = Function {
            name: "shows",
            number: 1,
            uses: &["a text", "from elsewhere", "helper"],
        };
        let helper = Function {
            name: "helper",
            number: 2,
            uses: &[],
        };
        let text = Data {
            name: "a text",
            is_local: true,
            bytes: b"some text",
            uses: &["helper"],
        };
        let object = Object::read(&object_of(&[shows, helper], &[text])).unwrap();
        let about = object.symbols.iter().map(|symbol| {
            let uses: Vec<&str> = symbol
                .uses
                .iter()
                .map(|used| &*object.symbols[*used as usize].name)
                .collect();
            (
                &*symbol.name,
                symbol.is_function,
                symbol.is_local,
                symbol.is_defined,
                uses,
            )
        });
        assert_eq!(
            about.collect::<Vec<_>>(),
            [
                ("from elsewhere", true, false, false, vec![]),
                (
                    "shows",
                    true,
                    false,
                    true,
                    vec!["a text", "from elsewhere", "helper"]
                ),
                ("helper", true, false, true, vec![]),
                ("a text", false, true, true, vec!["helper"]),
            ]
        );
    }

    /// A row of data in which each names the next one, and the last one the first.
    #[test]
    fn data_counts_however_deep_it_lies() {
        const MANY: usize = 40;
        let names: Vec<String> = (0..MANY).map(|number| format!("data {number}")).collect();
        let identity = |last: u8| {
            let uses: Vec<[&str; 1]> = (0..MANY)
                .map(|number| [&*names[(number + 1) % MANY]])
                .collect();
            let bytes: Vec<[u8; 5]> = (0..MANY)
                .map(|number| [0, 0, 0, 0, if number + 1 == MANY { last } else { 7 }])
                .collect();
            let data: Vec<Data> = (0..MANY)
                .map(|number| Data {
                    name: &names[number],
                    is_local: true,
                    bytes: &bytes[number],
                    uses: &uses[number],
                })
                .collect();
            let shows = Function {
                name: "shows",
                number: 1,
                uses: &["data 0"],
            };
            Object::read(&object_of(&[shows], &data))
                .unwrap()
                .identity(0)
        };
        assert_eq!(identity(1), identity(1));
        assert_ne!(identity(1), identity(2));
    }

    #[test]
    fn a_function_of_another_type_is_another_one() {
        let one = Function {
            name: "one",
            number: 1,
            uses: &[],
        };
        let mut bytes = object_of(&[one], &[]);
        let before = Object::read(&bytes).unwrap().identity(0);
        // The list of types comes first. It has one, of a function that takes and answers nothing.
        assert_eq!(bytes[8..14], [1, 4, 1, 0x60, 0, 0]);
        bytes.splice(8..14, [1, 5, 1, 0x60, 0, 1, 0x7f]);
        assert_ne!(Object::read(&bytes).unwrap().identity(0), before);
    }

    #[test]
    fn what_uses_a_function_stays_the_same_when_that_one_changes() {
        let build = |number, used: &'static str| {
            let caller = Function {
                name: "caller",
                number: 1,
                uses: if used == "one" { &["one"] } else { &["two"] },
            };
            let one = Function {
                name: "one",
                number,
                uses: &[],
            };
            let two = Function {
                name: "two",
                number,
                uses: &[],
            };
            Object::read(&object_of(&[caller, one, two], &[])).unwrap()
        };
        let before = build(1, "one");
        assert_eq!(before.identity(0), build(2, "one").identity(0));
        assert_ne!(before.identity(1), build(2, "one").identity(1));
        assert_ne!(
            before.identity(0),
            build(1, "two").identity(0),
            "it calls another one"
        );
    }
}
