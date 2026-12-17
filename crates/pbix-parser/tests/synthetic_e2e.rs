//! Self-contained, zero-fixture end-to-end integration test for CI.
//!
//! Constructs a complete synthetic `.pbix` archive in memory (`DataMashup` M +
//! `Report/Layout` UTF-16LE JSON + `DataModel` ABF archive + MS-XLDM XML schema +
//! VertiPaq string/integer dictionaries + RLE `.idf` segments) and verifies
//! end-to-end decoding, source extraction, report IR, column projection, and Parquet export.

use std::fmt::Write as _;
use std::io::{Cursor, Write};

use pbix_parser::PbixPackage;
use pbix_parser::pbix_model::DataSourceKind;
use pbix_parser::pbix_report::ReportFormat;
use pbix_parser::vertipaq::ColumnValues;
use zip::write::SimpleFileOptions;

type BoxResult<T> = Result<T, Box<dyn std::error::Error>>;

fn utf16le_bytes(s: &str, with_bom: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 2 + 2);
    if with_bom {
        out.extend_from_slice(&[0xFF, 0xFE]);
    }
    for u in s.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

fn build_string_dictionary(strings: &[&str]) -> BoxResult<Vec<u8>> {
    let mut joined = String::new();
    let mut longest = 0usize;
    for s in strings {
        longest = longest.max(s.encode_utf16().count());
        joined.push_str(s);
        joined.push('\0');
    }
    let utf16 = utf16le_bytes(&joined, false);
    let used_chars = (utf16.len() / 2) as u64;
    let alloc_size = utf16.len() as u64;

    let mut out = Vec::new();
    out.extend_from_slice(&2i32.to_le_bytes()); // xm_type_string
    out.extend_from_slice(&[0u8; 24]); // HashInfo
    out.extend_from_slice(&i64::try_from(strings.len())?.to_le_bytes());
    out.push(0u8); // f_store_compressed = false
    out.extend_from_slice(&i64::try_from(longest)?.to_le_bytes());
    out.extend_from_slice(&1i64.to_le_bytes()); // page_count = 1

    // Page 0 header
    out.extend_from_slice(&0u64.to_le_bytes()); // page_mask
    out.push(0u8); // page_contains_nulls
    out.extend_from_slice(&0u64.to_le_bytes()); // page_start_index
    out.extend_from_slice(&(strings.len() as u64).to_le_bytes());
    out.push(0u8); // page_compressed = false
    out.extend_from_slice(&[0xDD, 0xCC, 0xBB, 0xAA]); // STRING_STORE_BEGIN
    out.extend_from_slice(&0u64.to_le_bytes()); // remaining
    out.extend_from_slice(&used_chars.to_le_bytes());
    out.extend_from_slice(&alloc_size.to_le_bytes());
    out.extend_from_slice(&utf16);
    out.extend_from_slice(&[0xCD, 0xAB, 0xCD, 0xAB]); // STRING_STORE_END

    // Empty record handles vector (uncompressed page)
    out.extend_from_slice(&0u64.to_le_bytes());
    out.extend_from_slice(&8u32.to_le_bytes());
    Ok(out)
}

