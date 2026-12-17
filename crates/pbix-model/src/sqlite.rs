//! Pure-Rust read-only SQLite 3 database reader for `metadata.sqlitedb`.
//!
//! Reads SQLite 3 table B-trees (interior `0x05` and leaf `0x0D` pages, including
//! overflow page chains) and decodes records directly from an in-memory byte slice
//! with zero C dependencies and full WASM compatibility.

use std::collections::HashMap;

use crate::error::{Error, Result};

/// Standard 16-byte SQLite 3 file header magic string.
pub const SQLITE_MAGIC: &[u8; 16] = b"SQLite format 3\0";

/// Parsed header of a SQLite 3 database file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqliteHeader {
    /// Database page size in bytes (`512..=65536`).
    pub page_size: u32,
    /// Reserved bytes at the end of every page.
    pub reserved_per_page: u8,
    /// Total number of pages declared in the header.
    pub page_count: u32,
    /// Database text encoding (`1` = UTF-8, `2` = UTF-16LE, `3` = UTF-16BE).
    pub text_encoding: u32,
}

impl SqliteHeader {
    /// Parses the 100-byte SQLite 3 database header.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 100 {
            return Err(Error::InvalidSqlite(
                "file smaller than 100-byte SQLite header".into(),
            ));
        }
        if &bytes[0..16] != SQLITE_MAGIC {
            return Err(Error::InvalidSqlite(
                "missing SQLite format 3 magic header".into(),
            ));
        }
        let raw_page_size = u16::from_be_bytes([bytes[16], bytes[17]]);
        let page_size = if raw_page_size == 1 {
            65_536
        } else {
            u32::from(raw_page_size)
        };
        if !(512..=65_536).contains(&page_size) || !page_size.is_power_of_two() {
            return Err(Error::InvalidSqlite(format!(
                "invalid SQLite page size: {page_size}"
            )));
        }
        let reserved_per_page = bytes[20];
        let page_count = u32::from_be_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]);
        let text_encoding = u32::from_be_bytes([bytes[56], bytes[57], bytes[58], bytes[59]]);
        Ok(Self {
            page_size,
            reserved_per_page,
            page_count,
            text_encoding,
        })
    }

    #[inline]
    fn usable_size(&self) -> usize {
        (self.page_size as usize).saturating_sub(usize::from(self.reserved_per_page))
    }
}

/// A dynamically typed value decoded from a SQLite 3 record.
#[derive(Debug, Clone, PartialEq)]
pub enum SqliteValue {
    /// SQL `NULL`.
    Null,
    /// Signed 64-bit integer.
    Integer(i64),
    /// 64-bit IEEE-754 floating-point number.
    Real(f64),
    /// UTF-8 decoded text string.
    Text(String),
    /// Raw byte blob.
    Blob(Vec<u8>),
}

impl SqliteValue {
    /// Returns the integer value if this is [`Self::Integer`].
    #[must_use]
    pub const fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Integer(v) => Some(*v),
            _ => None,
        }
    }

    /// Returns the floating-point value (promoting integers to `f64`).
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub const fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Real(v) => Some(*v),
            Self::Integer(v) => Some(*v as f64),
            _ => None,
        }
    }

    /// Returns the text slice if this is [`Self::Text`].
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(s) => Some(s.as_str()),
            _ => None,
        }
    }
}

/// A decoded row from a SQLite table, indexed by case-insensitive column name.
#[derive(Debug, Clone)]
pub struct SqliteRow {
    /// Internal SQLite B-tree `rowid`.
    pub rowid: i64,
    columns: HashMap<String, SqliteValue>,
}

impl SqliteRow {
    /// Looks up a column value by case-insensitive column name.
    #[must_use]
    pub fn get(&self, col: &str) -> Option<&SqliteValue> {
        self.columns.get(&col.to_ascii_lowercase())
    }

    /// Looks up a string column value by case-insensitive name.
    #[must_use]
    pub fn get_str(&self, col: &str) -> Option<&str> {
        self.get(col).and_then(SqliteValue::as_str)
    }

    /// Looks up an integer column value by case-insensitive name.
    #[must_use]
    pub fn get_i64(&self, col: &str) -> Option<i64> {
        self.get(col).and_then(SqliteValue::as_i64)
    }

