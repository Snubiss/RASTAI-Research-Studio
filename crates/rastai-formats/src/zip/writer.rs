//! The stored-only zip writer (layout 4.5; contracts 6.7 "The zip"). Every field is fixed, so the same entries give
//! the same bytes and every unzip tool reads the result: no compression, no data descriptors, flags 0, the DOS time
//! of 1980-01-01 00:00 on every entry, no extra fields, no comments, no encryption.
//!
//! `write_zip_stored` reads each source twice: once for the CRC-32, then to copy it after a complete local header,
//! so the checksum and sizes are in the header and no data descriptor follows. Only the central-directory list (name,
//! CRC, size, offset per entry) stays in memory. `write_small_zip` is the in-memory form for a few small entries
//! (`system.bundle`, tests).
//!
//! M2 writes no ZIP64 (it joins with the streaming writer, layout 4.5 step 4). An archive that would need it, a name
//! `list_zip_entries` would refuse, a duplicate name and a source whose length isn't its declared size are refused
//! with `RRS-E1008` before anything is written. A source whose bytes change between the two reads is refused too,
//! after its header is written; the caller discards what the sink holds.

use std::collections::HashSet;

use crate::byte_source::{ByteSink, ByteSource, SliceSource, VecSink};
use crate::crc32::update_crc32;
use crate::error::FormatsError;
use crate::zip::reader::check_entry_name;

const LOCAL_HEADER_SIGNATURE: u32 = 0x0403_4b50;
const CENTRAL_HEADER_SIGNATURE: u32 = 0x0201_4b50;
const END_RECORD_SIGNATURE: u32 = 0x0605_4b50;
const LOCAL_HEADER_LENGTH: u64 = 30;
const CENTRAL_HEADER_LENGTH: u64 = 46;
const END_RECORD_LENGTH: u64 = 22;

/// Version needed to extract: 1.0, enough for a stored entry.
const VERSION_NEEDED: u16 = 10;
/// Version made by: 2.0 on MS-DOS (high byte 0), so readers take the external attributes as DOS attributes (0).
const VERSION_MADE_BY: u16 = 0x0014;
/// No flag: names are ASCII (bit 11 isn't needed) and no data descriptor follows.
const GENERAL_PURPOSE_FLAGS: u16 = 0;
const METHOD_STORED: u16 = 0;
/// The fixed time and date of every entry, as the two 16-bit fields appear in a header: time 0x0000 (00:00:00) in the
/// low half, date 0x0021 (1980-01-01) in the high half (contracts 6.7).
pub const ZIP_DOS_TIME: u32 = 0x0021_0000;

/// The largest value a 32-bit size or offset field holds without ZIP64; 0xFFFFFFFF itself is ZIP64's sentinel.
const MAX_THIRTY_TWO_BIT: u64 = 0xFFFF_FFFE;
/// The most entries the end record counts without ZIP64.
const MAX_ENTRIES: usize = 0xFFFF;
/// The longest name a 16-bit length field holds.
const MAX_NAME_BYTES: usize = 0xFFFF;
/// Bytes read from a source at a time, so memory doesn't grow with an entry.
const COPY_CHUNK_BYTES: u64 = 64 * 1024;

const REASON_BAD_NAME: &str = "an entry name is one the zip reader would refuse";
const REASON_DUPLICATE: &str = "two entries share a name";
const REASON_SIZE_DIFFERS: &str = "a source's length differs from its declared size";
const REASON_BYTES_CHANGED: &str = "a source's bytes changed between the checksum and the copy";
const REASON_NEEDS_ZIP64: &str =
    "the archive would need ZIP64 (an entry or offset of 4 GiB or more, or more than 65,535 entries)";

/// One entry to write: its name in the archive, where its bytes come from, and how many there are.
pub struct ZipSource {
    pub path: String,
    pub reader: Box<dyn ByteSource>,
    pub size_bytes: u64,
}

/// What the central directory needs of an entry once its bytes are written.
struct WrittenEntry {
    path: String,
    crc32: u32,
    size_bytes: u32,
    local_header_offset: u32,
}

