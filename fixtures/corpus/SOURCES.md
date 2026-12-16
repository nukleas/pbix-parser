# Parser test corpus

Local snapshot for `pbix-parser`. About 527 MB. Binaries stay untracked
(`fixtures/corpus/**` in `.gitignore`, plus `*.pbix` / `*.pbit` / `*.abf` /
`*.vpax` anywhere). This file is the only piece meant to be committed.

Every `.pbix`, `.pbit`, and `.xlsx` below was opened as a ZIP and checked.
`.abf` files were checked by header. Nothing here was saved by a bot bypass;
GitHub clones and `download.microsoft.com` both returned real archives.

## Start here

| Goal | File |
| --- | --- |
| Small modern PBIX (package `1.32`, PBIR inside the zip, `DataModel`) | `microsoft/powerbi-desktop-samples/2026 Power BI Samples Revamp/Revenue Opportunities.pbix` (246 KB) |
| Classic `Report/Layout` plus a real model (package `1.31`) | `microsoft/powerbi-desktop-samples/DAX/Adventure Works DW 2020.pbix` |
| Same model, older bytes (package `1.28`) | `pbixray/data/Adventure Works DW 2020.pbix` |
| Analysis Services `.abf` (`STREAM_` header) | `pbixray/data/Adventure Works Internet Sales Database.abf` |
| XPress9 framing | `pbixray/data/cache.abf` (UTF-16 preamble: "This backup was created using XPress9 compression.") and `pbixray/data/output/DataModel.abf` next to `DataModel_uncompressed.abf` |
| Embedded model in `.xlsx` (`xl/model/item.data`) | `microsoft/powerbi-desktop-samples/powerbi-service-samples/Opportunity Tracking Sample no PV.xlsx` |
| Workbook with no model (negative test) | `microsoft/powerbi-desktop-samples/AdventureWorks Sales Sample/AdventureWorks Sales.xlsx` |
| Template, no `DataModel` | `microsoft/powerbi-desktop-samples/powerbi-service-samples/COVID-19 US Tracking Sample.pbit` |
| Live connection, no VertiPaq | `pbixray/data/live-connection-ssas.pbix`, `pbixray/data/live-connection-pbiservice.pbix` |
| Multi-segment / wide type mix | `pbixray/data/3segment.pbix` (37 MB), `pbixray/data/Mix.pbix` (44 MB), `pbixray/data/5M.pbix` (23 MB) |
| PBIR + TMDL project (no binary model) | `pbip/pbip-documenter/samples/SampleProject.Report` and `SampleProject.SemanticModel` |
| Real Microsoft PBIP (TMDL + `definition.pbir` + legacy `report.json`) | `pbip/fabric-as-engine/FabricASEngineAnalytics/src` |

Package `Version` strings in the corpus run from `1.4` (`old-schema17-DataTable.pbix`) through `1.32` (the 2026 refresh).

## microsoft/powerbi-desktop-samples

