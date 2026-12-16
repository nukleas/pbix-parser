#!/usr/bin/env python3
"""Differential oracle verifier: compares pure-Rust `pbix-parser` output against MIT `PBIXRay`.

Usage:
    python3 scripts/verify_oracle.py [path/to/file.pbix ...]

Requires `pbixray` installed in the active Python environment (e.g., via `uv run --with pbixray`).
"""

import csv
import io
import math
import os
import subprocess
import sys
from decimal import Decimal

DEFAULT_CORPUS = [
    "fixtures/corpus/microsoft/powerbi-desktop-samples/2026 Power BI Samples Revamp/Revenue Opportunities.pbix",
    "fixtures/corpus/microsoft/powerbi-desktop-samples/DAX/Adventure Works DW 2020.pbix",
    "fixtures/corpus/pbixray/data/abc.pbix",
    "fixtures/corpus/pbixray/data/Excalidraw.pbix",
    "fixtures/corpus/pbixray/data/rls-sample-report.pbix",
    "fixtures/corpus/pbixray/data/old-schema17-DataTable.pbix",
    "fixtures/corpus/microsoft/powerbi-desktop-samples/powerbi-service-samples/Opportunity Tracking Sample no PV.xlsx",
]


def is_missing(val):
    if val is None:
        return True
    if isinstance(val, str):
        return val in ("", "NaN", "nan", "NaT", "None", "<NA>")
    import pandas as pd
    try:
        if pd.isna(val):
            return True
    except (TypeError, ValueError):
        pass
    try:
        if isinstance(val, float) and math.isnan(val):
            return True
    except TypeError:
        pass
    return False


def normalize_cell(val):
    if is_missing(val):
        return None
    if isinstance(val, bool):
        return "true" if val else "false"
    if isinstance(val, Decimal):
        return f"{val:.4f}"
    if hasattr(val, "round") and hasattr(val, "isoformat"):
        # Round sub-millisecond OLE Automation float64 drift (e.g. .999999786s or .1230002s).
        rounded = val.round("ms")
        iso = rounded.isoformat()
        if iso.endswith("T00:00:00"):
            return iso[:10]
        if "T" in iso and "." in iso:
            iso = iso.rstrip("0").rstrip(".")
        if "T" in iso and not iso.endswith("Z"):
            return iso + "Z"
        return iso
    if hasattr(val, "isoformat"):
        iso = val.isoformat()
        if iso.endswith("T00:00:00"):
            return iso[:10]
        if len(iso) == 19 and "T" in iso:
            return iso + "Z"
        return iso
    s = str(val)
    if s in ("True", "False"):
        return s.lower()
    return s


def cells_equal(a, b):
    na = normalize_cell(a)
    nb = normalize_cell(b)
    if na == nb:
        return True
    if na is None or nb is None:
        return False
    # Compare numeric values within floating-point precision tolerance.
    try:
        fa = float(na)
        fb = float(nb)
        if math.isclose(fa, fb, rel_tol=1e-9, abs_tol=1e-6):
            return True
    except ValueError:
        pass
    # Compare normalized ISO-8601 timestamps (stripping trailing Z / fractional zeros).
    def norm_ts(ts):
        t = ts.rstrip("Z")
        if "T" in t and "." in t:
            t = t.rstrip("0").rstrip(".")
        if t.endswith("T00:00:00"):
            t = t[:10]
        return t

    if len(na) >= 10 and len(nb) >= 10 and na[4:5] == "-" and nb[4:5] == "-":
        if norm_ts(na) == norm_ts(nb):
            return True
    return False


def verify_file(cli_bin, path):
    from pbixray import PBIXRay

    model = PBIXRay(path)
    tables = [
        t for t in model.tables
        if not t.startswith(("LocalDateTable_", "DateTableTemplate_"))
    ]
    total_rows = 0
    total_cells = 0
    mismatches = []

    for table in tables:
        df = model.get_table(table)
        proc = subprocess.run(
            [cli_bin, "export-table", path, "--table", table],
            capture_output=True,
            text=True,
            check=False,
        )
        if proc.returncode != 0:
            mismatches.append(f"{table}: CLI failed: {proc.stderr.strip()}")
            continue

        reader = list(csv.reader(io.StringIO(proc.stdout)))
        if not reader:
            if len(df) != 0:
                mismatches.append(f"{table}: empty CSV output for {len(df)}-row table")
            continue

        rust_cols = reader[0]
        py_cols = list(df.columns)
        rust_rows = reader[1:]

        if rust_cols != py_cols:
            mismatches.append(f"{table}: column mismatch rust={rust_cols} py={py_cols}")
            continue
        if len(rust_rows) != len(df):
            mismatches.append(f"{table}: row count mismatch rust={len(rust_rows)} py={len(df)}")
            continue

        total_rows += len(rust_rows)
        # Check every cell (fast row iteration).
        for r_idx, (r_row, py_row) in enumerate(zip(rust_rows, df.itertuples(index=False, name=None))):
            for c_idx, (rv, pv) in enumerate(zip(r_row, py_row)):
                total_cells += 1
                if not cells_equal(rv, pv):
                    mismatches.append(
                        f"{table}[row={r_idx}, col={py_cols[c_idx]}]: rust={rv!r} vs pbixray={pv!r}"
                    )
                    if len(mismatches) >= 10:
                        return len(tables), total_rows, total_cells, mismatches

    return len(tables), total_rows, total_cells, mismatches


def main():
    cli_bin = os.environ.get("PBIX_PARSER_BIN", "target/release/pbix-parser")
    paths = sys.argv[1:] or [p for p in DEFAULT_CORPUS if os.path.exists(p)]
    if not paths:
        print("No corpus files found.", file=sys.stderr)
        sys.exit(1)

    all_ok = True
    for path in paths:
        ntables, nrows, ncells, mismatches = verify_file(cli_bin, path)
        name = os.path.basename(path)
        if mismatches:
            all_ok = False
            print(f"FAIL {name}: {ntables} tables, {nrows} rows — {len(mismatches)} mismatches:")
            for m in mismatches[:5]:
                print(f"  - {m}")
        else:
            print(f"PASS {name}: {ntables} tables, {nrows} rows, {ncells:,} cells — 100% exact match")

    sys.exit(0 if all_ok else 1)


if __name__ == "__main__":
    main()