/// Writes a stored zip of `entries`, in their order, to `destination`. Everything that can be checked before a byte
/// is written is checked first (`RRS-E1008`); a read failure is the source's own error and a write failure the
/// sink's.
pub fn write_zip_stored(
    destination: &mut dyn ByteSink,
    entries: &mut dyn Iterator<Item = ZipSource>,
) -> Result<(), FormatsError> {
    let sources: Vec<ZipSource> = entries.collect();
    check_sources(&sources)?;
    let mut written = Vec::with_capacity(sources.len());
    let mut offset: u64 = 0;
    for source in &sources {
        let crc = source_crc32(source)?;
        let local_header_offset = narrow(offset)?;
        let size_bytes = narrow(source.size_bytes)?;
        let header = local_header(&source.path, crc, size_bytes);
        destination.write_bytes(&header)?;
        let copied_crc = copy_source(source, destination)?;
        if copied_crc != crc {
            return Err(unwritable(REASON_BYTES_CHANGED));
        }
        offset += header.len() as u64 + source.size_bytes;
        written.push(WrittenEntry {
            path: source.path.clone(),
            crc32: crc,
            size_bytes,
            local_header_offset,
        });
    }
    write_central_directory(destination, &written, offset)
}

/// A stored zip of `entries` (name, bytes), in memory.
pub fn write_small_zip(entries: &[(String, Vec<u8>)]) -> Result<Vec<u8>, FormatsError> {
    let mut sink = VecSink { bytes: Vec::new() };
    let mut sources = entries.iter().map(|(path, bytes)| ZipSource {
        path: path.clone(),
        reader: Box::new(OwnedSource { bytes: bytes.clone() }),
        size_bytes: bytes.len() as u64,
    });
    write_zip_stored(&mut sink, &mut sources)?;
    Ok(sink.bytes)
}

/// Bytes the writer owns, for `write_small_zip`'s boxed sources.
struct OwnedSource {
    bytes: Vec<u8>,
}