[microsoft/powerbi-desktop-samples](https://github.com/microsoft/powerbi-desktop-samples) (MIT).

Checked out:

- `2026 Power BI Samples Revamp/` — eight refreshed reports. ZIP members are `Report/definition/**` (PBIR) plus `DataModel`. There is no legacy `Report/Layout`.
- `Monthly Desktop Blog Samples/` — Desktop builds from 2018 through 2020. `2018SU09 Blog Demo - September.pbix` and `2018SU09 Blog Demo - September - New Format.pbix` both report package `1.15`; the format change is inside the model.
- `Sample Reports/`, `powerbi-service-samples/`, `AdventureWorks Sales Sample/`, `Power BI Visuals report/`, `Performance Analyzer/`.
- `DAX/Adventure Works DW 2020.pbix` only. The `.bak` and `.bacpac` beside it in upstream are SQL Server backups and were not downloaded.
- `item-schemas/` — JSON schemas for `.pbip`, `.pbir`, and dataset items.
- `powerbi-service-samples/*-no-PV.xlsx` — embedded models (`xl/model/item.data`). PBIXRay treats these as Power Pivot containers.
- `AdventureWorks Sales.xlsx` and `Monthly Desktop Blog Samples/2019/customerfeedback.xlsx` — plain workbooks, no `xl/model`.

`new-power-bi-service-samples/` matches `powerbi-service-samples/` except one `Store Sales.pbix` size, so it was skipped. `Report Theme JSON Schema/` (44 MB of theme JSON) was skipped.

## microsoft/download-center

Classic service samples linked from [Power BI samples](https://learn.microsoft.com/en-us/power-bi/create-reports/sample-datasets). Six of the eight CDN files are byte-identical to `pbixray/data/old-*.pbix` and were not stored twice. The two that are not in the other trees:

- `IT Spend Analysis Sample PBIX.pbix`
- `Opportunity Analysis Sample PBIX.pbix`

## pbixray/data

[Hugoberry/pbixray](https://github.com/Hugoberry/pbixray) `data/` (MIT). This is the fixture set to diff against.

Edge files beyond the Microsoft duplicates:

- `abc.pbix`, `Excalidraw.pbix` — tiny models
- `directquery-parameters.pbix`, `empty-schema-calc-only.pbix`
- `live-connection-pbiservice.pbix`, `live-connection-ssas.pbix` — mashup and layout, no `DataModel`
- `rls-sample-report.pbix`, `ols-sample-report.pbix`
- `old-schema17-DataTable.pbix` — package `1.4`
- `3segment.pbix`, `5M.pbix`, `Mix.pbix`
- `Adventure Works Internet Sales Database.abf` — `STREAM_` header
- `cache.abf` — XPress9 preamble, then compressed bytes
- `output/DataModel.abf` and `output/DataModel_uncompressed.abf`
- `output/metadata.sqlitedb` plus `blog.sqlitedb`, `work.sqlitedb`, and `sales.sqlitedb`
- `padded-dictionary-page.dictionary` — raw dictionary page
- `null_data_id.xlsx` — small Power Pivot workbook
- `xlsx/VertiPaq_*/` — already-extracted VertiPaq database (`.idf`, `.dictionary`, `.hidx`, `.tbl.xml`) plus `BackupLog.xml` and `VirtualDirectory.xml`
- `old-*-Sample-PBIX.pbix` — the older service samples (package `1.11` and up)

`data/work.pbix` was dropped; it was a byte copy of `Adventure Works DW 2020.pbix`.

## pbip/

- `pbip-documenter/samples/` from [JonathanJihwanKim/pbip-documenter](https://github.com/JonathanJihwanKim/pbip-documenter) (MIT). Small synthetic report (`definition.pbir`, page and visual JSON) and semantic model (TMDL tables, relationships, a role). No VertiPaq data.
- `fabric-as-engine/FabricASEngineAnalytics/` from [microsoft/PowerBI-LogAnalytics-Template-Reports](https://github.com/microsoft/PowerBI-LogAnalytics-Template-Reports) (MIT). `src/FabricASEngineAnalytics.pbip`, PBIR report, TMDL semantic model, legacy `report.json`, and `FabricASEngineAnalytics.pbit` (package `1.30`, no `DataModel`).

## Left out on purpose

- Packt *Expert Data Modeling with Power BI* samples (PBIXRay submodules them; the book files are not MIT).
- Anything from `pbi-tools` (AGPL).
- SQL `.bak` / `.bacpac` in the Microsoft `DAX/` folder.

## Refresh

```bash
git clone --depth 1 --filter=blob:none --sparse \
  https://github.com/microsoft/powerbi-desktop-samples.git
git sparse-checkout set \
  "2026 Power BI Samples Revamp" \
  "Sample Reports" \
  "Monthly Desktop Blog Samples" \
  "powerbi-service-samples" \
  "AdventureWorks Sales Sample" \
  "Power BI Visuals report" \
  "Performance Analyzer" \
  "item-schemas"

curl -fL -o "DAX/Adventure Works DW 2020.pbix" \
  "https://raw.githubusercontent.com/microsoft/powerbi-desktop-samples/main/DAX/Adventure%20Works%20DW%202020.pbix"

git clone --depth 1 --filter=blob:none --sparse https://github.com/Hugoberry/pbixray.git
git sparse-checkout set data
```
