//! Writing each statement this service runs to the activity log (ADR-0178).
//!
//! The desktop app and the MCP server both run statements through
//! [`McpService`], so this is the one place both are recorded from. Each
//! process builds its service with its own [`ActivityLog`], which carries
//! whether records are `via: "app"` or `via: "mcp"`.

use std::time::Instant;

use dbboard_config::activity::{ActivityLog, Outcome, QueryRecord, RecordError};
use time::OffsetDateTime;

use super::{McpService, ServiceError};

impl McpService {
    /// Record every statement this service runs to `log`.
    ///
    /// Without it the service records nothing, which is what tests and
    /// any embedding that has no config directory want.
    #[must_use]
    pub fn with_activity_log(mut self, log: ActivityLog) -> Self {
        if let Err(e) = log.rotate_if_due() {
            tracing::warn!(error = %e, "could not rotate the activity log");
        }
        self.activity = Some(log);
        self
    }

    /// Append one record, if this service keeps a log.
    ///
    /// Best effort by design: a statement that ran must not be reported as
    /// failed because the log could not be written (ADR-0017 §6).
    pub(super) fn record_activity(
        &self,
        connection_id: &str,
        sql: &str,
        started: Instant,
        outcome: Outcome,
    ) {
        let Some(log) = &self.activity else {
            return;
        };
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let record = QueryRecord::new(
            OffsetDateTime::now_utc(),
            connection_id,
            sql,
            duration_ms,
            outcome,
            log.via(),
        );
        if let Err(e) = log.append(&record) {
            tracing::warn!(error = %e, "could not write the activity log");
        }
    }
}

