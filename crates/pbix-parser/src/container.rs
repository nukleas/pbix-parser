//! `.pbix` / `.pbit` / `.xlsx` ZIP/OPC container reader.

use std::collections::HashMap;
use std::fmt;
use std::fs::File;
use std::io::{Read, Seek};
use std::path::Path;

use pbix_model::{DataMashup, DataSource, extract_sources_from_m};
use pbix_report::Report;
use zip::ZipArchive;

use crate::bundle::ModernizationBundle;
use crate::error::{Error, Result};
use crate::model_loader::LoadedDataModel;

/// An opened `.pbix`, `.pbit`, or PowerPivot `.xlsx` ZIP/OPC package.
pub struct PbixPackage<R: Read + Seek> {
    archive: ZipArchive<R>,
    max_entry_bytes: u64,
}

impl<R: Read + Seek> fmt::Debug for PbixPackage<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PbixPackage")
            .field("entry_count", &self.archive.len())
            .finish_non_exhaustive()
    }
}

impl PbixPackage<File> {
    /// Opens a `.pbix`, `.pbit`, or `.xlsx` file from disk.
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self> {
        let file = File::open(path)?;
        Self::from_reader(file)
    }
}

impl<R: Read + Seek> PbixPackage<R> {
    /// Default safety ceiling (512 MiB) for a single decompressed ZIP member.
    pub const DEFAULT_MAX_ENTRY_BYTES: u64 = 512 * 1024 * 1024;

    /// Wraps any seekable reader containing a `.pbix` or `.pbit` ZIP archive.
    pub fn from_reader(reader: R) -> Result<Self> {
        let archive = ZipArchive::new(reader)?;
        Ok(Self {
            archive,
            max_entry_bytes: Self::DEFAULT_MAX_ENTRY_BYTES,
        })
    }

    /// Configures the maximum permitted uncompressed byte size for a single ZIP member.
    #[must_use]
    pub const fn with_max_entry_bytes(mut self, max_entry_bytes: u64) -> Self {
        self.max_entry_bytes = max_entry_bytes;
        self
    }

    /// Lists all member entry names in the `.pbix` / `.pbit` container.
    pub fn entry_names(&self) -> Result<Vec<String>> {
        self.archive
            .file_names()
            .map(|res| res.map(std::borrow::Cow::into_owned).map_err(Into::into))
            .collect()
    }

