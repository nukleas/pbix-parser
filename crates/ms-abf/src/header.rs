//! ABF header page and `BackupLogHeader` structures per MS-XLDM.
//!
//! Reference: Microsoft MS-XLDM specification and MIT-licensed `PBIXRay`.

use quick_xml::Reader;
use quick_xml::events::Event;

use crate::error::{Error, Result};

/// Standard ABF header page size (4096 bytes) per MS-XLDM.
pub const PAGE_SIZE: usize = 4096;

/// Byte length of the leading UTF-16LE `STREAM_STORAGE_SIGNATURE_)!@#$%^&*(` prefix (with BOM).
pub const STREAM_SIGNATURE_LEN: usize = 72;

/// Expected UTF-16LE signature text (following the 2-byte UTF-16LE BOM `FF FE`).
pub const STREAM_STORAGE_SIGNATURE: &str = "STREAM_STORAGE_SIGNATURE_)!@#$%^&*(";

/// Parsed `BackupLogHeader` XML stored in bytes `72..4096` of an ABF stream.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct BackupLogHeader {
    /// Backup/restore synchronization format version.
    pub backup_restore_sync_version: u32,
    /// Whether the backup recorded a fault.
    pub fault: bool,
    /// Fault code value.
    pub fault_code: u32,
    /// Whether virtual files carry a trailing 4-byte error/checksum trailer.
    pub error_code: bool,
    /// Whether the archive payload is encrypted.
    pub encryption_flag: bool,
    /// Encryption key identifier.
    pub encryption_key: u32,
    /// Whether VertiPaq compression flags apply.
    pub apply_compression: bool,
    /// Byte offset of the `VirtualDirectory` XML table inside the ABF stream.
    pub virtual_directory_offset: u64,
    /// Byte length of the `VirtualDirectory` XML table.
    pub virtual_directory_size: u64,
    /// Number of files declared in the header.
    pub files: u64,
    /// Database object GUID string, if present.
    pub object_id: Option<String>,
    /// Starting byte offset of the data region (`m_cbOffsetData`).
    pub data_offset: u64,
}

impl BackupLogHeader {
    /// Parses a `BackupLogHeader` from the first 4096 bytes of an ABF stream.
    pub fn parse(page: &[u8]) -> Result<Self> {
        if page.len() < PAGE_SIZE {
            return Err(Error::UnexpectedEof);
        }
        if page[0] != 0xFF || page[1] != 0xFE {
            return Err(Error::InvalidHeader(
                "missing UTF-16LE BOM before STREAM_STORAGE_SIGNATURE".into(),
            ));
        }
        let sig = decode_utf16le(&page[2..STREAM_SIGNATURE_LEN])?;
        if sig != STREAM_STORAGE_SIGNATURE {
            return Err(Error::InvalidHeader(format!(
                "unexpected ABF stream signature: {sig:?}"
            )));
        }

        let xml = decode_utf16le(&page[STREAM_SIGNATURE_LEN..PAGE_SIZE])?;
        let trimmed = xml.trim_end_matches('\0').trim();
        parse_backup_log_header_xml(trimmed)
    }
}