    /// Looks up a float column value by case-insensitive name.
    #[must_use]
    pub fn get_f64(&self, col: &str) -> Option<f64> {
        self.get(col).and_then(SqliteValue::as_f64)
    }

    /// Looks up a boolean column stored as SQLite integer (`!= 0`).
    #[must_use]
    pub fn get_bool(&self, col: &str) -> bool {
        self.get_i64(col).is_some_and(|v| v != 0)
    }
}

#[derive(Debug, Clone)]
struct TableDef {
    name: String,
    root_page: u32,
    columns: Vec<String>,
    integer_pk_index: Option<usize>,
}

/// Pure-Rust read-only handle over an in-memory SQLite 3 database buffer.
#[derive(Debug)]
pub struct SqliteDb<'a> {
    data: &'a [u8],
    header: SqliteHeader,
    tables: HashMap<String, TableDef>,
}

impl<'a> SqliteDb<'a> {
    /// Opens a SQLite 3 database from raw bytes and indexes its `sqlite_master` catalog.
    pub fn open(data: &'a [u8]) -> Result<Self> {
        let header = SqliteHeader::parse(data)?;
        let mut db = Self {
            data,
            header,
            tables: HashMap::new(),
        };

        let master_rows = db.scan_raw_table(1)?;
        for (_rowid, vals) in master_rows {
            let obj_type = vals.first().and_then(SqliteValue::as_str);
            let tbl_name = vals.get(2).and_then(SqliteValue::as_str);
            let root_page = vals.get(3).and_then(SqliteValue::as_i64);
            let sql = vals.get(4).and_then(SqliteValue::as_str);

            if obj_type == Some("table")
                && let (Some(name), Some(root), Some(create_sql)) = (tbl_name, root_page, sql)
                && let Ok(root_u32) = u32::try_from(root)
                && root_u32 > 0
            {
                let (columns, integer_pk_index) = parse_create_table_columns(create_sql);
                db.tables.insert(
                    name.to_ascii_lowercase(),
                    TableDef {
                        name: name.to_owned(),
                        root_page: root_u32,
                        columns,
                        integer_pk_index,
                    },
                );
            }
        }

        Ok(db)
    }

    /// Returns the parsed SQLite 3 header.
    #[must_use]
    pub const fn header(&self) -> &SqliteHeader {
        &self.header
    }

