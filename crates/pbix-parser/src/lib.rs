//! Pure-Rust Power BI (`.pbix`, `.pbit`, `.pbip`, `.abf`) parser and modernization library.
//!
//! `pbix-parser` unifies the lower-level pure-Rust crates:
//! - [`xpress9`]: Pure-Rust XPress9 decompressor and `DataModel` framing
//! - [`ms_abf`]: MS-XLDM Analysis Services Backup Format archive reader
//! - [`vertipaq`]: VertiPaq columnar storage decoder
//! - [`pbix_model`]: Semantic model, Power Query M, and SharePoint/DB data source extractor
//! - [`pbix_report`]: Legacy `Report/Layout` and modern PBIR dashboard IR
//!
//! # Examples
//!
//! ```no_run
//! use pbix_parser::PbixPackage;
//!
//! let mut pkg = PbixPackage::open("report.pbix")?;
//! let bundle = pkg.export_bundle()?;
//! println!("Discovered {} external data sources", bundle.data_sources.len());
//!
//! if let Some(mut model) = pkg.open_data_model()? {
//!     for table_name in model.decodable_table_names() {
//!         let table = model.decode_table(&table_name)?;
//!         println!("{table_name}: {} rows x {} cols", table.row_count(), table.columns.len());
//!     }
//! }
//! # Ok::<(), pbix_parser::Error>(())
//! ```

#[cfg(feature = "arrow")]
pub mod arrow_export;
pub mod bundle;
pub mod container;
pub mod error;
pub mod model_loader;
pub mod pbip;

pub use ms_abf;
pub use pbix_model;
pub use pbix_report;
pub use vertipaq;
pub use xpress9;

#[cfg(feature = "arrow")]
pub use arrow_export::decoded_table_to_record_batch;
#[cfg(feature = "parquet")]
pub use arrow_export::write_table_parquet;
pub use bundle::ModernizationBundle;
pub use container::PbixPackage;
pub use error::{Error, Result};
pub use model_loader::LoadedDataModel;
pub use pbip::load_pbip_directory;