fn parse_backup_log_header_xml(xml: &str) -> Result<BackupLogHeader> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut current_tag = String::new();
    let mut text_buf = String::new();
    let mut backup_restore_sync_version = 0u32;
    let mut fault = false;
    let mut fault_code = 0u32;
    let mut error_code = false;
    let mut encryption_flag = false;
    let mut encryption_key = 0u32;
    let mut apply_compression = false;
    let mut virtual_directory_offset = None;
    let mut virtual_directory_size = None;
    let mut files = 0u64;
    let mut object_id = None;
    let mut data_offset = 0u64;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                e.name().as_ref().clone_into(&mut current_tag);
                text_buf.clear();
            }
            Ok(Event::Text(e)) => {
                text_buf.push_str(&e.xml10_content());
            }
            Ok(Event::GeneralRef(e)) => {
                if let Some(resolved) = e
                    .resolve_char_ref()
                    .map_err(|err| Error::InvalidHeader(err.to_string()))?
                {
                    text_buf.push(resolved);
                } else if let Some(entity) = quick_xml::escape::resolve_xml_entity(e.as_ref()) {
                    text_buf.push_str(entity);
                }
            }
            Ok(Event::End(_)) => {
                let val = text_buf.trim();
                match current_tag.as_str() {
                    "BackupRestoreSyncVersion" => {
                        backup_restore_sync_version = val.parse().unwrap_or(0);
                    }
                    "Fault" => fault = val == "true",
                    "faultcode" => fault_code = val.parse().unwrap_or(0),
                    "ErrorCode" => error_code = val == "true",
                    "EncryptionFlag" => encryption_flag = val == "true",
                    "EncryptionKey" => encryption_key = val.parse().unwrap_or(0),
                    "ApplyCompression" => apply_compression = val == "true",
                    "m_cbOffsetHeader" => {
                        virtual_directory_offset = Some(val.parse().map_err(|_| {
                            Error::InvalidHeader(format!("invalid m_cbOffsetHeader: {val}"))
                        })?);
                    }
                    "DataSize" => {
                        virtual_directory_size = Some(val.parse().map_err(|_| {
                            Error::InvalidHeader(format!("invalid DataSize: {val}"))
                        })?);
                    }
                    "Files" => files = val.parse().unwrap_or(0),
                    "ObjectID" => object_id = Some(val.to_owned()),
                    "m_cbOffsetData" => data_offset = val.parse().unwrap_or(0),
                    _ => {}
                }
                current_tag.clear();
                text_buf.clear();
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(err) => return Err(Error::InvalidHeader(err.to_string())),
        }
    }

    Ok(BackupLogHeader {
        backup_restore_sync_version,
        fault,
        fault_code,
        error_code,
        encryption_flag,
        encryption_key,
        apply_compression,
        virtual_directory_offset: virtual_directory_offset
            .ok_or_else(|| Error::InvalidHeader("missing m_cbOffsetHeader".into()))?,
        virtual_directory_size: virtual_directory_size
            .ok_or_else(|| Error::InvalidHeader("missing DataSize".into()))?,
        files,
        object_id,
        data_offset,
    })
}

/// Decodes UTF-16LE bytes (with optional leading BOM) into a UTF-8 `String`.
pub(crate) fn decode_utf16le(bytes: &[u8]) -> Result<String> {
    let slice = if bytes.starts_with(&[0xFF, 0xFE]) {
        &bytes[2..]
    } else {
        bytes
    };
    if !slice.len().is_multiple_of(2) {
        return Err(Error::InvalidHeader(
            "odd byte length in UTF-16LE XML payload".into(),
        ));
    }
    let units: Vec<u16> = slice
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_le_bytes)
        .collect();
    String::from_utf16(&units).map_err(|err| Error::InvalidHeader(err.to_string()))
}

/// Decodes XML bytes that may be UTF-16LE (with or without BOM) or UTF-8.
pub fn decode_xml_auto(bytes: &[u8]) -> Result<String> {
    if bytes.starts_with(&[0xFF, 0xFE]) || (bytes.len() >= 2 && bytes[0] == b'<' && bytes[1] == 0) {
        return decode_utf16le(bytes);
    }
    let slice = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8(slice.to_vec()).map_err(|err| Error::InvalidBackupLog(err.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_truncated_and_invalid_abf_header_pages() {
        assert!(matches!(
            BackupLogHeader::parse(&[]),
            Err(Error::UnexpectedEof)
        ));
        assert!(matches!(
            BackupLogHeader::parse(&vec![0u8; PAGE_SIZE]),
            Err(Error::InvalidHeader(_))
        ));
    }

    #[test]
    fn parses_valid_backup_log_header_xml() {
        let xml = "<BackupLogHeader><m_cbOffsetHeader>4096</m_cbOffsetHeader><DataSize>512</DataSize><ApplyCompression>true</ApplyCompression><Files>3</Files></BackupLogHeader>";
        let hdr = parse_backup_log_header_xml(xml).expect("valid header XML");
        assert_eq!(hdr.virtual_directory_offset, 4096);
        assert_eq!(hdr.virtual_directory_size, 512);
        assert!(hdr.apply_compression);
        assert_eq!(hdr.files, 3);
    }
}