    /// Lists all table names discovered in `sqlite_master`.
    #[must_use]
    pub fn table_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.tables.values().map(|t| t.name.as_str()).collect();
        names.sort_unstable();
        names
    }

    /// Returns `true` if a table with the given case-insensitive name exists.
    #[must_use]
    pub fn has_table(&self, name: &str) -> bool {
        self.tables.contains_key(&name.to_ascii_lowercase())
    }

    /// Reads all rows from the named table (case-insensitive). Returns an empty
    /// `Vec` if the table does not exist (useful for cross-version TMSCHEMA compatibility).
    pub fn read_table(&self, name: &str) -> Result<Vec<SqliteRow>> {
        let Some(def) = self.tables.get(&name.to_ascii_lowercase()) else {
            return Ok(Vec::new());
        };
        let raw_rows = self.scan_raw_table(def.root_page)?;
        let mut rows = Vec::with_capacity(raw_rows.len());

        for (rowid, mut vals) in raw_rows {
            if let Some(pk_idx) = def.integer_pk_index
                && matches!(vals.get(pk_idx), Some(SqliteValue::Null) | None)
                && pk_idx < vals.len()
            {
                vals[pk_idx] = SqliteValue::Integer(rowid);
            }
            let mut map = HashMap::with_capacity(def.columns.len());
            for (idx, col_name) in def.columns.iter().enumerate() {
                let val = vals.get(idx).cloned().unwrap_or(SqliteValue::Null);
                map.insert(col_name.to_ascii_lowercase(), val);
            }
            rows.push(SqliteRow {
                rowid,
                columns: map,
            });
        }

        Ok(rows)
    }

    fn page_slice(&self, page_num: u32) -> Result<&'a [u8]> {
        if page_num == 0 {
            return Err(Error::InvalidSqlite(
                "SQLite page number cannot be 0".into(),
            ));
        }
        let page_size = self.header.page_size as usize;
        let start = (page_num as usize - 1)
            .checked_mul(page_size)
            .ok_or_else(|| Error::InvalidSqlite("page offset overflow".into()))?;
        let end = start
            .checked_add(page_size)
            .ok_or_else(|| Error::InvalidSqlite("page end overflow".into()))?;
        self.data
            .get(start..end)
            .ok_or_else(|| Error::InvalidSqlite(format!("SQLite page {page_num} out of bounds")))
    }

    fn scan_raw_table(&self, root_page: u32) -> Result<Vec<(i64, Vec<SqliteValue>)>> {
        let mut out = Vec::new();
        let mut stack = vec![root_page];
        let mut visited = 0usize;
        let max_pages = (self.data.len() / self.header.page_size as usize).max(1) + 1;

        while let Some(page_num) = stack.pop() {
            visited += 1;
            if visited > max_pages {
                return Err(Error::InvalidSqlite(
                    "SQLite B-tree cycle or excessive page traversal".into(),
                ));
            }

            let page = self.page_slice(page_num)?;
            let hdr_off = if page_num == 1 { 100 } else { 0 };
            let page_type = *page
                .get(hdr_off)
                .ok_or_else(|| Error::InvalidSqlite("truncated B-tree page header".into()))?;
            let cell_count = read_u16_be(page, hdr_off + 3)? as usize;

            match page_type {
                0x05 => {
                    // Interior table B-tree page: push children in reverse so leftmost pops first.
                    let right_child = read_u32_be(page, hdr_off + 8)?;
                    stack.push(right_child);

                    let ptr_array_off = hdr_off + 12;
                    for i in (0..cell_count).rev() {
                        let cell_off = read_u16_be(page, ptr_array_off + i * 2)? as usize;
                        let left_child = read_u32_be(page, cell_off)?;
                        stack.push(left_child);
                    }
                }
                0x0D => {
                    // Leaf table B-tree page.
                    let ptr_array_off = hdr_off + 8;
                    for i in 0..cell_count {
                        let cell_off = read_u16_be(page, ptr_array_off + i * 2)? as usize;
                        let (payload_size_u64, n1) = read_varint(page, cell_off)?;
                        let (rowid_u64, n2) = read_varint(page, cell_off + n1)?;
                        let payload_off = cell_off + n1 + n2;
                        let payload_size = usize::try_from(payload_size_u64).map_err(|_| {
                            Error::InvalidSqlite("SQLite cell payload size overflow".into())
                        })?;
                        #[allow(clippy::cast_possible_wrap)]
                        let rowid = rowid_u64 as i64;
                        let payload = self.extract_leaf_payload(page, payload_off, payload_size)?;
                        let values = decode_record(&payload, self.header.text_encoding)?;
                        out.push((rowid, values));
                    }
                }
                other => {
                    return Err(Error::InvalidSqlite(format!(
                        "unexpected B-tree page type 0x{other:02X} on page {page_num}"
                    )));
                }
            }
        }

        Ok(out)
    }

    fn extract_leaf_payload(
        &self,
        page: &[u8],
        payload_off: usize,
        payload_size: usize,
    ) -> Result<Vec<u8>> {
        let u = self.header.usable_size();
        let x = u.saturating_sub(35);
        if payload_size <= x {
            let slice = page
                .get(payload_off..payload_off + payload_size)
                .ok_or_else(|| Error::InvalidSqlite("truncated local cell payload".into()))?;
            return Ok(slice.to_vec());
        }

        // SQLite overflow formula for table B-tree leaf cells (Section 1.6 of SQLite file format).
        let m = ((u.saturating_sub(12)) * 32 / 255).saturating_sub(23);
        let k = m + ((payload_size - m) % u.saturating_sub(4).max(1));
        let local_len = if k <= x { k } else { m };

        if payload_size > self.data.len() {
            return Err(Error::InvalidSqlite(
                "cell payload size exceeds database length".into(),
            ));
        }

        let mut out = Vec::with_capacity(payload_size);
        let local_end = payload_off
            .checked_add(local_len)
            .ok_or_else(|| Error::InvalidSqlite("overflow local prefix bounds".into()))?;
        let local = page
            .get(payload_off..local_end)
            .ok_or_else(|| Error::InvalidSqlite("truncated overflow local prefix".into()))?;
        out.extend_from_slice(local);

        let mut next_overflow = read_u32_be(page, local_end)?;
        let overflow_payload_cap = u.saturating_sub(4);
        let max_hops = (self.data.len() / self.header.page_size as usize).max(1) + 1;
        let mut hops = 0usize;

        while out.len() < payload_size && next_overflow != 0 {
            hops += 1;
            if hops > max_hops {
                return Err(Error::InvalidSqlite("overflow page chain cycle".into()));
            }
            let ov_page = self.page_slice(next_overflow)?;
            next_overflow = read_u32_be(ov_page, 0)?;
            let remaining = payload_size - out.len();
            let take = remaining.min(overflow_payload_cap);
            let chunk_end = 4usize
                .checked_add(take)
                .ok_or_else(|| Error::InvalidSqlite("overflow chunk bounds".into()))?;
            let chunk = ov_page
                .get(4..chunk_end)
                .ok_or_else(|| Error::InvalidSqlite("truncated overflow page".into()))?;
            out.extend_from_slice(chunk);
        }

        if out.len() != payload_size {
            return Err(Error::InvalidSqlite(format!(
                "incomplete overflow payload: got {} of {payload_size} bytes",
                out.len()
            )));
        }

        Ok(out)
    }
}

