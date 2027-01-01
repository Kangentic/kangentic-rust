//! A dump with the user's texts wherever one can stand, built by hand.

use super::*;

const TEXT: &[u8; 8] = b"secret-1";
const MODULE_BASE: u64 = 0x7ff6_0000_0000;
const STACK_BASE: u64 = 0x0000_00c0_0000_0ff0;

/// Puts one after the other and gives where each is.
struct Raw(Vec<u8>);

impl Raw {
    fn add(&mut self, bytes: &[u8]) -> Part {
        let at = self.0.len();
        self.0.extend(bytes);
        Part {
            size: bytes.len(),
            at,
        }
    }

    fn text(&mut self, text: &str) -> u32 {
        let letters: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut bytes = u32::try_from(letters.len()).unwrap().to_le_bytes().to_vec();
        bytes.extend(letters);
        u32::try_from(self.add(&bytes).at).unwrap()
    }
}

fn wide(text: &[u8]) -> Vec<u8> {
    text.iter().flat_map(|byte| [*byte, 0]).collect()
}

/// `padded`: four bytes between the count and the first record, as some writers do.
fn raw(padded: bool) -> Vec<u8> {
    raw_of(padded, AMD64, r"C:\Users\secret-1\app.exe")
}

fn raw_of(padded: bool, processor: u16, program: &str) -> Vec<u8> {
    let mut raw = Raw(vec![0; 32 + 7 * 12]);
    let mut streams = Vec::new();
    let head = |count: u32| {
        let mut list = count.to_le_bytes().to_vec();
        list.resize(if padded { 8 } else { 4 }, 0);
        list
    };

    let mut system = vec![0; 56];
    put(&mut system, 0, &processor.to_le_bytes());
    let about = raw.text("secret-1 host");
    put(&mut system, 24, &about.to_le_bytes());
    streams.push((SYSTEM_INFO, raw.add(&system)));

    let name = raw.text(program);
    let mut numbers = b"RSDS".to_vec();
    numbers.extend([7; 20]);
    numbers.extend(b"C:\\build\\secret-1\\app.pdb\0");
    let numbers = raw.add(&numbers);
    let other = raw.add(b"secret-1");
    let (system_name, user_name) = (raw.text("/usr/lib/libc.so.6"), raw.text("/srv/secret-1.db"));
    let beside_it = raw.text(r"C:\Users\secret-1\secret-1.dll");
    let build_id = raw.add(b"LEpB01234567890123456789");
    let mut module = vec![0; MODULE];
    put(&mut module, 0, &MODULE_BASE.to_le_bytes());
    put(&mut module, 8, &0x10_0000_u32.to_le_bytes());
    put(&mut module, 20, &name.to_le_bytes());
    put(&mut module, 76, &placed(numbers).unwrap());
    put(&mut module, 84, &placed(other).unwrap());
    let mut list = head(4);
    list.extend(&module);
    for (base, name, numbers) in [
        (1_u64, system_name, build_id),
        (2, user_name, Part::default()),
        (3, beside_it, Part::default()),
    ] {
        let mut other = vec![0; MODULE];
        put(&mut other, 0, &(base << 40).to_le_bytes());
        put(&mut other, 8, &4096_u32.to_le_bytes());
        put(&mut other, 20, &name.to_le_bytes());
        put(&mut other, 76, &placed(numbers).unwrap());
        list.extend(other);
    }
    streams.push((MODULE_LIST, raw.add(&list)));

    let mut stack = Vec::new();
    for word in [
        MODULE_BASE + 5,
        u64::from_le_bytes(*TEXT),
        STACK_BASE + 16,
        3,
        MODULE_BASE - 1,
    ] {
        stack.extend(word.to_le_bytes());
    }
    let stack = raw.add(&stack);
    let mut registers = vec![0; 1232];
    let flags = if processor == AMD64 { 0x30 } else { 0 };
    put(&mut registers, flags, &0x10_001f_u32.to_le_bytes());
    for at in [8, 0x78, 0x1a0, 0x300, 1224] {
        put(&mut registers, at, TEXT);
    }
    put(&mut registers, 0xf8, &(MODULE_BASE + 9).to_le_bytes());
    let registers = raw.add(&registers);
    let mut thread = vec![0; THREAD];
    put(&mut thread, 0, &77_u32.to_le_bytes());
    put(&mut thread, 16, TEXT);
    put(&mut thread, 24, &STACK_BASE.to_le_bytes());
    put(&mut thread, 32, &placed(stack).unwrap());
    put(&mut thread, 40, &placed(registers).unwrap());
    let mut list = head(1);
    list.extend(thread);
    streams.push((THREAD_LIST, raw.add(&list)));

    let mut exception = vec![0; EXCEPTION_SIZE];
    put(&mut exception, 0, &77_u32.to_le_bytes());
    put(&mut exception, 8, &0xC000_0005_u32.to_le_bytes());
    put(&mut exception, 24, &(MODULE_BASE + 9).to_le_bytes());
    put(&mut exception, 40, &1_u64.to_le_bytes());
    put(&mut exception, 48, TEXT);
    put(&mut exception, 160, &placed(registers).unwrap());
    streams.push((EXCEPTION, raw.add(&exception)));

    // The environment and the command line of Linux, and a comment.
    for kind in [0x4767_0007, 0x4767_0006, 10] {
        let part = raw.add(b"HOME=/home/secret-1");
        streams.push((kind, part));
    }
    let mut bytes = raw.0;
    put(&mut bytes, 0, SIGNATURE);
    put(
        &mut bytes,
        8,
        &u32::try_from(streams.len()).unwrap().to_le_bytes(),
    );
    put(&mut bytes, 12, &32_u32.to_le_bytes());
    put(&mut bytes, 20, &1_700_000_000_u32.to_le_bytes());
    for (index, (kind, part)) in streams.into_iter().enumerate() {
        put(&mut bytes, 32 + index * 12, &kind.to_le_bytes());
        put(&mut bytes, 36 + index * 12, &placed(part).unwrap());
    }
    bytes
}

