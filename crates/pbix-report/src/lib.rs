//! Pure-Rust Power BI dashboard and report layout parser.
//!
//! Normalizes both legacy UTF-16LE `Report/Layout` JSON and modern PBIR
//! (`definition/pages/...`) into a single open, format-agnostic intermediate
//! representation ([`Report`]) for migrating dashboards to open-source BI or web apps.
//!
//! # Examples
//!
//! ```
//! use pbix_report::{ReportFormat, legacy::parse_legacy_layout};
//!
//! let layout = br#"{
//!     "sections": [{
//!         "name": "ReportSection1",
//!         "displayName": "Executive Summary",
//!         "width": 1280,
//!         "height": 720,
//!         "visualContainers": []
//!     }]
//! }"#;
//!
//! let report = parse_legacy_layout(layout)?;
//! assert_eq!(report.format, ReportFormat::LegacyLayout);
//! assert_eq!(report.pages.len(), 1);
//! assert_eq!(report.pages[0].display_name, "Executive Summary");
//! # Ok::<(), pbix_report::Error>(())
//! ```

pub mod error;
pub mod ir;
pub mod legacy;
pub mod pbir;

pub use error::{Error, Result};
pub use ir::{Page, Report, ReportFormat, Visual, VisualBounds};
