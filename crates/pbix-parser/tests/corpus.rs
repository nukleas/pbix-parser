//! End-to-end pure-Rust integration tests across the local PBIX corpus.

use std::path::Path;

use pbix_parser::PbixPackage;
use pbix_parser::pbix_report::ReportFormat;
use pbix_parser::vertipaq::ColumnValues;

#[test]
fn parses_2026_pbir_and_decodes_vertipaq_tables() {
    let path = Path::new(
        "../../fixtures/corpus/microsoft/powerbi-desktop-samples/2026 Power BI Samples Revamp/Revenue Opportunities.pbix",
    );
    if !path.exists() {
        return;
    }
    let mut pkg = PbixPackage::open(path).expect("open PBIX");
    let report = pkg.report().expect("parse report").expect("PBIR present");
    assert_eq!(report.format, ReportFormat::Pbir);
    assert_eq!(report.pages.len(), 3);
    assert_eq!(report.pages[0].display_name, "Opportunity Overview");

    let mut dm = pkg
        .open_data_model()
        .expect("open DataModel")
        .expect("DataModel present");
    let account = dm.decode_table("Account").expect("decode Account");
    assert!(account.row_count() > 0);
    assert_eq!(account.columns.len(), 5);
}

#[test]
fn parses_adventure_works_dw_2020_and_decodes_sales_and_product() {
    let path = Path::new(
        "../../fixtures/corpus/microsoft/powerbi-desktop-samples/DAX/Adventure Works DW 2020.pbix",
    );
    if !path.exists() {
        return;
    }
    let mut pkg = PbixPackage::open(path).expect("open Adventure Works");
    let mut dm = pkg
        .open_data_model()
        .expect("open DataModel")
        .expect("DataModel present");

    let product = dm.decode_table("Product").expect("decode Product");
    assert_eq!(product.row_count(), 397);
    if let (_, ColumnValues::String(names)) = &product.columns[1] {
        assert_eq!(
            names.first().and_then(|o| o.as_deref()),
            Some("HL Road Frame - Black, 58")
        );
    }

    let sales = dm.decode_table("Sales").expect("decode Sales");
    assert_eq!(sales.row_count(), 121_253);

    // Column projection decodes only the requested subset in caller order.
    let projected = dm
        .decode_table_columns("Product", Some(&["Color", "Product"]))
        .expect("project Product columns");
    assert_eq!(projected.columns.len(), 2);
    assert_eq!(projected.columns[0].0, "Color");
    assert_eq!(projected.columns[1].0, "Product");
    assert_eq!(projected.row_count(), 397);

    // Unknown tables and columns return typed errors instead of empty tables.
    assert!(matches!(
        dm.decode_table("NonExistentTable"),
        Err(pbix_parser::Error::TableNotFound(_))
    ));
    assert!(matches!(
        dm.decode_table_columns("Product", Some(&["NonExistentColumn"])),
        Err(pbix_parser::Error::ColumnNotFound { .. })
    ));
}

#[test]
fn parses_uncompressed_abf_pbix_and_rls_and_multi_segment() {
    let samples = [
        "../../fixtures/corpus/microsoft/download-center/IT Spend Analysis Sample PBIX.pbix",
        "../../fixtures/corpus/pbixray/data/rls-sample-report.pbix",
        "../../fixtures/corpus/pbixray/data/abc.pbix",
        "../../fixtures/corpus/pbixray/data/Excalidraw.pbix",
        "../../fixtures/corpus/pbixray/data/3segment.pbix",
    ];
    for p in samples {
        let path = Path::new(p);
        if !path.exists() {
            continue;
        }
        let mut pkg = PbixPackage::open(path).expect("open PBIX");
        let mut dm = pkg
            .open_data_model()
            .expect("open DataModel")
            .expect("DataModel present");
        let tables = dm.decodable_table_names();
        assert!(!tables.is_empty(), "expected tables in {p}");
        let first = dm
            .decode_table(&tables[0])
            .unwrap_or_else(|e| panic!("failed to decode {} in {p}: {e}", tables[0]));
        assert!(
            !first.columns.is_empty(),
            "expected decoded columns for {} in {p}",
            tables[0]
        );
    }
}

#[test]
fn handles_pbit_and_live_connection_without_datamodel() {
    let samples = [
        "../../fixtures/corpus/microsoft/powerbi-desktop-samples/powerbi-service-samples/COVID-19 US Tracking Sample.pbit",
        "../../fixtures/corpus/pbixray/data/live-connection-ssas.pbix",
        "../../fixtures/corpus/pbixray/data/live-connection-pbiservice.pbix",
    ];
    for p in samples {
        let path = Path::new(p);
        if !path.exists() {
            continue;
        }
        let mut pkg = PbixPackage::open(path).expect("open package");
        assert!(
            pkg.open_data_model().expect("check DataModel").is_none(),
            "expected no embedded DataModel in {p}"
        );
        let bundle = pkg.export_bundle().expect("export bundle");
        assert!(bundle.entries.iter().any(|e| e == "Version"));
    }
}

