//! The stored-only zip writer (contracts 6.7 "The zip", layout 4.5; plan M2-20): what it writes, the in-house reader
//! lists and reads back byte for byte; every fixed field is pinned against a hand-built archive; the same entries give
//! the same bytes; and each thing it can't write is refused with RRS-E1008 before a byte reaches the sink.

#![allow(clippy::unwrap_used)]

use std::cell::Cell;

use rastai_formats::byte_source::{ByteSink, ByteSource, SliceSource, VecSink};
use rastai_formats::crc32::crc32;
use rastai_formats::error::FormatsError;
use rastai_formats::limits::ImportLimits;
use rastai_formats::zip::reader::{ZipMethod, copy_zip_entry, list_zip_entries};
use rastai_formats::zip::writer::{ZIP_DOS_TIME, ZipSource, write_small_zip, write_zip_stored};

const UNWRITABLE: &str = "RRS-E1008";

fn entries() -> Vec<(String, Vec<u8>)> {
    vec![
        ("manifest.json".to_string(), b"{\"format_version\": 1}\n".to_vec()),
        ("logs/daemon.jsonl".to_string(), b"{\"a\":1}\n{\"b\":2}\n".to_vec()),
        ("empty.txt".to_string(), Vec::new()),
    ]
}

fn assert_unwritable(result: Result<Vec<u8>, FormatsError>) {
    let error = result.unwrap_err();
    assert_eq!(error.code(), UNWRITABLE, "{error:?}");
}

#[test]
fn the_reader_lists_and_reads_back_what_the_writer_wrote() {
    let archive = write_small_zip(&entries()).unwrap();
    let source = SliceSource { bytes: &archive };
    let limits = ImportLimits::default();
    let listed = list_zip_entries(&source, &limits).unwrap();
    let names: Vec<&str> = listed.iter().map(|entry| entry.path.as_str()).collect();
    assert_eq!(names, vec!["manifest.json", "logs/daemon.jsonl", "empty.txt"]);
    for (entry, (_, bytes)) in listed.iter().zip(entries()) {
        assert_eq!(entry.method, ZipMethod::Stored);
        assert_eq!(entry.uncompressed_bytes, bytes.len() as u64);
        assert_eq!(entry.compressed_bytes, bytes.len() as u64);
        assert_eq!(entry.crc32, crc32(&bytes));
        let mut sink = VecSink { bytes: Vec::new() };
        copy_zip_entry(&source, entry, &mut sink, &limits).unwrap();
        assert_eq!(sink.bytes, bytes);
    }
}

#[test]
fn every_field_is_the_fixed_one() {
    let archive = write_small_zip(&[("a.txt".to_string(), b"hi".to_vec())]).unwrap();
    let crc = crc32(b"hi").to_le_bytes();
    let mut expected: Vec<u8> = Vec::new();
    // Local header: signature, version needed 10, flags 0, method 0, time 0x0000, date 0x0021, CRC, sizes 2 and 2,
    // name length 5, extra length 0, the name, the data.
    expected.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04, 10, 0, 0, 0, 0, 0, 0x00, 0x00, 0x21, 0x00]);
    expected.extend_from_slice(&crc);
    expected.extend_from_slice(&[2, 0, 0, 0, 2, 0, 0, 0, 5, 0, 0, 0]);
    expected.extend_from_slice(b"a.txthi");
    // Central record: signature, made by 0x0014, needed 10, flags 0, method 0, time, date, CRC, sizes, name length
    // 5, extra 0, comment 0, disk 0, internal 0, external 0, offset 0, the name.
    expected.extend_from_slice(&[
        0x50, 0x4b, 0x01, 0x02, 0x14, 0, 10, 0, 0, 0, 0, 0, 0x00, 0x00, 0x21, 0x00,
    ]);
    expected.extend_from_slice(&crc);
    expected.extend_from_slice(&[
        2, 0, 0, 0, 2, 0, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ]);
    expected.extend_from_slice(b"a.txt");
    // End record: signature, disks 0 and 0, 1 entry on this disk, 1 in all, directory size 51, offset 37, comment 0.
    expected.extend_from_slice(&[
        0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0, 1, 0, 1, 0, 51, 0, 0, 0, 37, 0, 0, 0, 0, 0,
    ]);
    assert_eq!(archive, expected);
    assert_eq!(ZIP_DOS_TIME, 0x0021_0000);
}

#[test]
fn the_same_entries_give_the_same_bytes() {
    assert_eq!(
        write_small_zip(&entries()).unwrap(),
        write_small_zip(&entries()).unwrap()
    );
}

#[test]
fn an_empty_archive_is_only_its_end_record() {
    let archive = write_small_zip(&[]).unwrap();
    assert_eq!(archive.len(), 22);
    let listed = list_zip_entries(&SliceSource { bytes: &archive }, &ImportLimits::default()).unwrap();
    assert!(listed.is_empty());
}

