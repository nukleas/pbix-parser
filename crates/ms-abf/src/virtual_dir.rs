//! Lazy virtual directory and random-access file reader for MS-XLDM ABF archives.
//!
//! Reference: Microsoft MS-XLDM specification and MIT-licensed `PBIXRay`.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};

use quick_xml::Reader;
use quick_xml::events::Event;

use crate::error::{Error, Result};
use crate::header::{BackupLogHeader, PAGE_SIZE, decode_utf16le, decode_xml_auto};

/// Metadata for a single embedded virtual file inside an ABF archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualFileEntry {
    /// Logical path relative to the database persist root (e.g., `metadata.sqlitedb`,
    /// `Sales.0.dim\5.Sales.Amount.0.idf`).
    pub path: String,
    /// Basename extracted from `path` (e.g., `metadata.sqlitedb`).
    pub file_name: String,
    /// Internal storage path identifier inside the ABF `VirtualDirectory`.
    pub storage_path: String,
    /// Byte offset from the beginning of the ABF stream.
    pub offset: u64,
    /// Byte size in the `VirtualDirectory` (may include a 4-byte trailer when `error_code` is set).
    pub size: u64,
    /// Logical file size declared in `BackupLog`.
    pub logical_size: u64,
}

#[derive(Debug, Clone)]
struct RawVirtualDirFile {
    path: String,
    size: u64,
    offset: u64,
}

#[derive(Debug, Clone, Default)]
struct BackupLogFile {
    path: String,
    storage_path: String,
    size: u64,
}

#[derive(Debug, Clone, Default)]
struct FileGroup {
    persist_location_path: Option<String>,
    files: Vec<BackupLogFile>,
}

/// An open MS-XLDM ABF archive supporting lazy enumeration and random-access extraction.
#[derive(Debug)]
pub struct AbfArchive<R> {
    reader: R,
    header: BackupLogHeader,
    entries: Vec<VirtualFileEntry>,
}

impl<R: Read + Seek> AbfArchive<R> {
    /// Opens an ABF archive from any seekable reader, parsing the header page,
    /// `VirtualDirectory`, and `BackupLog` XML without loading file payloads into memory.
    pub fn open(mut reader: R) -> Result<Self> {
        reader.seek(SeekFrom::Start(0))?;
        let mut head = vec![0u8; PAGE_SIZE];
        reader.read_exact(&mut head).map_err(|err| {
            if err.kind() == std::io::ErrorKind::UnexpectedEof {
                Error::UnexpectedEof
            } else {
                Error::Io(err)
            }
        })?;
        let header = BackupLogHeader::parse(&head)?;

        // 1. Read and parse VirtualDirectory XML.
        let vdir_bytes = read_slice_at(
            &mut reader,
            header.virtual_directory_offset,
            header.virtual_directory_size,
        )?;
        let vdir_xml = decode_xml_auto(&vdir_bytes)?;
        let raw_vdir_files = parse_virtual_directory_xml(vdir_xml.trim_end_matches('\0'))?;

        // 2. The last entry in VirtualDirectory is the BackupLog XML.
        let log_entry = raw_vdir_files.last().ok_or_else(|| {
            Error::InvalidBackupLog("VirtualDirectory contains no entries".into())
        })?;
        let mut log_bytes = read_slice_at(&mut reader, log_entry.offset, log_entry.size)?;
        if header.error_code && log_bytes.len() >= 4 {
            log_bytes.truncate(log_bytes.len() - 4);
        }
        let log_xml = decode_utf16le(&log_bytes)?;
        let file_groups = parse_backup_log_xml(log_xml.trim_end_matches('\0'))?;

        // 3. Match BackupLog logical entries to VirtualDirectory physical offsets.
        let persist_root = file_groups
            .get(1)
            .and_then(|g| g.persist_location_path.as_deref())
            .map(|p| format!("{p}\\"));

        let vdir_by_path: HashMap<&str, &RawVirtualDirFile> = raw_vdir_files
            .iter()
            .map(|f| (f.path.as_str(), f))
            .collect();

        let mut entries = Vec::new();
        for group in &file_groups {
            for bf in &group.files {
                if let Some(matched) = vdir_by_path.get(bf.storage_path.as_str()) {
                    let rel_path = persist_root
                        .as_deref()
                        .and_then(|root| bf.path.strip_prefix(root))
                        .unwrap_or(bf.path.as_str())
                        .to_owned();
                    let file_name = rel_path
                        .rsplit(['\\', '/'])
                        .next()
                        .unwrap_or(&rel_path)
                        .to_owned();
                    entries.push(VirtualFileEntry {
                        path: rel_path,
                        file_name,
                        storage_path: bf.storage_path.clone(),
                        offset: matched.offset,
                        size: matched.size,
                        logical_size: bf.size,
                    });
                }
            }
        }

        Ok(Self {
            reader,
            header,
            entries,
        })
    }