fn build_int32_dictionary(values: &[i32]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0i32.to_le_bytes()); // xm_type_long
    out.extend_from_slice(&[0u8; 24]); // HashInfo
    out.extend_from_slice(&(values.len() as u64).to_le_bytes());
    out.extend_from_slice(&4u32.to_le_bytes()); // elem_size = 4
    for &v in values {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

fn build_rle_idf(runs: &[(u32, u32)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(runs.len() as u64).to_le_bytes());
    for &(data_id, repeat) in runs {
        out.extend_from_slice(&data_id.to_le_bytes());
        out.extend_from_slice(&repeat.to_le_bytes());
    }
    out.extend_from_slice(&0u64.to_le_bytes()); // 0 bit-packed words
    out
}

fn build_synthetic_abf() -> BoxResult<Vec<u8>> {
    let cub_xml = br"<Cube><Dimensions><Dimension><DimensionID>Sales_1</DimensionID><Name>Sales</Name><Visible>true</Visible></Dimension></Dimensions></Cube>".to_vec();
    let dim_xml = br"<Dimension><Attributes><Attribute><ID>Region</ID><Name>Region</Name><KeyColumns><KeyColumn><DataType>WChar</DataType></KeyColumn></KeyColumns></Attribute><Attribute><ID>Amount</ID><Name>Amount</Name><KeyColumns><KeyColumn><DataType>BigInt</DataType></KeyColumn></KeyColumns></Attribute></Attributes></Dimension>".to_vec();
    let tbl_xml = br#"<XMObject><Collections><Collection><Name>Columns</Name><XMObject class="XMRawColumn" name="Region"><DataObjects><DataObject><XMObject class="XMHashDataDictionary" name="Sales.Region.dictionary"/></DataObject><DataObject><XMObject class="XMRawColumnPartitionDataObject" name="Sales.Region.idf"/></DataObject></DataObjects><Collections><Collection><Name>Segments</Name><XMObject class="XMColumnSegment"><Properties><Records>3</Records></Properties><Members><Member><Name>ColumnSegmentStats</Name><XMObject><Properties><HasNulls>false</HasNulls></Properties></XMObject></Member></Members></XMObject></Collection></Collections></XMObject><XMObject class="XMRawColumn" name="Amount"><DataObjects><DataObject><XMObject class="XMHashDataDictionary" name="Sales.Amount.dictionary"/></DataObject><DataObject><XMObject class="XMRawColumnPartitionDataObject" name="Sales.Amount.idf"/></DataObject></DataObjects><Collections><Collection><Name>Segments</Name><XMObject class="XMColumnSegment"><Properties><Records>3</Records></Properties><Members><Member><Name>ColumnSegmentStats</Name><XMObject><Properties><HasNulls>false</HasNulls></Properties></XMObject></Member></Members></XMObject></Collection></Collections></XMObject></Collection></Collections></XMObject>"#.to_vec();

    let region_dict = build_string_dictionary(&["East", "West"])?;
    let amount_dict = build_int32_dictionary(&[100, 250]);
    let region_idf = build_rle_idf(&[(3, 2), (4, 1)]);
    let amount_idf = build_rle_idf(&[(3, 1), (4, 2)]);

    let virtual_files: Vec<(&str, &str, Vec<u8>)> = vec![
        ("Model.0.cub.xml", "s_cub", cub_xml),
        ("Sales_1.0.dim.xml", "s_dim", dim_xml),
        ("Sales_1.0.tbl.xml", "s_tbl", tbl_xml),
        ("Sales.Region.dictionary", "s_rdict", region_dict),
        ("Sales.Region.idf", "s_ridf", region_idf),
        ("Sales.Amount.dictionary", "s_adict", amount_dict),
        ("Sales.Amount.idf", "s_aidf", amount_idf),
    ];

    let mut stream = vec![0u8; 4096];
    let mut vdir_entries = Vec::new();
    let mut blog_xml = String::from(
        "<BackupLog><FileGroups><FileGroup/><FileGroup><PersistLocationPath>C:\\db</PersistLocationPath><FileList>",
    );

    for (rel_path, storage_key, payload) in &virtual_files {
        let offset = stream.len() as u64;
        let size = payload.len() as u64;
        stream.extend_from_slice(payload);
        vdir_entries.push(((*storage_key).to_owned(), offset, size));
        write!(
            blog_xml,
            "<BackupFile><Path>C:\\db\\{rel_path}</Path><StoragePath>{storage_key}</StoragePath><Size>{size}</Size></BackupFile>"
        )?;
    }
    blog_xml.push_str("</FileList></FileGroup></FileGroups></BackupLog>");

    let blog_bytes = utf16le_bytes(&blog_xml, true);
    let blog_offset = stream.len() as u64;
    let blog_size = blog_bytes.len() as u64;
    stream.extend_from_slice(&blog_bytes);
    vdir_entries.push(("BackupLog".to_owned(), blog_offset, blog_size));

    let mut vdir_xml = String::from("<VirtualDirectory><BackupFiles>");
    for (spath, offset, size) in &vdir_entries {
        write!(
            vdir_xml,
            "<BackupFile><Path>{spath}</Path><Size>{size}</Size><m_cbOffsetHeader>{offset}</m_cbOffsetHeader></BackupFile>"
        )?;
    }
    vdir_xml.push_str("</BackupFiles></VirtualDirectory>");

    let vdir_bytes = vdir_xml.into_bytes();
    let vdir_offset = stream.len() as u64;
    let vdir_size = vdir_bytes.len() as u64;
    stream.extend_from_slice(&vdir_bytes);

    let sig = utf16le_bytes("STREAM_STORAGE_SIGNATURE_)!@#$%^&*(", true);
    stream[..sig.len()].copy_from_slice(&sig);
    let hdr_xml = format!(
        "<BackupLogHeader><ApplyCompression>false</ApplyCompression><ErrorCode>false</ErrorCode><m_cbOffsetHeader>{vdir_offset}</m_cbOffsetHeader><DataSize>{vdir_size}</DataSize><Files>{}</Files></BackupLogHeader>",
        virtual_files.len()
    );
    let hdr_bytes = utf16le_bytes(&hdr_xml, false);
    stream[72..72 + hdr_bytes.len()].copy_from_slice(&hdr_bytes);

    Ok(stream)
}

fn build_synthetic_mashup() -> BoxResult<Vec<u8>> {
    let mut inner_zip = Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut inner_zip);
        zw.start_file("Formulas/Section1.m", SimpleFileOptions::default())?;
        zw.write_all(
            br#"section Section1;
shared Sales = Sql.Database("warehouse.internal", "AnalyticsDB");
shared Docs = SharePoint.Files("https://contoso.sharepoint.com/sites/BI", [ApiVersion = 15]);
"#,
        )?;
        zw.finish()?;
    }
    let zip_bytes = inner_zip.into_inner();
    let mut qdeff = Vec::with_capacity(8 + zip_bytes.len());
    qdeff.extend_from_slice(&0u32.to_le_bytes());
    qdeff.extend_from_slice(&u32::try_from(zip_bytes.len())?.to_le_bytes());
    qdeff.extend_from_slice(&zip_bytes);
    Ok(qdeff)
}

