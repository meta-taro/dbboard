//! The activity log: one append-only record of every statement dbboard ran,
//! whoever asked for it (ADR-0178).
//!
//! The record shape is ADR-0017's `kind: "query"` record at schema `v: 2`
//! (ADR-0027), which `dbboard-web` mirrors. This module adds one optional
//! field, `via`, saying whether a person in the window or an agent over MCP
//! ran the statement. Adding an optional field does not bump `v`.
//!
//! The file is `history.jsonl` in the config directory. It is written with
//! one `O_APPEND` write per record, so the desktop app and any number of MCP
//! servers can append to it at once without a lock (ADR-0017 §3).

use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;
use time::OffsetDateTime;

use crate::error::ConfigError;
use crate::secure_fs::open_append_user_only;
use crate::store::default_history_path;

/// The schema version every record is written at (ADR-0027).
pub const SCHEMA_VERSION: u32 = 2;

/// Rotate at startup once the file passes this many bytes (ADR-0017 §4).
pub const ROTATE_BYTES: u64 = 50 * 1024 * 1024;

/// Rotate at startup once the file passes this many lines (ADR-0017 §4).
pub const ROTATE_LINES: usize = 100_000;

/// Who ran the statement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Via {
    /// A person, from the desktop window.
    App,
    /// An agent, through the MCP server.
    Mcp,
}

/// How a statement ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// It ran.
    Ok,
    /// It was refused or failed.
    Error,
}

/// What went wrong, in the categories ADR-0017 fixes for query records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecordError {
    /// One of `connection`, `query`, `schema`, `type_conversion`,
    /// `capability`.
    pub category: &'static str,
    /// The English message. Logs are not translated, so `jq` reads the same
    /// text on every machine.
    pub message: String,
}

/// One line of the activity log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QueryRecord {
    v: u32,
    kind: &'static str,
    ts: String,
    conn: String,
    actor: Option<String>,
    sql: String,
    status: Status,
    duration_ms: u64,
    rows: Option<u64>,
    rows_affected: Option<u64>,
    error: Option<RecordError>,
    via: Via,
}

/// The outcome to record, built by whoever ran the statement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// A read returned this many rows.
    Rows(u64),
    /// A write changed this many rows.
    Affected(u64),
    /// It was refused or failed.
    Failed(RecordError),
}

impl QueryRecord {
    /// Build a record for `sql` run on `conn`, finished at `at`.
    #[must_use]
    pub fn new(
        at: OffsetDateTime,
        conn: &str,
        sql: &str,
        duration_ms: u64,
        outcome: Outcome,
        via: Via,
    ) -> Self {
        let (status, rows, rows_affected, error) = match outcome {
            Outcome::Rows(n) => (Status::Ok, Some(n), None, None),
            Outcome::Affected(n) => (Status::Ok, None, Some(n), None),
            Outcome::Failed(e) => (Status::Error, None, None, Some(e)),
        };
        Self {
            v: SCHEMA_VERSION,
            kind: "query",
            ts: format_ts(at),
            conn: conn.to_owned(),
            // Desktop is single-user (ADR-0017); web fills this in.
            actor: None,
            // Verbatim, as ADR-0017 §7 decides: the file sits at the same
            // trust level as connections.toml, and redacting literals would
            // need a lexer for every dialect.
            sql: sql.trim().to_owned(),
            status,
            duration_ms,
            rows,
            rows_affected,
            error,
            via,
        }
    }
}

/// RFC 3339 in UTC with millisecond precision and a trailing `Z`
/// (ADR-0017 §2).
#[must_use]
pub fn format_ts(at: OffsetDateTime) -> String {
    let at = at.to_offset(time::UtcOffset::UTC);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        at.year(),
        u8::from(at.month()),
        at.day(),
        at.hour(),
        at.minute(),
        at.second(),
        at.millisecond()
    )
}

/// Where one process appends its records, and who it records them as.
#[derive(Debug, Clone)]
pub struct ActivityLog {
    path: PathBuf,
    via: Via,
}