    /// Reads a raw entry by exact path if it exists in the container, enforcing `max_entry_bytes`.
    pub fn read_entry(&mut self, name: &str) -> Result<Option<Vec<u8>>> {
        let limit = self.max_entry_bytes;
        match self.archive.by_name(name) {
            Ok(file) => {
                let mut buf = Vec::new();
                let n = file.take(limit.saturating_add(1)).read_to_end(&mut buf)?;
                if n as u64 > limit {
                    return Err(Error::EntryTooLarge {
                        name: name.to_owned(),
                        limit,
                    });
                }
                Ok(Some(buf))
            }
            Err(zip::result::ZipError::FileNotFound) => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    /// Decompresses and opens the embedded `DataModel` (or `xl/model/item.data` for `.xlsx`),
    /// returning `Ok(None)` if this package has no embedded VertiPaq model (e.g., `.pbit` or live connection).
    pub fn open_data_model(&mut self) -> Result<Option<LoadedDataModel>> {
        if let Some(bytes) = self.read_entry("DataModel")? {
            return Ok(Some(LoadedDataModel::from_stream_bytes(&bytes)?));
        }
        if let Some(bytes) = self.read_entry("xl/model/item.data")? {
            return Ok(Some(LoadedDataModel::from_stream_bytes(&bytes)?));
        }
        Ok(None)
    }

    /// Extracts and parses `DataMashup` (Power Query M scripts), if present.
    pub fn data_mashup(&mut self) -> Result<Option<DataMashup>> {
        let Some(bytes) = self.read_entry("DataMashup")? else {
            return Ok(None);
        };
        Ok(Some(DataMashup::parse(&bytes)?))
    }

    /// Extracts upstream data source references (SharePoint, SQL, APIs, files) from `DataMashup`.
    pub fn data_sources(&mut self) -> Result<Vec<DataSource>> {
        let mut sources = Vec::new();
        if let Some(mashup) = self.data_mashup()?
            && let Some(m) = mashup.section1_m.as_deref()
        {
            sources.extend(extract_sources_from_m(m));
        }
        if let Some(dm) = self.open_data_model()? {
            for src in dm.partition_data_sources() {
                if !sources.contains(&src) {
                    sources.push(src);
                }
            }
        }
        Ok(sources)
    }

    /// Extracts and parses the report layout — automatically supporting both
    /// legacy `Report/Layout` UTF-16LE JSON and modern embedded PBIR (`Report/definition/...`).
    pub fn report(&mut self) -> Result<Option<Report>> {
        if let Some(bytes) = self.read_entry("Report/Layout")? {
            return Ok(Some(pbix_report::legacy::parse_legacy_layout(&bytes)?));
        }

        let entries = self.entry_names()?;
        let pbir_paths: Vec<String> = entries
            .into_iter()
            .filter(|e| {
                e.starts_with("Report/definition/")
                    && Path::new(e)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
            })
            .collect();
        if pbir_paths.is_empty() {
            return Ok(None);
        }

        let mut pbir_map = HashMap::with_capacity(pbir_paths.len());
        for path in pbir_paths {
            if let Some(bytes) = self.read_entry(&path)? {
                pbir_map.insert(path, bytes);
            }
        }
        Ok(Some(pbix_report::pbir::parse_pbir_entries(&pbir_map)?))
    }

    /// Produces a structured [`ModernizationBundle`] summarizing everything extracted
    /// (entries, data sources, Power Query M, normalized report IR, and semantic model).
    pub fn export_bundle(&mut self) -> Result<ModernizationBundle> {
        let (bundle, _) = self.export_bundle_with_model()?;
        Ok(bundle)
    }

    /// Produces both a [`ModernizationBundle`] and the already-opened [`LoadedDataModel`]
    /// (when present) in a single `DataModel` decompression pass.
    pub fn export_bundle_with_model(
        &mut self,
    ) -> Result<(ModernizationBundle, Option<LoadedDataModel>)> {
        let entries = self.entry_names()?;
        let has_data_model = entries
            .iter()
            .any(|e| e == "DataModel" || e == "xl/model/item.data");
        let mashup = self.data_mashup()?;
        let mut data_sources = mashup
            .as_ref()
            .and_then(|m| m.section1_m.as_deref())
            .map(extract_sources_from_m)
            .unwrap_or_default();
        let report = self.report()?;
        let loaded_dm = self.open_data_model()?;
        let (model, expressions) = if let Some(ref dm) = loaded_dm {
            for src in dm.partition_data_sources() {
                if !data_sources.contains(&src) {
                    data_sources.push(src);
                }
            }
            (Some(dm.model().clone()), dm.expressions().to_vec())
        } else if let Some(schema_bytes) = self.read_entry("DataModelSchema")? {
            let bim = pbix_model::parse_bim_bytes(&schema_bytes)?;
            for table in &bim.model.tables {
                for part in &table.partitions {
                    for src in extract_sources_from_m(&part.expression) {
                        if !data_sources.contains(&src) {
                            data_sources.push(src);
                        }
                    }
                }
            }
            for expr in &bim.expressions {
                for src in extract_sources_from_m(&expr.expression) {
                    if !data_sources.contains(&src) {
                        data_sources.push(src);
                    }
                }
            }
            (Some(bim.model), bim.expressions)
        } else {
            (None, Vec::new())
        };

        let bundle = ModernizationBundle {
            entries,
            has_data_model,
            data_sources,
            expressions,
            power_query_m: mashup.and_then(|m| m.section1_m),
            report,
            model,
        };
        Ok((bundle, loaded_dm))
    }
}