fn decode_record(payload: &[u8], text_encoding: u32) -> Result<Vec<SqliteValue>> {
    if payload.is_empty() {
        return Ok(Vec::new());
    }
    let (hdr_len_u64, mut hdr_pos) = read_varint(payload, 0)?;
    let hdr_len = usize::try_from(hdr_len_u64)
        .map_err(|_| Error::InvalidSqlite("record header length overflow".into()))?;
    if hdr_len > payload.len() {
        return Err(Error::InvalidSqlite(
            "record header length exceeds payload".into(),
        ));
    }

    let mut serial_types = Vec::new();
    while hdr_pos < hdr_len {
        let (st, n) = read_varint(payload, hdr_pos)?;
        serial_types.push(st);
        hdr_pos += n;
    }

    let mut body_pos = hdr_len;
    let mut values = Vec::with_capacity(serial_types.len());
    for st in serial_types {
        values.push(decode_serial_value(
            payload,
            &mut body_pos,
            st,
            text_encoding,
        )?);
    }

    Ok(values)
}

fn decode_serial_value(
    payload: &[u8],
    body_pos: &mut usize,
    st: u64,
    text_encoding: u32,
) -> Result<SqliteValue> {
    let take_slice = |pos: &mut usize, len: usize, label: &str| -> Result<&[u8]> {
        let end = pos
            .checked_add(len)
            .ok_or_else(|| Error::InvalidSqlite(format!("{label} offset overflow")))?;
        let s = payload
            .get(*pos..end)
            .ok_or_else(|| Error::InvalidSqlite(format!("truncated {label}")))?;
        *pos = end;
        Ok(s)
    };

    let val = match st {
        0 | 10 | 11 => SqliteValue::Null,
        1 => {
            let s = take_slice(body_pos, 1, "i8")?;
            SqliteValue::Integer(i64::from(i8::from_be_bytes([s[0]])))
        }
        2 => {
            let s = take_slice(body_pos, 2, "i16")?;
            SqliteValue::Integer(i64::from(i16::from_be_bytes([s[0], s[1]])))
        }
        3 => {
            let s = take_slice(body_pos, 3, "i24")?;
            let sign = if (s[0] & 0x80) != 0 { 0xFF } else { 0x00 };
            SqliteValue::Integer(i64::from(i32::from_be_bytes([sign, s[0], s[1], s[2]])))
        }
        4 => {
            let s = take_slice(body_pos, 4, "i32")?;
            SqliteValue::Integer(i64::from(i32::from_be_bytes([s[0], s[1], s[2], s[3]])))
        }
        5 => {
            let s = take_slice(body_pos, 6, "i48")?;
            let sign = if (s[0] & 0x80) != 0 { 0xFF } else { 0x00 };
            SqliteValue::Integer(i64::from_be_bytes([
                sign, sign, s[0], s[1], s[2], s[3], s[4], s[5],
            ]))
        }
        6 => {
            let s = take_slice(body_pos, 8, "i64")?;
            SqliteValue::Integer(i64::from_be_bytes([
                s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
            ]))
        }
        7 => {
            let s = take_slice(body_pos, 8, "f64")?;
            SqliteValue::Real(f64::from_be_bytes([
                s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
            ]))
        }
        8 => SqliteValue::Integer(0),
        9 => SqliteValue::Integer(1),
        n if n >= 12 && n.is_multiple_of(2) => {
            let len = usize::try_from((n - 12) / 2)
                .map_err(|_| Error::InvalidSqlite("blob length overflow".into()))?;
            let s = take_slice(body_pos, len, "blob")?;
            SqliteValue::Blob(s.to_vec())
        }
        n => {
            let len = usize::try_from((n - 13) / 2)
                .map_err(|_| Error::InvalidSqlite("text length overflow".into()))?;
            let s = take_slice(body_pos, len, "text")?;
            SqliteValue::Text(decode_sqlite_text(s, text_encoding))
        }
    };
    Ok(val)
}