impl ActivityLog {
    /// A log at `path`, recording statements as run `via`.
    #[must_use]
    pub fn new(path: PathBuf, via: Via) -> Self {
        Self { path, via }
    }

    /// A log at the config directory's `history.jsonl`.
    ///
    /// # Errors
    ///
    /// [`ConfigError::NoConfigDir`] when there is no per-user config
    /// directory.
    pub fn at_default(via: Via) -> Result<Self, ConfigError> {
        Ok(Self::new(default_history_path()?, via))
    }

    /// The file this log appends to.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Who this log records statements as.
    #[must_use]
    pub fn via(&self) -> Via {
        self.via
    }

    /// Append one record as a single line.
    ///
    /// The caller decides what a failure means. Running a statement must
    /// never fail because the log could not be written (ADR-0017 §6), so
    /// callers log the error and carry on.
    ///
    /// # Errors
    ///
    /// Any I/O error creating or writing the file.
    pub fn append(&self, record: &QueryRecord) -> io::Result<()> {
        let mut line = serde_json::to_vec(record).map_err(io::Error::other)?;
        line.push(b'\n');
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut file = open_append_user_only(&self.path)?;
        // One write per record: with O_APPEND a short write is atomic
        // against other appenders, so lines from the app and an MCP server
        // never interleave.
        file.write_all(&line)
    }

    /// Rotate the file to `history.jsonl.1` if it has passed either cap.
    ///
    /// Called once at startup, never mid-session, so the write path stays
    /// lock-free (ADR-0017 §4). Returns whether it rotated.
    ///
    /// # Errors
    ///
    /// Any I/O error reading or renaming the file. A missing file is not one.
    pub fn rotate_if_due(&self) -> io::Result<bool> {
        let bytes = match fs::metadata(&self.path) {
            Ok(meta) => meta.len(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e),
        };
        let lines = if bytes > ROTATE_BYTES {
            0
        } else {
            BufReader::new(fs::File::open(&self.path)?).lines().count()
        };
        if !rotation_due(bytes, lines) {
            return Ok(false);
        }
        let mut rotated = self.path.clone().into_os_string();
        rotated.push(".1");
        fs::rename(&self.path, PathBuf::from(rotated))?;
        Ok(true)
    }
}