/// The record's error for a statement that did not run.
///
/// ADR-0017 fixes five categories. A database's own error keeps the one it
/// came with. A refusal by this layer is `capability`: the statement was
/// never allowed here. A connection that could not be found or opened is
/// `connection`. Anything else is `query`.
pub(super) fn record_error(err: &ServiceError) -> RecordError {
    let (category, message) = match err {
        ServiceError::Db(e) => (e.category(), e.message().to_owned()),
        ServiceError::ConnectionNotFound(_) | ServiceError::Config(_) => {
            ("connection", err.to_string())
        }
        ServiceError::WriteNotEnabled(_)
        | ServiceError::WriteRefused(_)
        | ServiceError::NotEditable(_) => ("capability", err.to_string()),
        _ => ("query", err.to_string()),
    };
    RecordError { category, message }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use dbboard_config::activity::{ActivityLog, Via};
    use dbboard_config::InMemorySecretStore;
    use tempfile::TempDir;

    use super::super::McpService;

    struct Fixture {
        dir: TempDir,
        service: McpService,
    }

    impl Fixture {
        fn log_path(&self) -> std::path::PathBuf {
            self.dir.path().join("history.jsonl")
        }

        fn records(&self) -> Vec<serde_json::Value> {
            read(&self.log_path())
        }
    }

    fn read(path: &Path) -> Vec<serde_json::Value> {
        std::fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).expect("one JSON object per line"))
            .collect()
    }

    async fn fixture(via: Via, writable: bool) -> Fixture {
        let dir = TempDir::new().expect("tempdir");
        let config_path = dir.path().join("connections.toml");
        let gate = if writable { "mcp_write = true\n" } else { "" };
        std::fs::write(
            &config_path,
            format!(
                "version = 1\n\n[[connections]]\nid=\"mem\"\nname=\"Mem\"\nkind=\"turso\"\npath=\":memory:\"\n{gate}"
            ),
        )
        .expect("write config");
        let service = McpService::new(
            config_path,
            dir.path().join("annotations.toml"),
            dir.path().join("ui-settings.toml"),
            Arc::new(InMemorySecretStore::default()),
        )
        .with_activity_log(ActivityLog::new(dir.path().join("history.jsonl"), via));
        let adapter = service.adapter_for("mem").await.expect("connect mem");
        adapter
            .query("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT)")
            .await
            .expect("create");
        adapter
            .query("INSERT INTO items (id, name) VALUES (1, 'a'), (2, 'b')")
            .await
            .expect("insert");
        Fixture { dir, service }
    }

    #[tokio::test]
    async fn a_read_from_the_window_is_recorded_as_the_app() {
        let fx = fixture(Via::App, false).await;
        fx.service
            .run_read_query("mem", "SELECT id FROM items", None)
            .await
            .expect("read");
        let records = fx.records();
        assert_eq!(records.len(), 1);
        let r = &records[0];
        assert_eq!(r["v"], 2);
        assert_eq!(r["kind"], "query");
        assert_eq!(r["conn"], "mem");
        assert_eq!(r["sql"], "SELECT id FROM items");
        assert_eq!(r["status"], "ok");
        assert_eq!(r["rows"], 2);
        assert_eq!(r["via"], "app");
    }

    #[tokio::test]
    async fn a_refused_read_is_recorded_with_why() {
        let fx = fixture(Via::Mcp, false).await;
        fx.service
            .run_read_query("mem", "DELETE FROM items", None)
            .await
            .expect_err("a write is not a read");
        let r = &fx.records()[0];
        assert_eq!(r["status"], "error");
        assert_eq!(r["via"], "mcp");
        assert!(r["error"]["category"].is_string());
        assert_eq!(r["rows"], serde_json::Value::Null);
    }

    #[tokio::test]
    async fn an_agents_write_is_recorded_with_rows_affected() {
        let fx = fixture(Via::Mcp, true).await;
        fx.service
            .run_write("mem", "UPDATE items SET name = 'z'")
            .await
            .expect("write");
        let r = &fx.records()[0];
        assert_eq!(r["status"], "ok");
        assert_eq!(r["rows_affected"], 2);
        assert_eq!(r["rows"], serde_json::Value::Null);
        assert_eq!(r["via"], "mcp");
    }

    #[tokio::test]
    async fn a_write_the_gate_refuses_is_recorded_as_a_capability_miss() {
        // "What did the agent try last night?" includes what it was stopped
        // from doing.
        let fx = fixture(Via::Mcp, false).await;
        fx.service
            .run_write("mem", "UPDATE items SET name = 'z'")
            .await
            .expect_err("not enabled");
        let r = &fx.records()[0];
        assert_eq!(r["status"], "error");
        assert_eq!(r["error"]["category"], "capability");
    }

    #[tokio::test]
    async fn an_unknown_connection_is_recorded_as_a_connection_error() {
        let fx = fixture(Via::Mcp, false).await;
        fx.service
            .run_read_query("nope", "SELECT 1", None)
            .await
            .expect_err("unknown id");
        let r = &fx.records()[0];
        assert_eq!(r["conn"], "nope");
        assert_eq!(r["error"]["category"], "connection");
    }

    #[tokio::test]
    async fn without_a_log_nothing_is_written() {
        let dir = TempDir::new().expect("tempdir");
        let config_path = dir.path().join("connections.toml");
        std::fs::write(&config_path, "version = 1\n").expect("write config");
        let service = McpService::new(
            config_path,
            dir.path().join("annotations.toml"),
            dir.path().join("ui-settings.toml"),
            Arc::new(InMemorySecretStore::default()),
        );
        let _ = service.run_read_query("nope", "SELECT 1", None).await;
        assert!(!dir.path().join("history.jsonl").exists());
    }

    #[tokio::test]
    async fn an_unwritable_log_does_not_fail_the_statement() {
        let fx = fixture(Via::App, false).await;
        // A directory where the file should be: every append fails.
        std::fs::create_dir(fx.log_path()).expect("block the path");
        let out = fx
            .service
            .run_read_query("mem", "SELECT id FROM items", None)
            .await
            .expect("the read still succeeds");
        assert_eq!(out.row_count, 2);
    }
}