#[test]
fn a_name_the_reader_would_refuse_is_unwritable() {
    for name in ["", "/etc/passwd", "a/../b", "..", "a\\b", "C:x", "nul\0byte"] {
        assert_unwritable(write_small_zip(&[(name.to_string(), b"x".to_vec())]));
    }
}

#[test]
fn a_duplicate_name_is_unwritable() {
    let twice = vec![("a".to_string(), b"1".to_vec()), ("a".to_string(), b"2".to_vec())];
    assert_unwritable(write_small_zip(&twice));
}

#[test]
fn more_than_65535_entries_need_zip64_and_are_unwritable() {
    let many: Vec<(String, Vec<u8>)> = (0..65_536).map(|index| (format!("e{index}"), Vec::new())).collect();
    assert_unwritable(write_small_zip(&many));
    let most: Vec<(String, Vec<u8>)> = (0..65_535).map(|index| (format!("e{index}"), Vec::new())).collect();
    assert!(write_small_zip(&most).is_ok());
}

/// A source that claims any length and serves zeros, counting its reads; or, with `change_after`, serves different
/// bytes from that read on.
struct FakeSource {
    length: u64,
    reads: Cell<u64>,
    change_after: Option<u64>,
}

impl ByteSource for FakeSource {
    fn length(&self) -> u64 {
        self.length
    }

    fn read_at(&self, _offset: u64, buffer: &mut [u8]) -> Result<(), FormatsError> {
        self.reads.set(self.reads.get() + 1);
        let fill = match self.change_after {
            Some(after) if self.reads.get() > after => 1,
            _ => 0,
        };
        buffer.fill(fill);
        Ok(())
    }
}

/// Counts what reaches it, so a test can say nothing was written.
struct CountingSink {
    written: u64,
}

impl ByteSink for CountingSink {
    fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), FormatsError> {
        self.written += bytes.len() as u64;
        Ok(())
    }
}

fn fake(path: &str, length: u64, size_bytes: u64) -> ZipSource {
    ZipSource {
        path: path.to_string(),
        reader: Box::new(FakeSource {
            length,
            reads: Cell::new(0),
            change_after: None,
        }),
        size_bytes,
    }
}

fn write_fakes(sources: Vec<ZipSource>) -> (Result<(), FormatsError>, u64) {
    let mut sink = CountingSink { written: 0 };
    let result = write_zip_stored(&mut sink, &mut sources.into_iter());
    (result, sink.written)
}

#[test]
fn an_entry_of_4_gib_needs_zip64_and_nothing_is_written() {
    let (result, written) = write_fakes(vec![fake("small", 3, 3), fake("huge", 0xFFFF_FFFF, 0xFFFF_FFFF)]);
    assert_eq!(result.unwrap_err().code(), UNWRITABLE);
    assert_eq!(written, 0);
}

#[test]
fn an_offset_past_4_gib_needs_zip64_and_nothing_is_written() {
    // Two entries of 3 GiB each: each fits, but the second one's header would start past 4 GiB, and so would the
    // central directory.
    let three_gib = 3 * 1024 * 1024 * 1024;
    let (result, written) = write_fakes(vec![fake("a", three_gib, three_gib), fake("b", three_gib, three_gib)]);
    assert_eq!(result.unwrap_err().code(), UNWRITABLE);
    assert_eq!(written, 0);
}

#[test]
fn a_source_whose_length_isnt_its_declared_size_is_unwritable() {
    let (result, written) = write_fakes(vec![fake("a", 10, 9)]);
    assert_eq!(result.unwrap_err().code(), UNWRITABLE);
    assert_eq!(written, 0);
}

#[test]
fn a_source_whose_bytes_change_between_the_two_reads_is_unwritable() {
    let changing = ZipSource {
        path: "a".to_string(),
        reader: Box::new(FakeSource {
            length: 8,
            reads: Cell::new(0),
            change_after: Some(1),
        }),
        size_bytes: 8,
    };
    let (result, _written) = write_fakes(vec![changing]);
    assert_eq!(result.unwrap_err().code(), UNWRITABLE);
}

#[test]
fn a_large_entry_is_read_in_chunks_and_round_trips() {
    // Larger than one copy chunk, so the CRC runs over several reads.
    let bytes: Vec<u8> = (0..200_000u32).map(|index| (index % 251) as u8).collect();
    let archive = write_small_zip(&[("big.bin".to_string(), bytes.clone())]).unwrap();
    let source = SliceSource { bytes: &archive };
    let limits = ImportLimits::default();
    let listed = list_zip_entries(&source, &limits).unwrap();
    let mut sink = VecSink { bytes: Vec::new() };
    copy_zip_entry(&source, &listed[0], &mut sink, &limits).unwrap();
    assert_eq!(sink.bytes, bytes);
}
