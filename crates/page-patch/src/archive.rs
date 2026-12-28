//! The archive that holds a compiled crate, an `.rlib`, and the one of `dx` with all of them. Rust writes it for wasm as GNU's `ar`
//! does, and `dx` as that of BSD.

use std::borrow::Cow;
use std::ops::Range;

use crate::PatchError;

const MAGIC: &[u8] = b"!<arch>\n";
/// Name, date, owner, group, mode, size and an end mark, in text.
const HEADER: usize = 60;
const SIZE: Range<usize> = 48..58;

/// Before the length of a long name in the archive of BSD. The name comes first in the data.
const NAME_IN_DATA: &str = "#1/";

/// What a crate says of itself to the crates that use it.
const METADATA: &str = "lib.rmeta";

pub struct Member<'a> {
    pub name: Cow<'a, str>,
    header_at: usize,
    data: Range<usize>,
}

pub struct Archive<'a> {
    bytes: &'a [u8],
    pub members: Vec<Member<'a>>,
}

impl<'a> Archive<'a> {
    pub fn read(bytes: &'a [u8]) -> Result<Self, PatchError> {
        let broken = PatchError::Archive;
        if !bytes.starts_with(MAGIC) {
            return Err(broken);
        }
        let mut members: Vec<Member> = Vec::new();
        let mut long_names: &[u8] = &[];
        let mut at = MAGIC.len();
        while at + HEADER <= bytes.len() {
            let header = &bytes[at..at + HEADER];
            let size: usize = text(&header[SIZE])
                .trim()
                .parse()
                .map_err(|_| PatchError::Archive)?;
            let mut data = at + HEADER..at + HEADER + size;
            let contents = bytes.get(data.clone()).ok_or(PatchError::Archive)?;
            let short = text(&header[..16]);
            let short = short.trim_end();
            // Each begins at an even place.
            let next = data.end + data.end % 2;
            let in_data = short
                .strip_prefix(NAME_IN_DATA)
                .and_then(|length| length.parse::<usize>().ok());
            let name = match short.strip_prefix('/').map(str::parse::<usize>) {
                _ if in_data.is_some() => {
                    let name = contents
                        .get(..in_data.unwrap_or_default())
                        .ok_or(PatchError::Archive)?;
                    data.start += name.len();
                    Cow::Owned(text(name).trim_end_matches('\0').to_owned())
                }
                Some(Ok(place)) => {
                    let rest = long_names.get(place..).ok_or(PatchError::Archive)?;
                    let end = rest
                        .iter()
                        .position(|byte| *byte == b'\n')
                        .unwrap_or(rest.len());
                    Cow::Owned(text(&rest[..end]).trim_end_matches('/').to_owned())
                }
                // `/` is the list of symbols, and `//` that of the long names.
                Some(Err(_)) => Cow::Owned(short.to_owned()),
                None => Cow::Owned(short.trim_end_matches('/').to_owned()),
            };
            if name == "//" {
                long_names = contents;
            }
            members.push(Member {
                name,
                header_at: at,
                data,
            });
            at = next;
        }
        Ok(Self { bytes, members })
    }

    pub fn data(&self, member: &Member) -> &'a [u8] {
        &self.bytes[member.data.clone()]
    }

    fn end_of(&self, member: &Member) -> usize {
        (member.data.end + member.data.end % 2).min(self.bytes.len())
    }

    fn metadata(&self) -> Option<&Member<'a>> {
        self.members.iter().find(|member| member.name == METADATA)
    }

    /// This archive with what the crate said of itself in `earlier`. The list of symbols names places in the file, so those behind it move.
    pub fn with_metadata_of(&self, earlier: &Self) -> Result<Vec<u8>, PatchError> {
        let (own, other) = (self.metadata(), earlier.metadata());
        let (Some(own), Some(other)) = (own, other) else {
            return Err(PatchError::Archive);
        };
        let other_data = earlier.data(other);
        let mut all = Vec::with_capacity(self.bytes.len() + other_data.len());
        all.extend_from_slice(&self.bytes[..own.header_at]);
        all.extend_from_slice(&self.bytes[own.header_at..own.data.start]);
        let size = format!("{:<10}", other_data.len());
        all[own.header_at + SIZE.start..own.header_at + SIZE.end].copy_from_slice(size.as_bytes());
        all.extend_from_slice(other_data);
        if other_data.len() % 2 == 1 {
            all.push(b'\n');
        }
        let after = self.end_of(own);
        let moved = |place: usize| place + all_len(own, other_data) - after;
        all.extend_from_slice(&self.bytes[after..]);
        if let Some(symbols) = self.members.iter().find(|member| member.name == "/") {
            if symbols.header_at > own.header_at {
                return Err(PatchError::Archive);
            }
            let start = symbols.data.start;
            let word = |at: usize| -> Result<usize, PatchError> {
                let word = self.bytes.get(at..at + 4).ok_or(PatchError::Archive)?;
                Ok(word
                    .iter()
                    .fold(0, |whole, byte| whole << 8 | usize::from(*byte)))
            };
            for number in 0..word(start)? {
                let at = start + 4 + number * 4;
                let place = word(at)?;
                if place >= after {
                    let place = u32::try_from(moved(place)).map_err(|_| PatchError::Archive)?;
                    all[at..at + 4].copy_from_slice(&place.to_be_bytes());
                }
            }
        }
        Ok(all)
    }
}