    /// Returns the parsed `BackupLogHeader`.
    #[must_use]
    pub const fn header(&self) -> &BackupLogHeader {
        &self.header
    }

    /// Lists all matched virtual files present in the archive.
    #[must_use]
    pub fn entries(&self) -> &[VirtualFileEntry] {
        &self.entries
    }

    /// Finds an entry by exact relative path or file basename (case-insensitive).
    #[must_use]
    pub fn find_entry(&self, path_or_name: &str) -> Option<&VirtualFileEntry> {
        self.entries.iter().find(|e| {
            e.path.eq_ignore_ascii_case(path_or_name)
                || e.file_name.eq_ignore_ascii_case(path_or_name)
        })
    }

    /// Extracts a virtual file's raw bytes by exact path or file basename (case-insensitive).
    pub fn read_file(&mut self, path_or_name: &str) -> Result<Vec<u8>> {
        let entry = self
            .find_entry(path_or_name)
            .cloned()
            .ok_or_else(|| Error::FileNotFound(path_or_name.to_owned()))?;
        self.read_entry(&entry)
    }

    /// Extracts the logical bytes for a specific [`VirtualFileEntry`].
    ///
    /// Automatically strips the trailing 4-byte error trailer when
    /// `header.error_code` is set and decompresses XPress8 chunked payloads
    /// when `header.apply_compression` is set.
    pub fn read_entry(&mut self, entry: &VirtualFileEntry) -> Result<Vec<u8>> {
        let mut data = read_slice_at(&mut self.reader, entry.offset, entry.size)?;
        if self.header.error_code && data.len() >= 4 {
            data.truncate(data.len() - 4);
        }
        if self.header.apply_compression {
            let expected = usize::try_from(entry.logical_size).ok();
            return crate::xpress8::decompress_chunked(&data, expected);
        }
        Ok(data)
    }
}

fn read_slice_at<R: Read + Seek>(reader: &mut R, offset: u64, size: u64) -> Result<Vec<u8>> {
    let stream_len = reader.seek(SeekFrom::End(0))?;
    let end = offset.checked_add(size).ok_or(Error::UnexpectedEof)?;
    if end > stream_len {
        return Err(Error::UnexpectedEof);
    }
    let size_usize = usize::try_from(size)
        .map_err(|_| Error::InvalidHeader(format!("virtual file size overflow: {size}")))?;
    reader.seek(SeekFrom::Start(offset))?;
    let mut buf = vec![0u8; size_usize];
    reader.read_exact(&mut buf).map_err(|err| {
        if err.kind() == std::io::ErrorKind::UnexpectedEof {
            Error::UnexpectedEof
        } else {
            Error::Io(err)
        }
    })?;
    Ok(buf)
}

