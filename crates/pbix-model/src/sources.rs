//! Upstream data source cataloger for Power BI modernization workflows.
//!
//! Scans Power Query M scripts to identify SharePoint sites/lists/folders,
//! relational databases (SQL Server, Postgres, Oracle, MySQL, Snowflake,
//! Databricks, BigQuery), file paths, and Web/OData APIs.

use serde::{Deserialize, Serialize};

/// Category of an upstream external data source referenced in Power Query M.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DataSourceKind {
    /// SharePoint Online / On-Premises (`SharePoint.Files`, `SharePoint.Contents`, `SharePoint.Tables`).
    SharePoint,
    /// Microsoft SQL Server / Azure SQL (`Sql.Database`, `Sql.Databases`).
    SqlServer,
    /// PostgreSQL (`PostgreSQL.Database`).
    PostgreSql,
    /// Oracle Database (`Oracle.Database`).
    Oracle,
    /// MySQL / MariaDB (`MySQL.Database`).
    MySql,
    /// Snowflake (`Snowflake.Databases`).
    Snowflake,
    /// Databricks (`Databricks.Catalogs`).
    Databricks,
    /// Google BigQuery (`GoogleBigQuery.Database`).
    BigQuery,
    /// OData feed (`OData.Feed`).
    OData,
    /// Generic HTTP / REST API (`Web.Contents`).
    WebApi,
    /// Local or network file / folder (`File.Contents`, `Folder.Files`, `Excel.Workbook`, `Csv.Document`).
    FileOrFolder,
    /// Azure Data Lake / Blob Storage (`AzureStorage.Blobs`, `AzureStorage.DataLake`).
    AzureStorage,
    /// ODBC / OLE DB legacy connection (`Odbc.DataSource`, `OleDb.DataSource`).
    OdbcOrOleDb,
}

/// A discovered upstream data source reference from Power Query M.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DataSource {
    /// Classified source kind.
    pub kind: DataSourceKind,
    /// Power Query M connector function matched (e.g., `SharePoint.Tables`).
    pub connector: String,
    /// Extracted literal string arguments (e.g., server, database, URL, path).
    pub arguments: Vec<String>,
}

const CONNECTOR_PATTERNS: &[(&str, DataSourceKind)] = &[
    ("SharePoint.Tables", DataSourceKind::SharePoint),
    ("SharePoint.Files", DataSourceKind::SharePoint),
    ("SharePoint.Contents", DataSourceKind::SharePoint),
    ("Sql.Database", DataSourceKind::SqlServer),
    ("Sql.Databases", DataSourceKind::SqlServer),
    ("PostgreSQL.Database", DataSourceKind::PostgreSql),
    ("Oracle.Database", DataSourceKind::Oracle),
    ("MySQL.Database", DataSourceKind::MySql),
    ("Snowflake.Databases", DataSourceKind::Snowflake),
    ("Databricks.Catalogs", DataSourceKind::Databricks),
    ("GoogleBigQuery.Database", DataSourceKind::BigQuery),
    ("OData.Feed", DataSourceKind::OData),
    ("Web.Contents", DataSourceKind::WebApi),
    ("File.Contents", DataSourceKind::FileOrFolder),
    ("Folder.Files", DataSourceKind::FileOrFolder),
    ("AzureStorage.Blobs", DataSourceKind::AzureStorage),
    ("AzureStorage.DataLake", DataSourceKind::AzureStorage),
    ("Odbc.DataSource", DataSourceKind::OdbcOrOleDb),
    ("OleDb.DataSource", DataSourceKind::OdbcOrOleDb),
];

/// Scans a Power Query M script and extracts structured upstream [`DataSource`] references.
#[must_use]
pub fn extract_sources_from_m(m_script: &str) -> Vec<DataSource> {
    let mut results = Vec::new();

    for &(connector, kind) in CONNECTOR_PATTERNS {
        let needle = format!("{connector}(");
        let mut search_start = 0;
        while let Some(rel_idx) = m_script[search_start..].find(&needle) {
            let call_start = search_start + rel_idx + needle.len();
            let arguments = parse_leading_string_args(&m_script[call_start..]);
            results.push(DataSource {
                kind,
                connector: connector.to_owned(),
                arguments,
            });
            search_start = call_start;
        }
    }

    results
}

/// Extracts top-level quoted M string literals from the argument list up to its matching `)`,
/// skipping nested `[...]` options records (e.g., `[Headers = ..., Content = ...]`).
fn parse_leading_string_args(after_open_paren: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut paren_depth = 1usize;
    let mut bracket_depth = 0usize;
    let mut chars = after_open_paren.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                let mut literal = String::new();
                while let Some(c) = chars.next() {
                    if c == '"' {
                        if chars.peek() == Some(&'"') {
                            chars.next();
                            literal.push('"');
                        } else {
                            break;
                        }
                    } else {
                        literal.push(c);
                    }
                }
                if paren_depth == 1 && bracket_depth == 0 {
                    args.push(literal);
                }
            }
            '(' => paren_depth += 1,
            ')' => {
                paren_depth -= 1;
                if paren_depth == 0 {
                    break;
                }
            }
            '[' => bracket_depth += 1,
            ']' => bracket_depth = bracket_depth.saturating_sub(1),
            _ => {}
        }
    }

    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_sharepoint_and_sql_sources() {
        let m = r#"
section Section1;
shared Docs = SharePoint.Files("https://contoso.sharepoint.com/sites/Finance", [ApiVersion = 15]);
shared Orders = Sql.Database("sql-prod.internal", "WarehouseDB");
"#;
        let sources = extract_sources_from_m(m);
        assert_eq!(sources.len(), 2);

        let sp = sources
            .iter()
            .find(|s| s.kind == DataSourceKind::SharePoint)
            .expect("SharePoint source");
        assert_eq!(sp.connector, "SharePoint.Files");
        assert_eq!(
            sp.arguments,
            vec!["https://contoso.sharepoint.com/sites/Finance"]
        );

        let sql = sources
            .iter()
            .find(|s| s.kind == DataSourceKind::SqlServer)
            .expect("SQL source");
        assert_eq!(sql.connector, "Sql.Database");
        assert_eq!(sql.arguments, vec!["sql-prod.internal", "WarehouseDB"]);
    }

    #[test]
    fn skips_nested_record_options_inside_web_contents() {
        let m = r#"
let
    Source = Web.Contents("https://api.contoso.com/v1/query", [Headers=[#"Content-Type"="application/json", Authorization="Bearer secret"], Content=Text.ToBinary("{}")])
in
    Source
"#;
        let sources = extract_sources_from_m(m);
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].kind, DataSourceKind::WebApi);
        assert_eq!(
            sources[0].arguments,
            vec!["https://api.contoso.com/v1/query"]
        );
    }
}
