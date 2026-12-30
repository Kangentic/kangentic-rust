//! Messages on a pipe: the length of the head, the length of the body, the head and the body.

use std::io::{self, Read, Write};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// More than any answer of a page, and little enough that a broken length asks for no absurd memory.
pub(super) const LONGEST: u32 = 1 << 30;

/// Write one message, and hand it over at once.
pub(super) fn write(to: &mut impl Write, head: &impl Serialize, body: &[u8]) -> io::Result<()> {
    let head = serde_json::to_vec(head)?;
    let length = |part: &[u8]| {
        u32::try_from(part.len())
            .ok()
            .filter(|length| *length <= LONGEST)
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))
    };
    let (head_length, body_length) = (length(&head)?, length(body)?);
    let mut start = Vec::with_capacity(8 + head.len());
    start.extend_from_slice(&head_length.to_le_bytes());
    start.extend_from_slice(&body_length.to_le_bytes());
    start.extend_from_slice(&head);
    to.write_all(&start)?;
    to.write_all(body)?;
    to.flush()
}

/// Write every message until the other side is gone. One that cannot be written, such as a path that is not UTF-8,
/// is left out: the pages of every other message would go with it.
pub(crate) fn write_all<Head: Serialize>(
    to: &mut impl Write,
    messages: impl IntoIterator<Item = (Head, Vec<u8>)>,
) {
    for (head, body) in messages {
        match write(to, &head, &body) {
            Err(error)
                if !matches!(
                    error.kind(),
                    io::ErrorKind::InvalidInput | io::ErrorKind::InvalidData
                ) =>
            {
                return;
            }
            _ => {}
        }
    }
}

/// Read one message, or `None` when the other side is done.
pub(crate) fn read<Head: DeserializeOwned>(
    from: &mut impl Read,
) -> io::Result<Option<(Head, Vec<u8>)>> {
    let mut lengths = [0; 8];
    match from.read_exact(&mut lengths) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error),
    }
    let [a, b, c, d, e, f, g, h] = lengths;
    let mut part = |length: u32| {
        if length > LONGEST {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        let mut part = vec![0; length as usize];
        from.read_exact(&mut part)?;
        Ok(part)
    };
    let head = part(u32::from_le_bytes([a, b, c, d]))?;
    let body = part(u32::from_le_bytes([e, f, g, h]))?;
    Ok(Some((serde_json::from_slice(&head)?, body)))
}

#[cfg(test)]
mod tests {
    use serde::ser::Error as _;

    use super::*;

    /// A head that cannot be written, or one that can.
    struct Head(bool);

    impl Serialize for Head {
        fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
            if self.0 {
                to.serialize_u8(1)
            } else {
                Err(S::Error::custom("no text"))
            }
        }
    }

    /// The other side is gone. Counts what was tried.
    struct Gone(usize);

    impl Write for Gone {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            self.0 += 1;
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Read for Gone {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
    }

    #[test]
    fn a_message_that_cannot_be_written_takes_no_other_with_it() {
        let mut sent = Vec::new();
        write_all(
            &mut sent,
            [(Head(false), Vec::new()), (Head(true), vec![7])],
        );
        let mut from = sent.as_slice();
        let (head, body) = read::<u8>(&mut from).unwrap().unwrap();
        assert_eq!((head, body), (1, vec![7]));
        assert!(read::<u8>(&mut from).unwrap().is_none());
    }

    #[test]
    fn nothing_more_is_tried_once_the_other_side_is_gone() {
        let mut gone = Gone(0);
        write_all(&mut gone, [(Head(true), vec![1]), (Head(true), vec![2])]);
        assert_eq!(gone.0, 1);
        assert!(read::<u8>(&mut gone).is_err());
    }
}
