# pbix-model

Pure-Rust Power BI semantic model, DAX, Power Query M, and upstream data source extractor:

- **Zero-FFI SQLite 3 reader** for `metadata.sqlitedb` (`TMSCHEMA` tables, columns, DAX measures, relationships, hierarchies, partitions, RLS roles, shared M expressions, and VertiPaq storage bindings)
- **`.pbit` / `model.bim`** JSON parser (`DataModelSchema`)
- **`.pbip` TMDL** directory parser (`database.tmdl`, `model.tmdl`, `tables/*.tmdl`, `relationships.tmdl`, `expressions.tmdl`, `roles/*.tmdl`)
- **PowerPivot `.xlsx`** `[MS-XLDM]` XML metadata extractor (`.cub.xml`, `.dim.xml`, `.tbl.xml`)
- **`DataMashup` (`[MS-QDEFF]`)** M script extractor and SharePoint / SQL / Snowflake / Databricks / OData / Web API data source cataloger

## License

Dual-licensed under `MIT OR Apache-2.0`. Part of the [`pbix-parser`](https://github.com/nukleas/pbix-parser) workspace.