impl ByteSource for OwnedSource {
    fn length(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<(), FormatsError> {
        SliceSource { bytes: &self.bytes }.read_at(offset, buffer)
    }
}

/// The checks that need no source bytes: names, duplicates, declared sizes, and every size and offset the archive
/// would hold.
fn check_sources(sources: &[ZipSource]) -> Result<(), FormatsError> {
    if sources.len() > MAX_ENTRIES {
        return Err(unwritable(REASON_NEEDS_ZIP64));
    }
    let mut names = HashSet::new();
    let mut offset: u64 = 0;
    let mut directory_bytes: u64 = 0;
    for source in sources {
        if check_entry_name(&source.path).is_err() || source.path.len() > MAX_NAME_BYTES {
            return Err(unwritable(REASON_BAD_NAME));
        }
        if !names.insert(source.path.as_str()) {
            return Err(unwritable(REASON_DUPLICATE));
        }
        if source.reader.length() != source.size_bytes {
            return Err(unwritable(REASON_SIZE_DIFFERS));
        }
        if source.size_bytes > MAX_THIRTY_TWO_BIT || offset > MAX_THIRTY_TWO_BIT {
            return Err(unwritable(REASON_NEEDS_ZIP64));
        }
        let name_bytes = source.path.len() as u64;
        offset += LOCAL_HEADER_LENGTH + name_bytes + source.size_bytes;
        directory_bytes += CENTRAL_HEADER_LENGTH + name_bytes;
    }
    // The central directory's offset and size are 32-bit fields of the end record.
    if offset > MAX_THIRTY_TWO_BIT || directory_bytes > MAX_THIRTY_TWO_BIT {
        return Err(unwritable(REASON_NEEDS_ZIP64));
    }
    Ok(())
}

/// The CRC-32 of a source, read a chunk at a time.
fn source_crc32(source: &ZipSource) -> Result<u32, FormatsError> {
    let mut crc = 0;
    for_each_chunk(source, |chunk| {
        crc = update_crc32(crc, chunk);
        Ok(())
    })?;
    Ok(crc)
}

/// Copies a source to the sink a chunk at a time and returns the CRC-32 of what it copied.
fn copy_source(source: &ZipSource, destination: &mut dyn ByteSink) -> Result<u32, FormatsError> {
    let mut crc = 0;
    for_each_chunk(source, |chunk| {
        crc = update_crc32(crc, chunk);
        destination.write_bytes(chunk)
    })?;
    Ok(crc)
}

fn for_each_chunk(
    source: &ZipSource,
    mut use_chunk: impl FnMut(&[u8]) -> Result<(), FormatsError>,
) -> Result<(), FormatsError> {
    let mut offset: u64 = 0;
    let mut buffer = Vec::new();
    while offset < source.size_bytes {
        let length = (source.size_bytes - offset).min(COPY_CHUNK_BYTES) as usize;
        buffer.resize(length, 0);
        source.reader.read_at(offset, &mut buffer)?;
        use_chunk(&buffer)?;
        offset += length as u64;
    }
    Ok(())
}

fn local_header(path: &str, crc: u32, size_bytes: u32) -> Vec<u8> {
    let mut header = Vec::with_capacity(LOCAL_HEADER_LENGTH as usize + path.len());
    push_u32(&mut header, LOCAL_HEADER_SIGNATURE);
    push_u16(&mut header, VERSION_NEEDED);
    push_u16(&mut header, GENERAL_PURPOSE_FLAGS);
    push_u16(&mut header, METHOD_STORED);
    push_u32(&mut header, ZIP_DOS_TIME);
    push_u32(&mut header, crc);
    push_u32(&mut header, size_bytes);
    push_u32(&mut header, size_bytes);
    push_u16(&mut header, path.len() as u16);
    // No extra field.
    push_u16(&mut header, 0);
    header.extend_from_slice(path.as_bytes());
    header
}

fn central_record(entry: &WrittenEntry) -> Vec<u8> {
    let mut record = Vec::with_capacity(CENTRAL_HEADER_LENGTH as usize + entry.path.len());
    push_u32(&mut record, CENTRAL_HEADER_SIGNATURE);
    push_u16(&mut record, VERSION_MADE_BY);
    push_u16(&mut record, VERSION_NEEDED);
    push_u16(&mut record, GENERAL_PURPOSE_FLAGS);
    push_u16(&mut record, METHOD_STORED);
    push_u32(&mut record, ZIP_DOS_TIME);
    push_u32(&mut record, entry.crc32);
    push_u32(&mut record, entry.size_bytes);
    push_u32(&mut record, entry.size_bytes);
    push_u16(&mut record, entry.path.len() as u16);
    // Extra field length, comment length, disk number start, internal attributes: all 0.
    push_u16(&mut record, 0);
    push_u16(&mut record, 0);
    push_u16(&mut record, 0);
    push_u16(&mut record, 0);
    // External attributes.
    push_u32(&mut record, 0);
    push_u32(&mut record, entry.local_header_offset);
    record.extend_from_slice(entry.path.as_bytes());
    record
}

/// The central directory, then the end record last of all, so a file cut short has no end record and the reader
/// refuses it.
fn write_central_directory(
    destination: &mut dyn ByteSink,
    written: &[WrittenEntry],
    directory_offset: u64,
) -> Result<(), FormatsError> {
    let mut directory = Vec::new();
    for entry in written {
        directory.extend_from_slice(&central_record(entry));
    }
    let mut end = Vec::with_capacity(END_RECORD_LENGTH as usize);
    push_u32(&mut end, END_RECORD_SIGNATURE);
    // This disk's number and the disk where the directory starts.
    push_u16(&mut end, 0);
    push_u16(&mut end, 0);
    push_u16(&mut end, written.len() as u16);
    push_u16(&mut end, written.len() as u16);
    push_u32(&mut end, narrow(directory.len() as u64)?);
    push_u32(&mut end, narrow(directory_offset)?);
    // Comment length.
    push_u16(&mut end, 0);
    destination.write_bytes(&directory)?;
    destination.write_bytes(&end)
}

/// A size or offset as its 32-bit field. `check_sources` has already refused anything larger, so this only guards a
/// source that changed its mind.
fn narrow(value: u64) -> Result<u32, FormatsError> {
    if value > MAX_THIRTY_TWO_BIT {
        return Err(unwritable(REASON_NEEDS_ZIP64));
    }
    Ok(value as u32)
}

fn push_u16(bytes: &mut Vec<u8>, value: u16) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn unwritable(reason: &'static str) -> FormatsError {
    FormatsError::ZipUnwritable { reason }
}
