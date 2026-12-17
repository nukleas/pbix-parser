# pbix-report

Pure-Rust Power BI report and dashboard layout parser normalizing both:

- **Legacy `Report/Layout`** UTF-16LE JSON (`sections`, `visualContainers`, projections, titles)
- **Modern PBIR** (`Report/definition/pages/...` and `.pbip` report directories)

into a single `serde`-serializable intermediate representation (`Report`, `Page`, `Visual`, `VisualBounds`).

## License

Dual-licensed under `MIT OR Apache-2.0`. Part of the [`pbix-parser`](https://github.com/nukleas/pbix-parser) workspace.