fn parse_virtual_directory_xml(xml: &str) -> Result<Vec<RawVirtualDirFile>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut files = Vec::new();
    let mut in_file = false;
    let mut current_tag = String::new();
    let mut text_buf = String::new();
    let mut path = String::new();
    let mut size = 0u64;
    let mut offset = 0u64;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let tag = e.name().as_ref().to_owned();
                if tag == "BackupFile" {
                    in_file = true;
                    path.clear();
                    size = 0;
                    offset = 0;
                } else {
                    current_tag = tag;
                    text_buf.clear();
                }
            }
            Ok(Event::Text(e)) if in_file => {
                text_buf.push_str(&e.xml10_content());
            }
            Ok(Event::GeneralRef(e)) if in_file => {
                append_xml_ref(&mut text_buf, &e)?;
            }
            Ok(Event::End(e)) => {
                let end_name = e.name();
                if end_name.as_ref() == "BackupFile" && in_file {
                    files.push(RawVirtualDirFile {
                        path: core::mem::take(&mut path),
                        size,
                        offset,
                    });
                    in_file = false;
                } else if in_file {
                    let val = text_buf.trim();
                    match current_tag.as_str() {
                        "Path" => val.clone_into(&mut path),
                        "Size" => size = val.parse().unwrap_or(0),
                        "m_cbOffsetHeader" => offset = val.parse().unwrap_or(0),
                        _ => {}
                    }
                }
                current_tag.clear();
                text_buf.clear();
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(err) => return Err(Error::InvalidBackupLog(err.to_string())),
        }
    }

    Ok(files)
}

fn parse_backup_log_xml(xml: &str) -> Result<Vec<FileGroup>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut groups = Vec::new();
    let mut current_group: Option<FileGroup> = None;
    let mut current_file: Option<BackupLogFile> = None;
    let mut current_tag = String::new();
    let mut text_buf = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let tag = e.name().as_ref().to_owned();
                if tag == "FileGroup" {
                    current_group = Some(FileGroup::default());
                } else if tag == "BackupFile" && current_group.is_some() {
                    current_file = Some(BackupLogFile::default());
                } else {
                    current_tag = tag;
                    text_buf.clear();
                }
            }
            Ok(Event::Text(e)) => {
                text_buf.push_str(&e.xml10_content());
            }
            Ok(Event::GeneralRef(e)) => {
                append_xml_ref(&mut text_buf, &e)?;
            }
            Ok(Event::End(e)) => {
                let name = e.name();
                if name.as_ref() == "BackupFile" {
                    if let (Some(group), Some(file)) = (current_group.as_mut(), current_file.take())
                    {
                        group.files.push(file);
                    }
                } else if name.as_ref() == "FileGroup" {
                    if let Some(group) = current_group.take() {
                        groups.push(group);
                    }
                } else {
                    let val = text_buf.trim();
                    if let Some(ref mut file) = current_file {
                        match current_tag.as_str() {
                            "Path" => val.clone_into(&mut file.path),
                            "StoragePath" => val.clone_into(&mut file.storage_path),
                            "Size" => file.size = val.parse().unwrap_or(0),
                            _ => {}
                        }
                    } else if let Some(ref mut group) = current_group
                        && current_tag == "PersistLocationPath"
                    {
                        group.persist_location_path = Some(val.to_owned());
                    }
                }
                current_tag.clear();
                text_buf.clear();
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(err) => return Err(Error::InvalidBackupLog(err.to_string())),
        }
    }

    Ok(groups)
}

fn append_xml_ref(buf: &mut String, e: &quick_xml::events::BytesRef<'_>) -> Result<()> {
    if let Some(ch) = e
        .resolve_char_ref()
        .map_err(|err| Error::InvalidBackupLog(err.to_string()))?
    {
        buf.push(ch);
    } else if let Some(entity) = quick_xml::escape::resolve_xml_entity(e.as_ref()) {
        buf.push_str(entity);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;
    use crate::header::STREAM_STORAGE_SIGNATURE;

    #[test]
    fn rejects_oversized_virtual_directory_without_oom() {
        let mut page = vec![0u8; PAGE_SIZE];
        page[0] = 0xFF;
        page[1] = 0xFE;
        for (i, u) in STREAM_STORAGE_SIGNATURE.encode_utf16().enumerate() {
            let b = u.to_le_bytes();
            page[2 + i * 2] = b[0];
            page[2 + i * 2 + 1] = b[1];
        }
        let xml = "<BackupLogHeader><m_cbOffsetHeader>4096</m_cbOffsetHeader><DataSize>68719476736</DataSize></BackupLogHeader>";
        for (i, u) in xml.encode_utf16().enumerate() {
            let b = u.to_le_bytes();
            page[72 + i * 2] = b[0];
            page[72 + i * 2 + 1] = b[1];
        }
        assert!(matches!(
            AbfArchive::open(Cursor::new(page)),
            Err(Error::UnexpectedEof)
        ));
    }
}