fn has(bytes: &[u8], text: &[u8]) -> bool {
    bytes.windows(text.len()).any(|window| window == text)
}

#[test]
fn nothing_of_the_user_comes_through() {
    for padded in [false, true] {
        let raw = raw(padded);
        assert!(has(&raw, TEXT) && has(&raw, &wide(TEXT)));
        let clean = without_user_data(&raw, "0.74.0").unwrap();
        for text in [&b"secret"[..], b"Users", b"build", b"HOME"] {
            assert!(!has(&clean, text) && !has(&clean, &wide(text)), "{text:?}");
        }
        for name in [&b"app/program/app.exe"[..], b"libc.so.6", b"unnamed"] {
            assert!(has(&clean, &wide(name)), "{name:?}");
        }
        assert!(has(&clean, b"app.pdb\0"));
    }
}

#[test]
fn what_a_stack_is_walked_by_stays() {
    let clean = without_user_data(&raw(false), "0.74.0").unwrap();
    let clean = super::Raw(&clean);
    let find = |kind| {
        let count = clean.u32(8, "").unwrap() as usize;
        let mut entries = (0..count).map(|index| HEADER + index * DIRECTORY_ENTRY);
        let entry = entries
            .find(|entry| clean.u32(*entry, "").unwrap() == kind)
            .unwrap();
        clean.part(entry + 4, "").unwrap()
    };
    let thread = clean.records(find(THREAD_LIST), THREAD, 1, "").unwrap()[0];
    assert_eq!(clean.u32(thread, "").unwrap(), 77);
    assert_eq!(clean.u64(thread + 16, "").unwrap(), 0);
    let stack = clean.part(thread + 32, "").unwrap();
    let words: Vec<u64> = (0..5)
        .map(|at| clean.u64(stack.at + at * 8, "").unwrap())
        .collect();
    assert_eq!(
        words,
        [MODULE_BASE + 5, SCRUBBED, STACK_BASE + 16, 3, SCRUBBED]
    );
    let registers = clean.part(thread + 40, "").unwrap();
    assert_eq!(registers.size, 1232);
    assert_eq!(
        clean.u32(registers.at + 0x30, "").unwrap(),
        0x10_001f,
        "says which registers are there"
    );
    assert_eq!(clean.u64(registers.at + 0x78, "").unwrap(), SCRUBBED);
    assert_eq!(clean.u64(registers.at + 0xf8, "").unwrap(), MODULE_BASE + 9);
    let exception = find(EXCEPTION).at;
    assert_eq!(clean.u32(exception + 8, "").unwrap(), 0xC000_0005);
    assert_eq!(clean.u64(exception + 24, "").unwrap(), MODULE_BASE + 9);
    let told = [40, 48].map(|at| clean.u64(exception + at, "").unwrap());
    assert_eq!(
        told,
        [1, SCRUBBED],
        "it was a write, and the address is gone"
    );
    assert_eq!(clean.u32(20, "").unwrap(), 1_700_000_000);
}

