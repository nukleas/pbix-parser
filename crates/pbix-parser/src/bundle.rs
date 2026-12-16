//! Open-source modernization extraction bundle produced from a Power BI artifact.

use pbix_model::{DataSource, ModelExpression, SemanticModel};
use pbix_report::Report;
use serde::{Deserialize, Serialize};

/// Open JSON-serializable extraction bundle for migrating Power BI projects to open-source stacks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModernizationBundle {
    /// Raw ZIP member names discovered in the package.
    pub entries: Vec<String>,
    /// Whether an embedded VertiPaq `DataModel` stream is present.
    pub has_data_model: bool,
    /// Structured upstream data source catalog (SharePoint, SQL, APIs, files).
    pub data_sources: Vec<DataSource>,
    /// Shared Power Query M expressions and parameters declared in the semantic model.
    #[serde(default)]
    pub expressions: Vec<ModelExpression>,
    /// Extracted Power Query M script (`Formulas/Section1.m`), if present.
    pub power_query_m: Option<String>,
    /// Normalized report layout IR (pages, visuals, field bindings).
    pub report: Option<Report>,
    /// Extracted semantic model metadata (tables, columns, measures, relationships, RLS).
    pub model: Option<SemanticModel>,
}