fn build_synthetic_pbix() -> BoxResult<Vec<u8>> {
    let layout_json = r#"{
        "sections": [{
            "name": "ReportSection1",
            "displayName": "Sales Overview",
            "width": 1280,
            "height": 720,
            "visualContainers": [{
                "x": 16,
                "y": 32,
                "width": 600,
                "height": 400,
                "config": "{\"name\":\"vis1\",\"singleVisual\":{\"visualType\":\"columnChart\",\"projections\":{\"Y\":[{\"queryRef\":\"Sales.Amount\"}]},\"vcObjects\":{\"title\":[{\"properties\":{\"text\":{\"expr\":{\"Literal\":{\"Value\":\"'Regional Revenue'\"}}}}}]}}}"
            }]
        }]
    }"#;

    let mut outer = Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut outer);
        zw.start_file("Version", SimpleFileOptions::default())?;
        zw.write_all(&utf16le_bytes("1.31", false))?;

        zw.start_file("DataMashup", SimpleFileOptions::default())?;
        zw.write_all(&build_synthetic_mashup()?)?;

        zw.start_file("Report/Layout", SimpleFileOptions::default())?;
        zw.write_all(&utf16le_bytes(layout_json, false))?;

        zw.start_file("DataModel", SimpleFileOptions::default())?;
        zw.write_all(&build_synthetic_abf()?)?;

        zw.finish()?;
    }
    Ok(outer.into_inner())
}

#[test]
fn synthetic_pbix_end_to_end_pipeline() {
    let pbix_bytes = build_synthetic_pbix().expect("build synthetic PBIX");
    let mut pkg = PbixPackage::from_reader(Cursor::new(pbix_bytes)).expect("open synthetic PBIX");

    let (bundle, loaded_dm) = pkg
        .export_bundle_with_model()
        .expect("export bundle with model");
    assert!(bundle.has_data_model);
    assert_eq!(bundle.data_sources.len(), 2);
    assert!(bundle.data_sources.iter().any(|s| {
        s.kind == DataSourceKind::SqlServer && s.arguments == ["warehouse.internal", "AnalyticsDB"]
    }));
    assert!(
        bundle
            .data_sources
            .iter()
            .any(|s| s.kind == DataSourceKind::SharePoint)
    );

    let report = bundle.report.expect("report IR");
    assert_eq!(report.format, ReportFormat::LegacyLayout);
    assert_eq!(report.pages.len(), 1);
    assert_eq!(report.pages[0].display_name, "Sales Overview");
    assert_eq!(
        report.pages[0].visuals[0].title.as_deref(),
        Some("Regional Revenue")
    );
    assert_eq!(
        report.pages[0].visuals[0].referenced_fields,
        vec!["Sales.Amount"]
    );

    let model = bundle.model.expect("semantic model");
    assert_eq!(model.tables.len(), 1);
    assert_eq!(model.tables[0].name, "Sales");
    assert_eq!(model.tables[0].columns.len(), 2);

    let mut dm = loaded_dm.expect("loaded DataModel");
    let table = dm.decode_table("Sales").expect("decode Sales");
    assert_eq!(table.row_count(), 3);
    assert_eq!(
        table.columns[0],
        (
            "Region".to_owned(),
            ColumnValues::String(vec![
                Some("East".to_owned()),
                Some("East".to_owned()),
                Some("West".to_owned()),
            ])
        )
    );
    assert_eq!(
        table.columns[1],
        (
            "Amount".to_owned(),
            ColumnValues::Int64(vec![Some(100), Some(250), Some(250)])
        )
    );

    let projected = dm
        .decode_table_columns("Sales", Some(&["Amount"]))
        .expect("project Amount");
    assert_eq!(projected.columns.len(), 1);
    assert_eq!(projected.columns[0].0, "Amount");

    #[cfg(feature = "parquet")]
    {
        let mut parquet_bytes = Vec::new();
        pbix_parser::write_table_parquet(&table, &mut parquet_bytes).expect("export Parquet");
        assert!(parquet_bytes.starts_with(b"PAR1"));
        assert!(parquet_bytes.ends_with(b"PAR1"));
    }
}