#[test]
fn parses_pbit_datamodelschema_and_pbip_tmdl_and_powerpivot_xlsx() {
    // 1. .pbit with DataModelSchema
    let template_path = Path::new(
        "../../fixtures/corpus/microsoft/powerbi-desktop-samples/powerbi-service-samples/COVID-19 US Tracking Sample.pbit",
    );
    if template_path.exists() {
        let mut pkg = PbixPackage::open(template_path).expect("open .pbit");
        let bundle = pkg.export_bundle().expect("export .pbit bundle");
        let model = bundle.model.expect("DataModelSchema parsed");
        assert!(!model.tables.is_empty(), "expected tables in .pbit");
        println!(
            ".pbit: {} tables, {} relationships, {} sources",
            model.tables.len(),
            model.relationships.len(),
            bundle.data_sources.len()
        );
    }

    // 2. .pbip directory (TMDL + PBIR)
    let project_dir = Path::new("../../fixtures/corpus/pbip/pbip-documenter/samples");
    if project_dir.exists() {
        let bundle = pbix_parser::load_pbip_directory(project_dir).expect("load .pbip");
        let model = bundle.model.expect("TMDL model parsed");
        assert_eq!(model.tables.len(), 4);
        assert_eq!(model.relationships.len(), 3);
        assert_eq!(model.roles.len(), 1);
        let report = bundle.report.expect("PBIR report parsed");
        assert_eq!(report.format, ReportFormat::Pbir);
        assert_eq!(report.pages.len(), 1);
        println!(
            ".pbip: {} tables, {} rels, {} roles, {} sources, {} report pages",
            model.tables.len(),
            model.relationships.len(),
            model.roles.len(),
            bundle.data_sources.len(),
            report.pages.len()
        );
    }

    // 3. PowerPivot .xlsx embedded VertiPaq model
    let xlsx = Path::new(
        "../../fixtures/corpus/microsoft/powerbi-desktop-samples/powerbi-service-samples/Opportunity Tracking Sample no PV.xlsx",
    );
    if xlsx.exists() {
        let mut pkg = PbixPackage::open(xlsx).expect("open PowerPivot .xlsx");
        let mut dm = pkg
            .open_data_model()
            .expect("open xl/model/item.data")
            .expect("embedded PowerPivot model");
        let tables = dm.decodable_table_names();
        assert!(!tables.is_empty(), "expected PowerPivot tables");
        let first = dm
            .decode_table(&tables[0])
            .expect("decode first PowerPivot table");
        assert!(first.row_count() > 0);
        println!(
            "PowerPivot .xlsx: {} tables, first table '{}' has {} rows x {} cols",
            tables.len(),
            first.name,
            first.row_count(),
            first.columns.len()
        );
    }
}

#[cfg(feature = "parquet")]
#[test]
fn exports_adventure_works_product_to_valid_parquet() {
    let path = Path::new(
        "../../fixtures/corpus/microsoft/powerbi-desktop-samples/DAX/Adventure Works DW 2020.pbix",
    );
    if !path.exists() {
        return;
    }
    let mut pkg = PbixPackage::open(path).expect("open Adventure Works");
    let mut dm = pkg
        .open_data_model()
        .expect("open DataModel")
        .expect("DataModel present");
    let product = dm.decode_table("Product").expect("decode Product");

    let mut parquet_buf = Vec::new();
    pbix_parser::write_table_parquet(&product, &mut parquet_buf).expect("write Parquet");
    assert!(parquet_buf.starts_with(b"PAR1"), "Parquet header magic");
    assert!(parquet_buf.ends_with(b"PAR1"), "Parquet footer magic");
    assert!(parquet_buf.len() > 1000);
}

#[test]
fn parses_bare_pbip_layout_and_preserves_calculated_tables() {
    // 1. Direct .pbip file with SemanticModel/ and Report/ directories.
    let pbip_file = Path::new(
        "../../fixtures/corpus/pbip/fabric-as-engine/FabricASEngineAnalytics/src/FabricASEngineAnalytics.pbip",
    );
    assert!(
        !pbip_file.exists() || {
            let bundle = pbix_parser::load_pbip_directory(pbip_file).expect("load .pbip file");
            let model = bundle.model.expect("TMDL semantic model");
            assert_eq!(model.tables.len(), 5);
            let measure_count: usize = model.tables.iter().map(|t| t.measures.len()).sum();
            assert_eq!(measure_count, 117);
            assert!(
                model
                    .relationships
                    .iter()
                    .all(|r| r.cardinality.contains("To")
                        && r.cardinality.starts_with(['M', 'O', 'N'])),
                "expected normalized PascalCase relationship cardinality"
            );
            let report = bundle.report.expect("PBIR-Legacy report.json");
            assert_eq!(report.format, ReportFormat::LegacyLayout);
            assert_eq!(report.pages.len(), 4);
            assert!(
                !bundle.expressions.is_empty(),
                "expected shared TMDL expressions in ModernizationBundle"
            );
            assert!(
                bundle
                    .data_sources
                    .iter()
                    .all(|s| !s.arguments.iter().any(|a| a.contains("application/json"))),
                "options record strings must not leak into connector arguments"
            );
            true
        }
    );

    // 2. Calculated/measure tables with non-zero SystemFlags must be retained in TMSCHEMA.
    let rls = Path::new("../../fixtures/corpus/pbixray/data/rls-sample-report.pbix");
    if rls.exists() {
        let mut pkg = PbixPackage::open(rls).expect("open rls-sample-report");
        let bundle = pkg.export_bundle().expect("export bundle");
        let model = bundle.model.expect("semantic model");
        let names: Vec<&str> = model.tables.iter().map(|t| t.name.as_str()).collect();
        assert!(names.contains(&"_Measures"), "missing _Measures: {names:?}");
        assert!(names.contains(&"DateTable"), "missing DateTable: {names:?}");
    }
}