#[test]
fn another_processor_keeps_its_flags_elsewhere() {
    const PROGRAM: &str = "/home/secret-1/app";
    for processor in [ARM64, ARM64_OLD] {
        let clean = without_user_data(&raw_of(true, processor, PROGRAM), "1").unwrap();
        assert!(!has(&clean, b"secret") && !has(&clean, &wide(b"secret")));
        assert!(has(&clean, &wide(b"app/program/app")));
        assert!(has(&clean, &0x10_001f_u32.to_le_bytes()));
    }
    let of_nobody = raw_of(false, 5, PROGRAM);
    assert_eq!(
        without_user_data(&of_nobody, "1"),
        Err(DumpError::Processor)
    );
}

/// With no folder to compare with, a file beside it is not taken for the app's own.
#[test]
fn a_program_without_a_folder_is_named_and_the_rest_goes_by_its_number() {
    let clean = without_user_data(&raw_of(false, AMD64, "app"), "1").unwrap();
    assert!(!has(&clean, b"secret") && !has(&clean, &wide(b"secret")));
    assert!(has(&clean, &wide(b"app/program/app")) && has(&clean, &wide(b"libc.so.6")));
    assert!(!has(&clean, &wide(b"app/program/libc")));
}

#[test]
fn a_dump_that_misses_a_part_or_has_too_much_says_so() {
    let changed = |at: usize, value: u32| {
        let mut raw = raw(false);
        put(&mut raw, at, &value.to_le_bytes());
        without_user_data(&raw, "1")
    };
    // The kind of the first three parts, and the count of all.
    for (at, what) in [(32, "system"), (44, "modules"), (56, "threads")] {
        assert_eq!(changed(at, 0), Err(DumpError::Missing(what)));
    }
    assert_eq!(changed(8, 513), Err(DumpError::TooMany("streams")));
    let whole = raw(false);
    let modules = super::Raw(&whole).part(48, "").unwrap().at;
    assert_eq!(
        changed(modules, 4097),
        Err(DumpError::TooMany("the modules"))
    );
}

#[test]
fn a_dump_cut_anywhere_is_refused_and_never_panics() {
    let raw = raw(false);
    assert_eq!(without_user_data(b"PK", "1"), Err(DumpError::NoDump));
    let whole = without_user_data(&raw, "1").unwrap();
    for end in 0..raw.len() {
        // The last bytes are of a part that is not taken.
        if let Ok(clean) = without_user_data(&raw[..end], "1") {
            assert_eq!(clean, whole);
        }
    }
    for at in 0..raw.len() {
        let mut broken = raw.clone();
        broken[at] ^= 0xff;
        // Any answer, as long as there is one.
        let _ = without_user_data(&broken, "1");
    }
}
