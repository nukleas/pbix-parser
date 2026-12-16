//! Power BI `DataMashup` (MS-QDEFF) binary package parser and Power Query M extractor.

use std::io::{Cursor, Read};

use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use crate::error::{Error, Result};

/// Maximum permitted uncompressed size (64 MiB) for a single text entry inside `DataMashup`.
const MAX_MASHUP_ENTRY_BYTES: u64 = 64 * 1024 * 1024;

/// Extracted Power Query `DataMashup` contents.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DataMashup {
    /// Raw Power Query M script from `Formulas/Section1.m`, if present.
    pub section1_m: Option<String>,
    /// Raw `Config/Package.xml` metadata, if present.
    pub package_xml: Option<String>,
    /// Names of all entries inside the embedded OPC package.
    pub package_entries: Vec<String>,
}

impl DataMashup {
    /// Parses a PBIX `DataMashup` binary payload (MS-QDEFF header + embedded OPC ZIP).
    ///
    /// Layout per MS-QDEFF:
    /// - `u32` LE version (typically `0`)
    /// - `u32` LE package parts length (`zip_len`)
    /// - `[u8; zip_len]` OPC ZIP archive containing `Formulas/Section1.m`
    /// - trailing permissions / metadata sections
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 8 {
            return Err(Error::InvalidMashup(
                "DataMashup payload shorter than 8-byte MS-QDEFF header".into(),
            ));
        }

        let _version = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        let zip_len = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
        let zip_end = 8usize
            .checked_add(zip_len)
            .ok_or_else(|| Error::InvalidMashup("DataMashup package length overflow".into()))?;

        if zip_end > bytes.len() {
            return Err(Error::InvalidMashup(format!(
                "declared OPC ZIP length {zip_len} exceeds payload length {}",
                bytes.len() - 8
            )));
        }

        let mut archive = ZipArchive::new(Cursor::new(&bytes[8..zip_end]))?;
        let mut mashup = Self::default();

        for i in 0..archive.len() {
            let mut file = archive.by_index(i)?;
            let name = file.name()?.into_owned();
            if name.eq_ignore_ascii_case("Formulas/Section1.m") {
                let content = read_bounded_utf8(&mut file, &name)?;
                mashup.section1_m = Some(content.trim_start_matches('\u{feff}').to_owned());
            } else if name.eq_ignore_ascii_case("Config/Package.xml") {
                let content = read_bounded_utf8(&mut file, &name)?;
                mashup.package_xml = Some(content.trim_start_matches('\u{feff}').to_owned());
            }
            mashup.package_entries.push(name);
        }

        Ok(mashup)
    }
}

fn read_bounded_utf8<R: Read>(reader: &mut R, entry_name: &str) -> Result<String> {
    let mut buf = Vec::new();
    let read_bytes = reader
        .take(MAX_MASHUP_ENTRY_BYTES + 1)
        .read_to_end(&mut buf)?;
    if read_bytes as u64 > MAX_MASHUP_ENTRY_BYTES {
        return Err(Error::InvalidMashup(format!(
            "DataMashup entry '{entry_name}' exceeds {MAX_MASHUP_ENTRY_BYTES}-byte limit"
        )));
    }
    String::from_utf8(buf).map_err(|e| {
        Error::InvalidMashup(format!("invalid UTF-8 in DataMashup '{entry_name}': {e}"))
    })
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    use super::*;

    #[test]
    fn extracts_section1_m_from_qdeff_payload() {
        let mut zip_buf = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut zip_buf);
            writer
                .start_file("Formulas/Section1.m", SimpleFileOptions::default())
                .expect("start file");
            writer
                .write_all(b"section Section1;\nshared Sales = SharePoint.Tables(\"https://contoso.sharepoint.com/sites/bi\");")
                .expect("write m");
            writer.finish().expect("finish zip");
        }
        let zip_bytes = zip_buf.into_inner();
        let mut payload = Vec::new();
        payload.extend_from_slice(&0u32.to_le_bytes());
        #[allow(clippy::cast_possible_truncation)]
        payload.extend_from_slice(&(zip_bytes.len() as u32).to_le_bytes());
        payload.extend_from_slice(&zip_bytes);

        let mashup = DataMashup::parse(&payload).expect("parse DataMashup");
        assert!(
            mashup
                .section1_m
                .as_deref()
                .is_some_and(|s| s.contains("SharePoint.Tables"))
        );
    }
}
