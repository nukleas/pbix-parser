//! Format-agnostic intermediate representation (IR) for Power BI reports and dashboards.

use serde::{Deserialize, Serialize};

/// Source layout format discovered inside the Power BI artifact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReportFormat {
    /// Legacy single-file `Report/Layout` UTF-16LE JSON.
    LegacyLayout,
    /// Modern Power BI Enhanced Report Format (PBIR).
    Pbir,
}

/// Normalized dashboard report representation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// Underlying format from which this IR was extracted.
    pub format: ReportFormat,
    /// Report pages (tabs) in display order.
    pub pages: Vec<Page>,
    /// Theme name, if configured.
    pub theme_name: Option<String>,
}

/// A single report page (canvas).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page {
    /// Internal page identifier.
    pub id: String,
    /// Human-readable page tab title.
    pub display_name: String,
    /// Canvas width in pixels.
    pub width: f64,
    /// Canvas height in pixels.
    pub height: f64,
    /// Visual containers placed on this page.
    pub visuals: Vec<Visual>,
}

/// Position and size of a visual on a report page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct VisualBounds {
    /// Horizontal offset in pixels.
    pub x: f64,
    /// Vertical offset in pixels.
    pub y: f64,
    /// Visual width in pixels.
    pub width: f64,
    /// Visual height in pixels.
    pub height: f64,
}

/// A single visual widget on a report page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Visual {
    /// Visual container identifier, if present.
    pub id: Option<String>,
    /// Visual type name (e.g., `barChart`, `lineChart`, `card`, `slicer`, `pivotTable`).
    pub visual_type: String,
    /// Optional visual title text.
    pub title: Option<String>,
    /// Canvas geometry.
    pub bounds: VisualBounds,
    /// Referenced semantic fields (`Table.Column` or `Table.Measure`).
    pub referenced_fields: Vec<String>,
}
