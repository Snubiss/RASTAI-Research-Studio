//! Rows of `models` (contracts 8.2, "`models` rows from downloads", M2-19). In M2 the only writer is the index of an
//! `ok` `download.finished` record, so the table is rebuilt from the daemon log like any index; `model.list` reads it.
//!
//! The write is idempotent: indexing the same record again leaves the row as it was. A commit has one model hash, so
//! the hash moves by one rule (`UPSERT_DOWNLOADED_MODEL`): an empty hash never replaces a stored one, a hash fills an
//! empty one, and a differing non-empty hash replaces the stored one only when its download fetched every file from
//! its first byte. `family`, `twin_of`, `twin_same_weights` and `format_info_json` are never touched here.

use crate::error::StoreError;
use crate::index::reads::IndexReader;
use crate::sqlite::{
    SqlValue, SqliteTransaction, boolean_value, execute, integer_value, query_rows, read_boolean,
    read_optional_integer, read_text, text_value, unsigned_value,
};

// ?6 is the record's fetched_every_file. A new row takes the columns' defaults for family, the twin and format_info.
const UPSERT_DOWNLOADED_MODEL: &str = "INSERT INTO models (model_ref, model_hash, license, gated, size_bytes)
    VALUES (?1, ?2, ?3, ?4, ?5)
    ON CONFLICT (model_ref) DO UPDATE SET license = excluded.license, gated = excluded.gated,
        size_bytes = excluded.size_bytes,
        model_hash = CASE
            WHEN excluded.model_hash = '' THEN models.model_hash
            WHEN models.model_hash = '' THEN excluded.model_hash
            WHEN ?6 = 1 THEN excluded.model_hash
            ELSE models.model_hash
        END";
// Both selects list the columns in the order model_from_columns reads them. `ORDER BY model_ref` compares bytes
// (SQLite's BINARY collation), the order `model.list` answers in (contracts 6.6).
const SELECT_MODEL_BY_REF: &str = "SELECT model_ref, model_hash, family, license, gated, twin_of, twin_same_weights,
        format_info_json, size_bytes
    FROM models WHERE model_ref = ?1";
const SELECT_MODELS: &str = "SELECT model_ref, model_hash, family, license, gated, twin_of, twin_same_weights,
        format_info_json, size_bytes
    FROM models ORDER BY model_ref LIMIT ?1";

/// One row of `models`. `size_bytes` is `None` for a row no download sized.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRow {
    pub model_ref: String,
    pub model_hash: String,
    pub family: String,
    pub license: String,
    pub gated: bool,
    pub twin_of: String,
    pub twin_same_weights: bool,
    pub format_info_json: String,
    pub size_bytes: Option<i64>,
}

/// What an `ok` `download.finished` record writes: the row `hf:<repository>@<commit>` and the record's fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadedModel {
    pub model_ref: String,
    pub model_hash: String,
    pub license: String,
    pub gated: bool,
    pub size_bytes: u64,
    pub fetched_every_file: bool,
}

/// Upserts the row of a finished download by the rule at the top.
pub(crate) fn upsert_downloaded_model(
    transaction: &SqliteTransaction<'_>,
    model: &DownloadedModel,
) -> Result<(), StoreError> {
    let parameters = [
        text_value(&model.model_ref),
        text_value(&model.model_hash),
        text_value(&model.license),
        boolean_value(model.gated),
        unsigned_value(model.size_bytes)?,
        boolean_value(model.fetched_every_file),
    ];
    execute(transaction, UPSERT_DOWNLOADED_MODEL, &parameters)?;
    Ok(())
}

/// The model's row, if the index has one.
pub fn get_model(reader: &IndexReader, model_ref: &str) -> Result<Option<ModelRow>, StoreError> {
    let rows = query_rows(&reader.connection, SELECT_MODEL_BY_REF, &[text_value(model_ref)])?;
    match rows.first() {
        Some(row) => Ok(Some(model_from_columns(row)?)),
        None => Ok(None),
    }
}

/// At most `limit` rows, by `model_ref` in byte order. A caller that bounds its answer asks for one more than its
/// bound, to tell a full answer from a cut one.
pub fn list_models(reader: &IndexReader, limit: usize) -> Result<Vec<ModelRow>, StoreError> {
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let rows = query_rows(&reader.connection, SELECT_MODELS, &[integer_value(limit)])?;
    let mut models = Vec::with_capacity(rows.len());
    for row in &rows {
        models.push(model_from_columns(row)?);
    }
    Ok(models)
}

fn model_from_columns(row: &[SqlValue]) -> Result<ModelRow, StoreError> {
    Ok(ModelRow {
        model_ref: read_text(row, 0)?,
        model_hash: read_text(row, 1)?,
        family: read_text(row, 2)?,
        license: read_text(row, 3)?,
        gated: read_boolean(row, 4)?,
        twin_of: read_text(row, 5)?,
        twin_same_weights: read_boolean(row, 6)?,
        format_info_json: read_text(row, 7)?,
        size_bytes: read_optional_integer(row, 8)?,
    })
}