/// Where the member behind `own` begins, when `own` has `data`.
fn all_len(own: &Member, data: &[u8]) -> usize {
    own.data.start + data.len() + data.len() % 2
}

fn text(bytes: &[u8]) -> Cow<'_, str> {
    String::from_utf8_lossy(bytes)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// An archive as Rust writes it: the symbols, the long names, and then the members.
    pub fn archive_of(members: &[(&str, &[u8])]) -> Vec<u8> {
        let header = |name: &str, size: usize| {
            format!("{name:<16}{:<12}{:<6}{:<6}{:<8}{size:<10}`\n", 0, 0, 0, 644)
        };
        let mut names = String::new();
        let shorts: Vec<String> = members
            .iter()
            .map(|(name, _)| {
                if name.len() < 16 {
                    return format!("{name}/");
                }
                let place = names.len();
                names += &format!("{name}/\n");
                format!("/{place}")
            })
            .collect();
        if names.len() % 2 == 1 {
            names.push('\n');
        }
        // One symbol for each member.
        let symbols = 4 + members.len() * 4;
        let mut at = MAGIC.len() + HEADER + symbols + HEADER + names.len();
        let mut list = u32::try_from(members.len()).unwrap().to_be_bytes().to_vec();
        for (_, data) in members {
            list.extend(u32::try_from(at).unwrap().to_be_bytes());
            at += HEADER + data.len() + data.len() % 2;
        }
        let mut all = MAGIC.to_vec();
        all.extend(header("/", symbols).bytes());
        all.extend(list);
        all.extend(header("//", names.len()).bytes());
        all.extend(names.bytes());
        for ((_, data), short) in members.iter().zip(shorts) {
            all.extend(header(&short, data.len()).bytes());
            all.extend(*data);
            all.extend(vec![b'\n'; data.len() % 2]);
        }
        all
    }

    /// Where the list of symbols says that each member begins.
    fn places(bytes: &[u8]) -> Vec<usize> {
        let start = MAGIC.len() + HEADER;
        let word = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        (0..word(start))
            .map(|number| word(start + 4 + number * 4))
            .collect()
    }

    #[test]
    fn reads_short_and_long_names() {
        let bytes = archive_of(&[
            ("lib.rmeta", b"about"),
            ("a_long_name_of_an_object.rcgu.o", b"code"),
        ]);
        let archive = Archive::read(&bytes).unwrap();
        let members: Vec<_> = archive
            .members
            .iter()
            .map(|member| (&*member.name, archive.data(member)))
            .collect();
        assert_eq!(
            members[2..],
            [
                ("lib.rmeta", &b"about"[..]),
                ("a_long_name_of_an_object.rcgu.o", b"code")
            ]
        );
        assert!(Archive::read(b"no archive").is_err());
    }

    #[test]
    fn reads_a_name_that_comes_with_the_data() {
        let mut bytes = MAGIC.to_vec();
        for (name, data) in [
            ("a_long_name_of_an_object.rcgu.o\0", "code"),
            ("another_long_name.rcgu.o", "odd"),
        ] {
            let size = name.len() + data.len();
            bytes.extend(
                format!(
                    "{:<48}{size:<10}`\n{name}{data}",
                    format!("#1/{}", name.len())
                )
                .bytes(),
            );
            bytes.extend(vec![b'\n'; size % 2]);
        }
        let archive = Archive::read(&bytes).unwrap();
        let members: Vec<_> = archive
            .members
            .iter()
            .map(|member| (&*member.name, archive.data(member)))
            .collect();
        assert_eq!(
            members,
            [
                ("a_long_name_of_an_object.rcgu.o", &b"code"[..]),
                ("another_long_name.rcgu.o", b"odd")
            ]
        );
    }

    #[test]
    fn takes_the_earlier_metadata_and_moves_the_symbols() {
        let earlier = archive_of(&[
            ("lib.rmeta", b"what it said before"),
            ("one.o", b"old code"),
        ]);
        for data in [
            &b"now"[..],
            b"even",
            b"a much longer text than the one before had",
        ] {
            let now = archive_of(&[
                ("zero.o", b"0"),
                ("lib.rmeta", data),
                ("one.o", b"new code"),
                ("two.o", b"2"),
            ]);
            let earlier = Archive::read(&earlier).unwrap();
            let mixed = Archive::read(&now)
                .unwrap()
                .with_metadata_of(&earlier)
                .unwrap();
            let expected = archive_of(&[
                ("zero.o", b"0"),
                ("lib.rmeta", b"what it said before"),
                ("one.o", b"new code"),
                ("two.o", b"2"),
            ]);
            assert_eq!(places(&mixed), places(&expected));
            assert!(mixed == expected);
        }
    }
}