/// Whether a file of this size is due for rotation. Pure, so the policy is
/// tested without writing 50 MiB.
#[must_use]
pub fn rotation_due(bytes: u64, lines: usize) -> bool {
    bytes > ROTATE_BYTES || lines > ROTATE_LINES
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    fn read_lines(path: &Path) -> Vec<serde_json::Value> {
        fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    #[test]
    fn a_read_is_written_in_the_shared_query_shape() {
        let rec = QueryRecord::new(
            datetime!(2026-11-30 05:12:01.456 UTC),
            "prod-pg",
            "  SELECT 1  ",
            42,
            Outcome::Rows(1),
            Via::App,
        );
        let json = serde_json::to_value(&rec).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "v": 2,
                "kind": "query",
                "ts": "2026-11-30T05:12:01.456Z",
                "conn": "prod-pg",
                "actor": null,
                "sql": "SELECT 1",
                "status": "ok",
                "duration_ms": 42,
                "rows": 1,
                "rows_affected": null,
                "error": null,
                "via": "app"
            })
        );
    }

    #[test]
    fn a_write_reports_rows_affected_and_no_rows() {
        let rec = QueryRecord::new(
            datetime!(2026-11-30 00:00 UTC),
            "c",
            "UPDATE t SET a = 1",
            3,
            Outcome::Affected(7),
            Via::Mcp,
        );
        let json = serde_json::to_value(&rec).unwrap();
        assert_eq!(json["rows"], serde_json::Value::Null);
        assert_eq!(json["rows_affected"], 7);
        assert_eq!(json["via"], "mcp");
    }

    #[test]
    fn a_failure_carries_its_category_and_no_counts() {
        let rec = QueryRecord::new(
            datetime!(2026-11-30 00:00 UTC),
            "c",
            "DROP TABLE t",
            0,
            Outcome::Failed(RecordError {
                category: "capability",
                message: "refused".into(),
            }),
            Via::Mcp,
        );
        let json = serde_json::to_value(&rec).unwrap();
        assert_eq!(json["status"], "error");
        assert_eq!(
            json["error"],
            serde_json::json!({"category": "capability", "message": "refused"})
        );
        assert_eq!(json["rows"], serde_json::Value::Null);
        assert_eq!(json["rows_affected"], serde_json::Value::Null);
    }

    #[test]
    fn timestamps_are_utc_with_milliseconds_whatever_the_offset() {
        assert_eq!(
            format_ts(datetime!(2026-11-30 09:00:00.005 +9)),
            "2026-11-30T00:00:00.005Z"
        );
    }

    #[test]
    fn appending_adds_one_line_per_record_and_creates_the_directory() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("history.jsonl");
        let log = ActivityLog::new(path.clone(), Via::App);
        let at = datetime!(2026-11-30 00:00 UTC);
        log.append(&QueryRecord::new(
            at,
            "a",
            "SELECT 1",
            1,
            Outcome::Rows(1),
            log.via(),
        ))
        .unwrap();
        log.append(&QueryRecord::new(
            at,
            "b",
            "SELECT 2",
            2,
            Outcome::Rows(0),
            log.via(),
        ))
        .unwrap();
        let lines = read_lines(&path);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["conn"], "a");
        assert_eq!(lines[1]["conn"], "b");
    }

    #[test]
    fn two_logs_on_one_file_both_land() {
        // The app and an MCP server append to the same file at once.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.jsonl");
        let app = ActivityLog::new(path.clone(), Via::App);
        let mcp = ActivityLog::new(path.clone(), Via::Mcp);
        let at = datetime!(2026-11-30 00:00 UTC);
        app.append(&QueryRecord::new(
            at,
            "c",
            "SELECT 1",
            1,
            Outcome::Rows(1),
            app.via(),
        ))
        .unwrap();
        mcp.append(&QueryRecord::new(
            at,
            "c",
            "SELECT 2",
            1,
            Outcome::Rows(1),
            mcp.via(),
        ))
        .unwrap();
        let via: Vec<_> = read_lines(&path).iter().map(|l| l["via"].clone()).collect();
        assert_eq!(via, vec!["app", "mcp"]);
    }

    #[test]
    fn rotation_is_due_past_either_cap_and_not_at_it() {
        assert!(!rotation_due(ROTATE_BYTES, ROTATE_LINES));
        assert!(rotation_due(ROTATE_BYTES + 1, 0));
        assert!(rotation_due(0, ROTATE_LINES + 1));
    }

    #[test]
    fn a_missing_file_is_not_rotated() {
        let dir = tempfile::tempdir().unwrap();
        let log = ActivityLog::new(dir.path().join("history.jsonl"), Via::App);
        assert!(!log.rotate_if_due().unwrap());
    }

    #[test]
    fn a_small_file_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.jsonl");
        fs::write(&path, "{}\n").unwrap();
        let log = ActivityLog::new(path.clone(), Via::App);
        assert!(!log.rotate_if_due().unwrap());
        assert!(path.exists());
    }

    #[test]
    fn a_long_file_moves_to_dot_one_replacing_the_old_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.jsonl");
        let old = dir.path().join("history.jsonl.1");
        fs::write(&old, "old\n").unwrap();
        fs::write(&path, "{}\n".repeat(ROTATE_LINES + 1)).unwrap();
        let log = ActivityLog::new(path.clone(), Via::App);
        assert!(log.rotate_if_due().unwrap());
        assert!(!path.exists());
        assert_eq!(
            fs::read_to_string(&old).unwrap().lines().count(),
            ROTATE_LINES + 1
        );
    }
}
