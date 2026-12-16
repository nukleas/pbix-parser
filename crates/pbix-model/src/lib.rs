//! Pure-Rust Power BI semantic model, DAX, Power Query M, and upstream data source extractor.
//!
//! Designed for Power BI modernization workflows: extracts typed TMSCHEMA models,
//! `DataMashup` Power Query M scripts, and structured inventories of external
//! data sources (SharePoint sites/lists, SQL databases, files, REST/OData APIs)
//! without any C dependencies.
//!
//! # Examples
//!
//! ```
//! use pbix_model::{DataSourceKind, extract_sources_from_m};
//!
//! let m_script = r#"
//!     section Section1;
//!     shared Docs = SharePoint.Files("https://contoso.sharepoint.com/sites/Finance", [ApiVersion = 15]);
//! "#;
//!
//! let sources = extract_sources_from_m(m_script);
//! assert_eq!(sources.len(), 1);
//! assert_eq!(sources[0].kind, DataSourceKind::SharePoint);
//! assert_eq!(sources[0].arguments, vec!["https://contoso.sharepoint.com/sites/Finance"]);
//! ```

pub mod bim;
pub mod error;
pub mod mashup;
pub mod schema;
pub mod sources;
pub mod sqlite;
pub mod tmdl;
pub mod tmschema;
pub mod xldm_xml;

pub use bim::{BimModel, parse_bim_bytes, parse_bim_str};
pub use error::{Error, Result};
pub use mashup::DataMashup;
pub use schema::{Column, Hierarchy, Measure, Partition, Relationship, Role, SemanticModel, Table};
pub use sources::{DataSource, DataSourceKind, extract_sources_from_m};
pub use tmdl::{parse_tmdl_dir, parse_tmdl_files};
pub use tmschema::{
    ColumnStorageBinding, ExtractedMetadata, ModelExpression, SegmentMetaDescriptor,
    extract_from_sqlitedb,
};
pub use xldm_xml::extract_from_xldm_xml;