fn decode_sqlite_text(bytes: &[u8], encoding: u32) -> String {
    match encoding {
        2 => {
            let units: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .copied()
                .map(u16::from_le_bytes)
                .collect();
            String::from_utf16_lossy(&units)
        }
        3 => {
            let units: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .copied()
                .map(u16::from_be_bytes)
                .collect();
            String::from_utf16_lossy(&units)
        }
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// Parses ordered column names and detects an `INTEGER PRIMARY KEY` alias from `CREATE TABLE`.
fn parse_create_table_columns(sql: &str) -> (Vec<String>, Option<usize>) {
    let Some(open) = sql.find('(') else {
        return (Vec::new(), None);
    };
    let Some(close) = sql.rfind(')') else {
        return (Vec::new(), None);
    };
    if close <= open {
        return (Vec::new(), None);
    }
    let body = &sql[open + 1..close];

    let mut columns = Vec::new();
    let mut integer_cols = Vec::new();
    let mut pk_col_name: Option<String> = None;

    for part in split_top_level_commas(body) {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let upper = trimmed.to_ascii_uppercase();
        if upper.starts_with("PRIMARY KEY") {
            // Table-level `PRIMARY KEY("ID" ASC)`
            if let Some(p_open) = trimmed.find('(')
                && let Some(p_close) = trimmed.rfind(')')
                && p_close > p_open
            {
                let inner = trimmed[p_open + 1..p_close].trim();
                // Single-column primary key only (composite PKs are not rowid aliases).
                if !inner.contains(',') {
                    let ident = extract_leading_ident(inner);
                    if !ident.is_empty() {
                        pk_col_name = Some(ident);
                    }
                }
            }
            continue;
        }
        if upper.starts_with("UNIQUE")
            || upper.starts_with("CHECK")
            || upper.starts_with("FOREIGN")
            || upper.starts_with("CONSTRAINT")
        {
            continue;
        }

        let col_name = extract_leading_ident(trimmed);
        if col_name.is_empty() {
            continue;
        }
        let is_integer = upper.contains(" INTEGER");
        if is_integer {
            integer_cols.push(columns.len());
        }
        if is_integer && upper.contains("PRIMARY KEY") {
            pk_col_name = Some(col_name.clone());
        }
        columns.push(col_name);
    }

    let integer_pk_index = pk_col_name.and_then(|pk| {
        columns
            .iter()
            .position(|c| c.eq_ignore_ascii_case(&pk))
            .filter(|idx| integer_cols.contains(idx))
    });

    (columns, integer_pk_index)
}

fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut in_quote: Option<char> = None;
    let mut start = 0usize;

    for (idx, ch) in s.char_indices() {
        if let Some(q) = in_quote {
            if ch == q || (q == '[' && ch == ']') {
                in_quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' | '`' | '[' => in_quote = Some(ch),
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(&s[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    if start < s.len() {
        parts.push(&s[start..]);
    }
    parts
}

fn extract_leading_ident(s: &str) -> String {
    let trimmed = s.trim();
    if let Some(rest) = trimmed.strip_prefix('[')
        && let Some(end) = rest.find(']')
    {
        return rest[..end].to_owned();
    }
    if let Some(rest) = trimmed.strip_prefix('"')
        && let Some(end) = rest.find('"')
    {
        return rest[..end].to_owned();
    }
    if let Some(rest) = trimmed.strip_prefix('`')
        && let Some(end) = rest.find('`')
    {
        return rest[..end].to_owned();
    }
    trimmed
        .split(|c: char| c.is_whitespace() || c == '(' || c == ',')
        .next()
        .unwrap_or_default()
        .to_owned()
}

fn read_u16_be(buf: &[u8], offset: usize) -> Result<u16> {
    let end = offset
        .checked_add(2)
        .ok_or_else(|| Error::InvalidSqlite("u16 offset overflow".into()))?;
    let s = buf
        .get(offset..end)
        .ok_or_else(|| Error::InvalidSqlite("unexpected EOF reading u16".into()))?;
    Ok(u16::from_be_bytes([s[0], s[1]]))
}

fn read_u32_be(buf: &[u8], offset: usize) -> Result<u32> {
    let end = offset
        .checked_add(4)
        .ok_or_else(|| Error::InvalidSqlite("u32 offset overflow".into()))?;
    let s = buf
        .get(offset..end)
        .ok_or_else(|| Error::InvalidSqlite("unexpected EOF reading u32".into()))?;
    Ok(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_varint(buf: &[u8], offset: usize) -> Result<(u64, usize)> {
    let mut val = 0u64;
    for i in 0..9 {
        let idx = offset
            .checked_add(i)
            .ok_or_else(|| Error::InvalidSqlite("varint offset overflow".into()))?;
        let b = *buf
            .get(idx)
            .ok_or_else(|| Error::InvalidSqlite("unexpected EOF reading SQLite varint".into()))?;
        if i == 8 {
            val = (val << 8) | u64::from(b);
            return Ok((val, 9));
        }
        val = (val << 7) | u64::from(b & 0x7F);
        if (b & 0x80) == 0 {
            return Ok((val, i + 1));
        }
    }
    Ok((val, 9))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_sqlite_header() {
        let mut buf = vec![0u8; 100];
        buf[0..16].copy_from_slice(SQLITE_MAGIC);
        buf[16..18].copy_from_slice(&4096u16.to_be_bytes());
        buf[28..32].copy_from_slice(&12u32.to_be_bytes());
        buf[56..60].copy_from_slice(&1u32.to_be_bytes());

        let header = SqliteHeader::parse(&buf).expect("valid SQLite header");
        assert_eq!(header.page_size, 4096);
        assert_eq!(header.page_count, 12);
        assert_eq!(header.text_encoding, 1);
    }

    #[test]
    fn rejects_bad_magic() {
        let buf = vec![0u8; 100];
        assert!(SqliteHeader::parse(&buf).is_err());
    }

    #[test]
    fn parses_tmschema_create_table_ddl() {
        let sql = r#"CREATE TABLE [Table]( [ID] INTEGER , [Name] TEXT , [IsHidden] INTEGER , PRIMARY KEY("ID" ASC) )"#;
        let (cols, pk) = parse_create_table_columns(sql);
        assert_eq!(cols, vec!["ID", "Name", "IsHidden"]);
        assert_eq!(pk, Some(0));
    }

    #[test]
    fn rejects_corrupt_sqlite_pages_and_huge_serial_types() {
        // Truncated header
        assert!(SqliteDb::open(&[0u8; 32]).is_err());

        // Valid 512-byte header with corrupt page 1 type byte (0xFF)
        let mut db = vec![0u8; 512];
        db[0..16].copy_from_slice(SQLITE_MAGIC);
        db[16..18].copy_from_slice(&512u16.to_be_bytes());
        db[28..32].copy_from_slice(&1u32.to_be_bytes());
        db[56..60].copy_from_slice(&1u32.to_be_bytes());
        db[100] = 0xFF;
        assert!(SqliteDb::open(&db).is_err());

        // Huge serial type claiming multi-GB blob on a 4-byte record must fail cleanly.
        let mut pos = 0usize;
        assert!(decode_serial_value(&[0u8; 4], &mut pos, u64::MAX - 1, 1).is_err());
    }
}
