//! A read that is interrupted is tried again, but not without end: interruptions without
//! anything read in between end in an error, interruptions between pieces pass.

use easylabs_core::protocol::{LineRead, read_line_bounded};
use easylabs_ir::MAX_INTERRUPTIONS;
use std::io::{self, BufReader, ErrorKind, Read};

/// A reader that is interrupted `times` times before every byte it gives. It stops the test
/// where a reader would try again without end.
struct Interrupting {
    times: u32,
    since_piece: u32,
    bytes: Vec<u8>,
    calls: u32,
}

impl Read for Interrupting {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.calls += 1;
        assert!(
            self.calls < 100_000,
            "an interrupted read was tried again without end"
        );
        if self.since_piece < self.times {
            self.since_piece += 1;
            return Err(io::Error::from(ErrorKind::Interrupted));
        }
        self.since_piece = 0;
        match (self.bytes.is_empty(), buffer.first_mut()) {
            (false, Some(first)) => {
                *first = self.bytes.remove(0);
                Ok(1)
            }
            _ => Ok(0),
        }
    }
}

fn reader(times: u32, bytes: &[u8]) -> BufReader<Interrupting> {
    BufReader::new(Interrupting {
        times,
        since_piece: 0,
        bytes: bytes.to_vec(),
        calls: 0,
    })
}

#[test]
fn a_line_interrupted_without_end_fails() {
    let mut endless = reader(u32::MAX, b"line\n");
    let error = read_line_bounded(&mut endless, 64).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Interrupted);
    assert!(endless.get_ref().calls <= MAX_INTERRUPTIONS + 1);
}

#[test]
fn a_line_interrupted_before_every_byte_is_read_whole() {
    for times in [0, 1, MAX_INTERRUPTIONS] {
        let mut few = reader(times, b"line\nnext");
        assert_eq!(
            read_line_bounded(&mut few, 64).unwrap(),
            LineRead::Line(b"line".to_vec())
        );
        assert_eq!(
            read_line_bounded(&mut few, 64).unwrap(),
            LineRead::End { partial: true }
        );
    }
}
