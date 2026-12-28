//! On-disk shape of the connection store.
//!
//! [`ConnectionFile::parse`] is the schema-layer validator;
//! [`default_path`], [`load_or_empty`], and [`save_atomic`] are the
//! filesystem layer on top of it.
//!
//! Secrets are *referenced* here (`keyring_*_ref`) but never *stored*
//! here; the actual token / URL is round-tripped through an OS keychain.
//! The TOML file is therefore safe to back up, sync between machines, or
//! paste into a bug report.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::secure_fs;
use crate::ConfigError;

/// The single TOML schema version this build understands.
///
/// We refuse to guess at unknown versions: future schema evolutions
/// will bump this constant and add an explicit in-place migration.
pub const CONFIG_VERSION: u32 = 1;

/// Top-level shape of `connections.toml`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConnectionFile {
    pub version: u32,
    /// Whether `dbboard-mcp` may write connection bundles, and where
    /// (ADR-0140). Absent — the default — means it may not.
    ///
    /// Declared ahead of `connections` so the TOML serialiser emits this
    /// table before the `[[connections]]` array of tables: a plain table
    /// written after an array of tables would still parse, but it reads as
    /// though it belonged to the last connection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp_export: Option<McpExport>,
    #[serde(default)]
    pub connections: Vec<ConnectionEntry>,
}

/// The operator's standing permission for `dbboard-mcp` to export bundles
/// (ADR-0140), and the one directory it may write them into.
///
/// There is no boolean beside `dir`. The directory *is* the switch, because
/// a boolean and a path can disagree, and the state they would disagree
/// into — "allowed, nowhere to put it" — is one nobody means.
///
/// It lives in this file rather than in the environment on purpose. An
/// agent usually owns the MCP launcher's own configuration, so an
/// environment variable would be a gate the gated thing can open, which is
/// not a gate (ADR-0087). No MCP tool writes a top-level key here:
/// [`crate::ConnectionAdmin`] edits `[[connections]]` entries and nothing
/// else.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct McpExport {
    /// Directory the bundles are written into. It must already exist —
    /// see `dbboard_mcp::export` for why a missing one is refused rather
    /// than created.
    pub dir: PathBuf,
}

/// A single `[[connections]]` entry. `id` is the stable primary key
/// referenced by `DBBOARD_CONNECTION` and the future connection picker;
/// `name` is the human label shown in the UI.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConnectionEntry {
    pub id: String,
    pub name: String,
    #[serde(flatten)]
    pub kind: ConnectionKind,
    /// Whether `dbboard-mcp` may run write statements against this connection
    /// (ADR-0087). Off unless the operator says otherwise: the same file backs
    /// the desktop app and can name a production database, so an agent must
    /// not inherit DDL rights merely by being pointed at a config.
    ///
    /// It gates the write tools only. The read tools ignore it, and connection
    /// CRUD is closed regardless — see baseline §15.
    ///
    /// Skipped when false so enabling this on one connection does not rewrite
    /// every other entry in an existing file.
    #[serde(default, skip_serializing_if = "is_false")]
    pub mcp_write: bool,
    /// The name `dbboard-mcp` shows an AI agent instead of this entry's `id`
    /// **and** `name` (ADR-0088).
    ///
    /// Ids are typed by hand, and the obvious thing to type is what the
    /// connect dialog already shows — `app@db.internal`. That id is on the
    /// first tool result an agent produces and travels wherever its transcript
    /// does. The display name is no better: a store's real name identifies a
    /// business as precisely as its hostname identifies a server.
    ///
    /// `None` means the id and name are used as they are, so existing configs
    /// behave exactly as before — ids are referenced by every other tool call
    /// and by `annotations.toml`, so this is opt-in rather than a rename.
    ///
    /// Must be unique across every entry's alias *and* id
    /// ([`ConfigError::DuplicateAlias`](crate::ConfigError::DuplicateAlias)): an
    /// agent hands it back as a handle, and a handle that matches two
    /// connections would route a query to the wrong database.
    ///
    /// Same TOML ordering constraint as `mcp_write` — a scalar, so it must be
    /// emitted before the `ssh` table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp_alias: Option<String>,
    /// The identity colour this connection is marked with, as a palette name
    /// from [`CONNECTION_COLORS`](crate::CONNECTION_COLORS) — never a hex
    /// string, so the theme still picks the value that suits the surface
    /// (issue #192).
    ///
    /// `None` is the normal state: an unmarked connection, which is what every
    /// existing file holds.
    ///
    /// Nothing here sets `deny_unknown_fields`, so an older build reads a file
    /// containing this key without complaint — and drops it on its next save.
    /// That is accepted rather than guarded against: losing a colour is not
    /// losing a credential, and the alternatives (a sidecar keyed by id, or a
    /// `CONFIG_VERSION` bump and a migration) both cost more than the mark is
    /// worth.
    ///
    /// Same TOML ordering constraint as `mcp_alias` — a scalar, so it must be
    /// emitted before the `ssh` table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// The identity tag this connection is marked with — a few characters the
    /// operator writes themselves (`prod`, `本番`, `staging`), capped at
    /// [`CONNECTION_TAG_MAX_CHARS`](crate::CONNECTION_TAG_MAX_CHARS).
    ///
    /// The other half of the mark, and the half that still works in a greyscale
    /// screenshot or for a colour-blind reader (ADR-0126). Free text rather than
    /// a second closed set: the words a team uses for its own servers are not
    /// ones this crate can enumerate.
    ///
    /// `None` is the normal state, and the same older-build caveat as `color`
    /// applies. Scalar, so it too is emitted before the `ssh` table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// Optional SSH local-forward tunnel (ADR-0069). Cross-cutting: it applies
    /// uniformly to the URL-bearing TCP engines and to none of the others, so
    /// it lives here on the entry rather than being copied onto each
    /// [`ConnectionKind`] variant. Serialized as a trailing `[connections.ssh]`
    /// sub-table — it MUST stay the last field so the flattened `kind` scalars
    /// are emitted before this table (TOML requires values before tables).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh: Option<SshTunnelToml>,
}

/// Adapter-specific fields. `serde(tag = "kind")` puts the discriminator
/// inline with the entry so the TOML stays flat:
///
/// ```toml
/// [[connections]]
/// id   = "local-turso"
/// name = "Local libSQL"
/// kind = "turso"
/// path = ":memory:"
/// ```
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConnectionKind {
    Turso {
        path: String,
    },
    /// A libSQL database reached over the network — Turso Cloud, or a
    /// self-hosted `sqld` (ADR-0111). Kept apart from
    /// [`ConnectionKind::Turso`] rather than folded into it as an optional
    /// URL: the two forms share an engine but nothing else. One is a file
    /// with no credential, the other is an endpoint with a mandatory one, and
    /// a single variant carrying both would make "URL with no token" and
    /// "path with a token" representable states that every reader would then
    /// have to rule out. The precedent is the Aurora DSQL pair, split for the
    /// same reason.
    ///
    /// `url` is the `libsql://…` endpoint, non-secret and inline; the auth
    /// token is a secret and lives only in the keychain, like every other
    /// `keyring_*_ref` here. The TOML discriminator is pinned to
    /// `kind = "turso-remote"` because `rename_all = "snake_case"` would emit
    /// `turso_remote` — the same reason `aurora-dsql` is pinned.
    #[serde(rename = "turso-remote")]
    TursoRemote {
        url: String,
        keyring_token_ref: String,
    },
    D1 {
        account_id: String,
        database_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base_url: Option<String>,
        keyring_token_ref: String,
    },
    Postgres {
        keyring_url_ref: String,
    },
    /// A `MySQL` connection (ADR-0068). Like [`ConnectionKind::Postgres`] it
    /// stores only a keychain reference to a `mysql://…` URL; the difference is
    /// a genuinely different SQL dialect (back-tick quoting, backslash-escaped
    /// literals) behind the `dbboard-mysql` adapter. The variant is spelled
    /// `MySql` in Rust, but `rename_all = "snake_case"` would emit `my_sql`, so
    /// the TOML discriminator is pinned to `kind = "mysql"` to match
    /// `dbboard_mysql::FLAVOR_MYSQL`.
    #[serde(rename = "mysql")]
    MySql {
        keyring_url_ref: String,
    },
    /// A Dolt connection (ADR-0191). Shape is byte-identical to
    /// [`ConnectionKind::MySql`]: Dolt speaks the `MySQL` wire protocol and is
    /// served by the same adapter. The discriminator is the only distinction,
    /// so the connection list can name it Dolt rather than generic `MySQL`, the
    /// way [`ConnectionKind::Neon`] sits over the Postgres adapter.
    Dolt {
        keyring_url_ref: String,
    },
    /// A Neon connection (ADR-0018). Shape is byte-identical to
    /// [`ConnectionKind::Postgres`]; the discriminator is the only
    /// distinction so the connection picker and capability output can
    /// label the connection as Neon rather than generic Postgres.
    Neon {
        keyring_url_ref: String,
    },
    /// A Supabase connection (ADR-0019). Shape is byte-identical to
    /// [`ConnectionKind::Postgres`]; the discriminator is the only
    /// distinction so the connection picker and capability output can
    /// label the connection as Supabase rather than generic Postgres.
    /// REST surfaces (auth / storage / realtime / functions) are not
    /// part of this kind; ADR-0019 §Decision defers them to a future
    /// ADR with the matching capability flag extension.
    Supabase {
        keyring_url_ref: String,
    },
    /// An AWS Aurora DSQL connection (ADR-0021). Shape is byte-identical
    /// to [`ConnectionKind::Postgres`]; the discriminator is the only
    /// distinction so the connection picker, capability output, and
    /// `id()` surface label the connection as Aurora DSQL rather than
    /// generic Postgres. The URL stored under `keyring_url_ref` is
    /// expected to embed a short-lived IAM authentication token (~15 min
    /// TTL) in its password field; automatic refresh via the AWS SDK is
    /// out of scope for v=1 and will land via a future ADR. The TOML
    /// discriminator is `kind = "aurora-dsql"` (kebab-case), matching
    /// `dbboard_postgres::FLAVOR_AURORA_DSQL`.
    #[serde(rename = "aurora-dsql")]
    AuroraDsql {
        keyring_url_ref: String,
    },
    /// An AWS Aurora DSQL connection that mints its own IAM auth token at
    /// connect time (ADR-0036). Unlike [`ConnectionKind::AuroraDsql`],
    /// which stores a pre-generated (and quickly-expiring) token URL under
    /// `keyring_url_ref`, this kind stores only long-lived AWS credentials
    /// and derives a fresh `SigV4` token on every connect — the path the
    /// 24/7 team rollout needs. `endpoint`, `region`, `database`,
    /// `username`, and `access_key_id` are non-secret and live inline;
    /// only the AWS secret access key is a secret, referenced through
    /// `keyring_secret_key_ref`. The TOML discriminator is
    /// `kind = "aurora-dsql-iam"` (kebab-case). Automatic in-pool token
    /// refresh (段階B) is a follow-up ADR; v1 mints at connect time only.
    #[serde(rename = "aurora-dsql-iam")]
    AuroraDsqlIam {
        endpoint: String,
        region: String,
        database: String,
        username: String,
        access_key_id: String,
        keyring_secret_key_ref: String,
    },
    /// A Cloud Firestore connection (ADR-0091, ADR-0093). `project_id` is
    /// mandatory; `database_id` defaults to `(default)` and `base_url` to the
    /// production REST host when absent.
    ///
    /// `keyring_service_account_ref` is the only optional keychain reference in
    /// this enum, and deliberately so: a connection pointed at the local
    /// Firestore emulator has **no credential at all** — the emulator accepts a
    /// fixed `Bearer owner` — so a mandatory reference would make an emulator
    /// connection unrepresentable, or force an empty-string secret that reads
    /// as a real one. `None` therefore means "emulator", not "not filled in
    /// yet".
    Firestore {
        project_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        database_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base_url: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        keyring_service_account_ref: Option<String>,
    },
    /// A `MongoDB` connection (ADR-0096). Like [`ConnectionKind::Postgres`] it
    /// stores only a keychain reference — here to a `mongodb://…` or
    /// `mongodb+srv://…` URI, which carries the password in its authority.
    ///
    /// `database` is optional because the URI may name it in the path
    /// (`mongodb://host/orders`). When neither names one the adapter refuses
    /// rather than guessing; that check belongs to the adapter, not the store,
    /// so a file written by an older build still parses.
    ///
    /// The variant is spelled `MongoDb` in Rust, but `rename_all = "snake_case"`
    /// would emit `mongo_db`, so the TOML discriminator is pinned to
    /// `kind = "mongodb"` — the same reason [`ConnectionKind::MySql`] pins
    /// `mysql`.
    #[serde(rename = "mongodb")]
    MongoDb {
        keyring_url_ref: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        database: Option<String>,
    },
    /// A Redis-compatible store (ADR-0166): Redis, Valkey, Amazon `MemoryDB`,
    /// Amazon `ElastiCache` or Upstash, all through the one `dbboard-redis`
    /// adapter. The keychain holds a `redis://` or `rediss://` URL, which
    /// carries the ACL user and password.
    ///
    /// One variant rather than five: the services differ in how they are
    /// reached, not in the protocol, so `service` changes the label and the
    /// form's defaults and nothing else. `cluster` makes the adapter follow a
    /// cluster's redirects and walk every node when it scans; `MemoryDB`
    /// always runs in cluster mode, which the connection factory enforces.
    Redis {
        keyring_url_ref: String,
        #[serde(default, skip_serializing_if = "is_false")]
        cluster: bool,
        #[serde(default, skip_serializing_if = "RedisService::is_plain")]
        service: RedisService,
    },
    /// A TerminusDB server (ADR-0197), reached over its HTTP API with basic
    /// auth. Everything but the password is inline; the password lives only in
    /// the keychain. `organization` is the team, `None` meaning `admin`;
    /// `database` is `None` for a server-wide connection, which lists the
    /// team's databases a level below it (ADR-0162).
    ///
    /// Spelled `TerminusDb` in Rust; the discriminator is pinned to
    /// `kind = "terminusdb"` because `snake_case` would emit `terminus_db`.
    #[serde(rename = "terminusdb")]
    TerminusDb {
        base_url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        organization: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        database: Option<String>,
        user: String,
        keyring_password_ref: String,
    },
    /// A Datomic REST server (ADR-0199). The REST API has no login, so there
    /// is no secret and nothing in the keychain: every field is inline.
    /// `storage` is the alias the server was started with; `database` is
    /// `None` for a server-wide connection, which lists the alias's databases
    /// a level below it (ADR-0162).
    Datomic {
        base_url: String,
        storage: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        database: Option<String>,
    },
}

/// Which Redis-compatible service a [`ConnectionKind::Redis`] entry is.
/// A label, not a code path (ADR-0166).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RedisService {
    #[default]
    Redis,
    Valkey,
    #[serde(rename = "memorydb")]
    MemoryDb,
    #[serde(rename = "elasticache")]
    ElastiCache,
    Upstash,
}

impl RedisService {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Redis => "Redis",
            Self::Valkey => "Valkey",
            Self::MemoryDb => "Amazon MemoryDB",
            Self::ElastiCache => "Amazon ElastiCache",
            Self::Upstash => "Upstash",
        }
    }

    // Takes `&self` because serde's `skip_serializing_if` passes a reference.
    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn is_plain(&self) -> bool {
        *self == Self::Redis
    }
}

impl ConnectionKind {
    /// Short human label for the adapter behind this kind — the brand name
    /// the connection picker and the header pill show (e.g. `Turso`,
    /// `Neon`, `Aurora DSQL`). These are proper nouns, identical across
    /// locales, so they are not routed through the i18n catalogue. Lives on
    /// the enum (not the UI) so every surface that labels a connection reads
    /// one definition.
    #[must_use]
    pub fn adapter_label(&self) -> &'static str {
        match self {
            ConnectionKind::Turso { .. } => "Turso",
            ConnectionKind::TursoRemote { .. } => "Turso Cloud",
            ConnectionKind::D1 { .. } => "Cloudflare D1",
            ConnectionKind::Postgres { .. } => "Postgres",
            ConnectionKind::MySql { .. } => "MySQL",
            ConnectionKind::Dolt { .. } => "Dolt",
            ConnectionKind::Neon { .. } => "Neon",
            ConnectionKind::Supabase { .. } => "Supabase",
            ConnectionKind::AuroraDsql { .. } => "Aurora DSQL",
            ConnectionKind::AuroraDsqlIam { .. } => "Aurora DSQL (IAM)",
            ConnectionKind::Firestore { .. } => "Firestore",
            ConnectionKind::MongoDb { .. } => "MongoDB",
            ConnectionKind::Redis { service, .. } => service.label(),
            ConnectionKind::TerminusDb { .. } => "TerminusDB",
            ConnectionKind::Datomic { .. } => "Datomic",
        }
    }

    /// Whether an SSH tunnel (ADR-0069) can front this kind. Tunnels apply
    /// only to the URL-bearing TCP engines — the Postgres-wire family and
    /// `MySQL` — whose connection is a plain `host:port` we can redirect to a
    /// loopback forward. Turso is a local file, D1 and Firestore are HTTPS
    /// APIs, and the Aurora DSQL IAM kind mints its own endpoint at connect; none
    /// of them route through a forwarded TCP port, so a tunnel on them is a
    /// configuration error rather than silently ignored.
    ///
    /// Remote Turso is refused for the HTTPS reason rather than the local-file
    /// one (ADR-0111). It *is* a `host:port` we could forward, but the client
    /// signs nothing and simply asks for the host in the URL, so a forward
    /// would present a certificate for the wrong name; and the same URL is
    /// what the token is scoped to. Fronting it properly means teaching the
    /// tunnel to preserve SNI, which is a larger change than this exclusion.
    ///
    /// `MongoDB` is excluded for a different reason: it *is* TCP, but a
    /// `mongodb://` URI may list several hosts and `mongodb+srv://` discovers a
    /// whole replica set out of DNS. Rewriting one host to a loopback forward
    /// would leave the driver failing over to the untunnelled members, so it
    /// would appear to work and then silently stop. Refusing is the honest
    /// answer until a tunnel can front every member.
    ///
    /// A Redis-compatible store has both problems at once — in cluster mode
    /// the server names other nodes to connect to, and the managed services
    /// require TLS for a certificate that names the real host — and is
    /// tunnelled anyway (ADR-0166), because a private network is where
    /// `MemoryDB` and `ElastiCache` live. It is not done by rewriting the URL:
    /// the client keeps every host name, and each one is forwarded on its own
    /// as the client reaches it, over one SSH session.
    #[must_use]
    pub fn supports_ssh_tunnel(&self) -> bool {
        matches!(
            self,
            ConnectionKind::Postgres { .. }
                | ConnectionKind::MySql { .. }
                | ConnectionKind::Dolt { .. }
                | ConnectionKind::Neon { .. }
                | ConnectionKind::Supabase { .. }
                | ConnectionKind::AuroraDsql { .. }
                | ConnectionKind::Redis { .. }
        )
    }
}

/// SSH local-forward tunnel settings for a connection (ADR-0069).
///
/// The far-side database address (host/port the bastion connects to on our
/// behalf) is **not** stored here — it is taken from the connection's own URL
/// at connect time, exactly like a GUI client forwards to the DB host from the
/// main session settings. This block carries only the bastion coordinates,
/// how to authenticate to it, and how to verify its host key.
///
/// Secrets stay out of the file: the key **passphrase** and the SSH
/// **password** are keychain references (`keyring_*_ref`), never inline. The
/// key *path*, host/port/user, and the host-key *fingerprint* are non-secret.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SshTunnelToml {
    /// Bastion hostname or IP.
    pub host: String,
    /// Bastion SSH port. Defaults to 22.
    #[serde(default = "default_ssh_port")]
    pub port: u16,
    /// SSH username on the bastion.
    pub user: String,

    /// Path to the private key for public-key auth. Mutually exclusive with
    /// [`keyring_password_ref`](Self::keyring_password_ref).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_path: Option<String>,
    /// Keychain reference to the passphrase decrypting `key_path`, if the key
    /// is encrypted. Only meaningful alongside `key_path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyring_passphrase_ref: Option<String>,
    /// Keychain reference to the SSH password for password auth. Mutually
    /// exclusive with `key_path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyring_password_ref: Option<String>,

    /// Pinned server host-key fingerprint (`SHA256:...`, prefix optional).
    /// Mutually exclusive with [`known_hosts`](Self::known_hosts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    /// Path to an OpenSSH `known_hosts` file to verify the server key against.
    /// Mutually exclusive with `fingerprint`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known_hosts: Option<String>,
}

/// `skip_serializing_if` predicate for boolean fields whose `false` is the
/// default and should stay off disk.
#[allow(clippy::trivially_copy_pass_by_ref)] // serde requires the reference
fn is_false(value: &bool) -> bool {
    !*value
}

fn default_ssh_port() -> u16 {
    22
}

impl SshTunnelToml {
    /// Validate that the block names exactly one authentication method and
    /// exactly one host-key policy. Returns a human-readable reason on
    /// failure, which [`ConnectionFile::parse`] wraps in
    /// [`ConfigError::SshInvalid`].
    ///
    /// # Errors
    /// Returns `Err(reason)` when auth or host-key policy is ambiguous or
    /// missing.
    pub fn validate(&self) -> Result<(), String> {
        match (self.key_path.is_some(), self.keyring_password_ref.is_some()) {
            (true, true) => {
                return Err("specify either key_path or keyring_password_ref, not both".into())
            }
            (false, false) => {
                return Err("needs an auth method: key_path or keyring_password_ref".into())
            }
            _ => {}
        }
        if self.keyring_passphrase_ref.is_some() && self.key_path.is_none() {
            return Err("keyring_passphrase_ref is only valid together with key_path".into());
        }
        match (self.fingerprint.is_some(), self.known_hosts.is_some()) {
            (true, true) => Err("specify either fingerprint or known_hosts, not both".into()),
            (false, false) => Err("needs a host-key policy: fingerprint or known_hosts".into()),
            _ => Ok(()),
        }
    }

    /// The keychain references this block owns, for the admin layer to write
    /// on add and purge on delete. Empty when the tunnel uses key-file auth
    /// with an unencrypted key.
    #[must_use]
    pub fn keyring_refs(&self) -> Vec<&str> {
        [
            self.keyring_passphrase_ref.as_deref(),
            self.keyring_password_ref.as_deref(),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

impl ConnectionFile {
    /// Parse and validate a `connections.toml` payload.
    ///
    /// Validates the schema version and that ids are unique. Unknown
    /// `kind` values, unknown versions, and duplicate ids are surfaced
    /// as hard errors — silent drops would hide real drift between the
    /// app and a hand-edited file.
    ///
    /// # Errors
    ///
    /// - [`ConfigError::Parse`] if the TOML is malformed or contains an
    ///   unknown `kind`.
    /// - [`ConfigError::UnsupportedVersion`] if `version` is not
    ///   [`CONFIG_VERSION`].
    /// - [`ConfigError::DuplicateId`] if two entries share the same `id`.
    pub fn parse(input: &str) -> Result<Self, ConfigError> {
        let file: ConnectionFile = toml::from_str(input)?;
        if file.version != CONFIG_VERSION {
            return Err(ConfigError::UnsupportedVersion(file.version));
        }
        let mut seen: HashSet<&str> = HashSet::with_capacity(file.connections.len());
        for entry in &file.connections {
            if !seen.insert(entry.id.as_str()) {
                return Err(ConfigError::DuplicateId(entry.id.clone()));
            }
            if let Some(ssh) = &entry.ssh {
                if !entry.kind.supports_ssh_tunnel() {
                    return Err(ConfigError::SshUnsupportedKind {
                        id: entry.id.clone(),
                        kind: entry.kind.adapter_label(),
                    });
                }
                ssh.validate().map_err(|reason| ConfigError::SshInvalid {
                    id: entry.id.clone(),
                    reason,
                })?;
            }
        }
        Ok(file)
    }

    /// Convenience constructor for an empty store at the current
    /// schema version. Used by [`load_or_empty`] and by tests.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            version: CONFIG_VERSION,
            mcp_export: None,
            connections: Vec::new(),
        }
    }
}

/// The environment variable that replaces the per-user config directory.
///
/// Set it to run dbboard against a different profile — an empty one for a
/// screenshot or a walkthrough, a throwaway one for a bug report, a
/// project-local one for a demo. Everything the app owns moves together.
pub const CONFIG_DIR_ENV: &str = "DBBOARD_CONFIG_DIR";

/// The directory every per-user file dbboard owns lives in.
///
/// [`CONFIG_DIR_ENV`], when set to a non-blank value, replaces the platform
/// lookup outright. Otherwise the `directories` crate answers, matching each
/// platform's convention:
///
/// - Windows: `%APPDATA%\dbboard\dbboard\config`
/// - macOS:   `~/Library/Application Support/dev.dbboard.dbboard`
/// - Linux:   `$XDG_CONFIG_HOME/dbboard` (default `~/.config/dbboard`)
///
/// The environment variable is needed rather than merely convenient: on
/// Windows the `directories` lookup goes through the known-folder API, so
/// redirecting `%APPDATA%` in the environment does *not* move the config and
/// the app silently opens the real one.
///
/// # Errors
///
/// Returns [`ConfigError::NoConfigDir`] when the variable is unset and the OS
/// reports no usable per-user config directory (no `$HOME`, no `%APPDATA%`).
pub fn config_dir() -> Result<PathBuf, ConfigError> {
    config_dir_from(std::env::var(CONFIG_DIR_ENV).ok().as_deref())
}

/// [`config_dir`] with the environment read already done, so the decision it
/// makes can be tested without mutating the process environment —
/// `unsafe_code` is forbidden workspace-wide and `set_var` is unsafe.
fn config_dir_from(configured: Option<&str>) -> Result<PathBuf, ConfigError> {
    // Blank means "not set". An exported-but-empty variable is a shell
    // accident, and taking it literally would resolve the config directory to
    // the process's working directory — writing credentials wherever the app
    // happened to be started from.
    if let Some(raw) = configured {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }

    let dirs = ProjectDirs::from("dev", "dbboard", "dbboard").ok_or(ConfigError::NoConfigDir)?;
    Ok(dirs.config_dir().to_path_buf())
}

/// The default per-user path for `connections.toml`, under [`config_dir`].
///
/// # Errors
///
/// Returns [`ConfigError::NoConfigDir`] when the OS reports no usable
/// per-user config directory (no `$HOME`, no `%APPDATA%`).
pub fn default_path() -> Result<PathBuf, ConfigError> {
    Ok(config_dir()?.join("connections.toml"))
}

/// The default per-user path for `history.jsonl` (ADR-0017), under the same
/// [`config_dir`] as [`default_path`] so the two live side by side.
///
/// The desktop app and the MCP server both append to it: one line per
/// statement, marked with who ran it (ADR-0178,
/// [`crate::activity::ActivityLog`]). Between ADR-0089 and ADR-0178 nothing
/// wrote it (ADR-0153).
///
/// # Errors
///
/// Returns [`ConfigError::NoConfigDir`] when the OS reports no usable
/// per-user config directory (no `$HOME`, no `%APPDATA%`).
pub fn default_history_path() -> Result<PathBuf, ConfigError> {
    Ok(config_dir()?.join("history.jsonl"))
}

/// Read and parse `connections.toml` at `path`.
///
/// A missing file is **not** an error: it yields an empty store at the
/// current schema version. The file is created lazily by
/// [`save_atomic`] when the user adds the first entry. Any other I/O
/// error is propagated.
///
/// # Errors
///
/// - [`ConfigError::Io`] for non-`NotFound` I/O failures.
/// - [`ConfigError::Parse`], [`ConfigError::UnsupportedVersion`], or
///   [`ConfigError::DuplicateId`] from the underlying
///   [`ConnectionFile::parse`].
pub fn load_or_empty(path: &Path) -> Result<ConnectionFile, ConfigError> {
    match fs::read_to_string(path) {
        Ok(contents) => ConnectionFile::parse(&contents),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(ConnectionFile::empty()),
        Err(err) => Err(ConfigError::Io(err)),
    }
}

/// Copy `path` aside, once, under a name carrying the version that is about
/// to take over — `connections.toml` becomes `connections.pre-0.17.0.toml`.
///
/// **This exists for rolling back, not for upgrading.** An older build that
/// meets a `kind` it does not know fails to parse the *whole* file rather
/// than the one entry ([`ConnectionFile::parse`]), so going back to the last
/// build that worked can land an operator on a build with no connections at
/// all. That is the opposite of what a rollback is for. A copy taken before
/// the new build has written anything is, by construction, a file the
/// previous build could read — it is the one that build wrote.
///
/// **The name says what it is, not who wrote it.** Which build last wrote
/// `connections.toml` is recorded nowhere, and naming the copy after a guess
/// would be a lie an operator has no way to check. `pre-0.17.0` claims only
/// what is certain: this is the file as it stood before 0.17.0 first ran.
///
/// That naming also removes the need to record anything. "Has this version
/// run before?" is answered by whether its own snapshot is already there, so
/// there is no version registry to keep in step — and no second file that
/// could disagree with the first.
///
/// The copy is taken **verbatim**, bytes as they are, including entries this
/// build would refuse. Re-serializing through [`ConnectionFile`] would drop
/// exactly the entries the rollback needs, which would make the snapshot
/// worthless for its only purpose.
///
/// Returns the path written, or `None` when there was nothing to copy (a
/// fresh install) or a copy already exists (any run after the first).
///
/// # Errors
///
/// - [`ConfigError::Io`] for a read or write failure. An existing snapshot
///   is not a failure — it is the normal state from the second run onward.
pub fn snapshot_before_version(path: &Path, version: &str) -> Result<Option<PathBuf>, ConfigError> {
    // A version with a separator in it would write outside the config dir.
    // Callers pass `env!("CARGO_PKG_VERSION")`, so this is a guard against a
    // future caller rather than against today's.
    if version.is_empty() || version.contains('/') || version.contains('\\') {
        return Ok(None);
    }

    let contents = match fs::read(path) {
        Ok(bytes) => bytes,
        // A fresh install has nothing to protect. Manufacturing an empty
        // snapshot would put a file on disk that says the operator once had
        // no connections, which is not the same as never having been asked.
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(ConfigError::Io(err)),
    };

    let target = snapshot_path_for(path, version);
    match write_new_file(&target, &contents) {
        Ok(()) => Ok(Some(target)),
        // Already there: this version has run before. Not an error, and not
        // something to overwrite — by now the live file has been through this
        // build, and the whole point of the copy is that it has not.
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => Ok(None),
        Err(err) => Err(ConfigError::Io(err)),
    }
}

/// `…/connections.toml` + `0.17.0` -> `…/connections.pre-0.17.0.toml`.
///
/// Kept beside the original rather than in a subdirectory so that an operator
/// who opens the config folder while a release is misbehaving sees it without
/// being told it exists.
fn snapshot_path_for(path: &Path, version: &str) -> PathBuf {
    let stem = path.file_stem().map_or_else(
        || "connections".to_string(),
        |s| s.to_string_lossy().into_owned(),
    );
    let name = match path.extension() {
        Some(ext) => format!("{stem}.pre-{version}.{}", ext.to_string_lossy()),
        None => format!("{stem}.pre-{version}"),
    };
    path.with_file_name(name)
}

/// Write `file` to `path` atomically: serialize to a sibling `*.tmp`
/// file (created with mode `0o600` on Unix) and then `rename` it into
/// place. Parent directories are created if necessary.
///
/// On Windows `fs::rename` maps to `MoveFileExW(MOVEFILE_REPLACE_EXISTING)`,
/// which is the closest practical equivalent — atomic with respect to
/// concurrent readers on the same volume.
///
/// # Errors
///
/// - [`ConfigError::Serialize`] if re-serializing the in-memory store
///   to TOML fails.
/// - [`ConfigError::Io`] for any filesystem failure (creating parent
///   dirs, opening the temp file, writing, syncing, renaming).
pub fn save_atomic(path: &Path, file: &ConnectionFile) -> Result<(), ConfigError> {
    let serialized = toml::to_string(file)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let tmp = tmp_path_for(path);
    write_new_file(&tmp, serialized.as_bytes())?;
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(ConfigError::Io(err));
    }
    Ok(())
}

fn tmp_path_for(path: &Path) -> PathBuf {
    let mut name = path.file_name().map_or_else(
        || std::ffi::OsString::from(".connections.toml"),
        std::ffi::OsStr::to_os_string,
    );
    name.push(".tmp");
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    parent.join(name)
}

// `create_new_user_only` rejects a stale temp left behind by an
// interrupted save — better to fail loudly than to clobber. On Unix
// the file lands as `0o600`; on Windows it inherits the user-only DACL
// of `%APPDATA%\Roaming\<user>\` (ADR-0024).
fn write_new_file(path: &Path, contents: &[u8]) -> io::Result<()> {
    let mut handle = secure_fs::create_new_user_only(path)?;
    handle.write_all(contents)?;
    handle.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_configured_config_dir_replaces_the_platform_lookup() {
        assert_eq!(
            config_dir_from(Some("/tmp/demo-profile")).expect("an explicit dir always resolves"),
            PathBuf::from("/tmp/demo-profile")
        );
    }

    #[test]
    fn a_blank_config_dir_is_not_a_config_dir() {
        // An exported-but-empty variable is a shell accident. Taking it
        // literally would resolve to the working directory and write
        // credentials wherever the app was started from, so it has to mean the
        // same thing as "unset".
        let platform = config_dir_from(None).expect("the platform lookup should resolve");
        for blank in ["", "   ", "\t"] {
            assert_eq!(
                config_dir_from(Some(blank)).expect("a blank value falls back"),
                platform,
                "{blank:?} was treated as a directory"
            );
        }
    }

    #[test]
    fn a_configured_config_dir_is_trimmed() {
        // Copy-pasting a path into a `.env` file or a shell export picks up
        // trailing whitespace readily, and a directory named "demo " is not
        // what anyone means by it.
        assert_eq!(
            config_dir_from(Some("  /tmp/demo-profile  ")).expect("resolves"),
            PathBuf::from("/tmp/demo-profile")
        );
    }

    #[test]
    fn a_relative_config_dir_is_taken_as_given() {
        // Not rejected: a caller who says `demo-profile` means the directory
        // of that name, and refusing it would only make them spell out an
        // absolute path by hand.
        assert_eq!(
            config_dir_from(Some("demo-profile")).expect("resolves"),
            PathBuf::from("demo-profile")
        );
    }

    #[test]
    fn adapter_label_names_each_kind() {
        assert_eq!(
            ConnectionKind::Turso {
                path: ":memory:".into()
            }
            .adapter_label(),
            "Turso"
        );
        assert_eq!(
            ConnectionKind::Neon {
                keyring_url_ref: "r".into()
            }
            .adapter_label(),
            "Neon"
        );
        // Postgres and Neon share a shape but not a label — the discriminator
        // is the whole point of the separate kind.
        assert_ne!(
            ConnectionKind::Postgres {
                keyring_url_ref: "r".into()
            }
            .adapter_label(),
            ConnectionKind::Neon {
                keyring_url_ref: "r".into()
            }
            .adapter_label()
        );
    }

    #[test]
    fn empty_constructor_uses_the_current_schema_version() {
        let file = ConnectionFile::empty();
        assert_eq!(file.version, CONFIG_VERSION);
        assert!(file.connections.is_empty());
    }

    #[test]
    fn version_only_file_parses_with_no_connections() {
        let toml_src = "version = 1\n";
        let file = ConnectionFile::parse(toml_src).expect("version-only file parses");
        assert_eq!(file.version, 1);
        assert!(file.connections.is_empty());
    }

    #[test]
    fn parses_a_minimal_turso_entry() {
        let toml_src = r#"
version = 1

[[connections]]
id   = "local-turso"
name = "Local libSQL"
kind = "turso"
path = ":memory:"
"#;
        let file = ConnectionFile::parse(toml_src).expect("turso entry parses");
        assert_eq!(file.connections.len(), 1);
        let entry = &file.connections[0];
        assert_eq!(entry.id, "local-turso");
        assert_eq!(entry.name, "Local libSQL");
        assert_eq!(
            entry.kind,
            ConnectionKind::Turso {
                path: ":memory:".to_string()
            }
        );
    }

    #[test]
    fn parses_a_remote_turso_entry() {
        let toml_src = r#"
version = 1

[[connections]]
id                = "cloud-turso"
name              = "Turso Cloud"
kind              = "turso-remote"
url               = "libsql://demo-acme.turso.io"
keyring_token_ref = "dbboard.cloud-turso.token"
"#;
        let file = ConnectionFile::parse(toml_src).expect("remote turso entry parses");
        assert_eq!(
            file.connections[0].kind,
            ConnectionKind::TursoRemote {
                url: "libsql://demo-acme.turso.io".to_string(),
                keyring_token_ref: "dbboard.cloud-turso.token".to_string(),
            }
        );
    }

    #[test]
    fn a_remote_turso_entry_carries_no_inline_token() {
        // The discriminator is not enough on its own: a file that spelled the
        // token inline would parse as long as the reference were also there.
        // Serialising back is what proves the token has nowhere to live.
        let entry = ConnectionEntry {
            id: "cloud-turso".to_string(),
            name: "Turso Cloud".to_string(),
            kind: ConnectionKind::TursoRemote {
                url: "libsql://demo-acme.turso.io".to_string(),
                keyring_token_ref: "dbboard.cloud-turso.token".to_string(),
            },
            mcp_write: false,
            mcp_alias: None,
            color: None,
            tag: None,
            ssh: None,
        };
        let file = ConnectionFile {
            mcp_export: None,
            version: CONFIG_VERSION,
            connections: vec![entry],
        };
        let rendered = toml::to_string(&file).expect("serialises");
        assert!(rendered.contains(r#"kind = "turso-remote""#), "{rendered}");
        assert!(
            !rendered.contains("auth_token"),
            "no inline token field exists: {rendered}"
        );
    }

    #[test]
    fn remote_turso_refuses_an_ssh_tunnel() {
        assert!(!ConnectionKind::TursoRemote {
            url: "libsql://demo-acme.turso.io".to_string(),
            keyring_token_ref: "r".to_string(),
        }
        .supports_ssh_tunnel());
    }

    #[test]
    fn parses_a_d1_entry_with_optional_base_url_present() {
        let toml_src = r#"
version = 1

[[connections]]
id                = "prod-d1"
name              = "Prod D1"
kind              = "d1"
account_id        = "acct-123"
database_id       = "db-456"
base_url          = "https://api.cloudflare.com/client/v4"
keyring_token_ref = "dbboard.prod-d1.token"
"#;
        let file = ConnectionFile::parse(toml_src).expect("d1 entry parses");
        assert_eq!(
            file.connections[0].kind,
            ConnectionKind::D1 {
                account_id: "acct-123".to_string(),
                database_id: "db-456".to_string(),
                base_url: Some("https://api.cloudflare.com/client/v4".to_string()),
                keyring_token_ref: "dbboard.prod-d1.token".to_string(),
            }
        );
    }

    #[test]
    fn parses_a_d1_entry_with_optional_base_url_absent() {
        let toml_src = r#"
version = 1

[[connections]]
id                = "prod-d1"
name              = "Prod D1"
kind              = "d1"
account_id        = "acct-123"
database_id       = "db-456"
keyring_token_ref = "dbboard.prod-d1.token"
"#;
        let file = ConnectionFile::parse(toml_src).expect("d1 without base_url parses");
        match &file.connections[0].kind {
            ConnectionKind::D1 { base_url, .. } => assert!(base_url.is_none()),
            other => panic!("expected D1, got {other:?}"),
        }
    }

    #[test]
    fn parses_a_terminusdb_entry() {
        let toml_src = r#"
version = 1

[[connections]]
id                   = "graph"
name                 = "Graph"
kind                 = "terminusdb"
base_url             = "http://127.0.0.1:6363"
organization         = "team"
database             = "shop"
user                 = "admin"
keyring_password_ref = "dbboard.graph.password"
"#;
        let file = ConnectionFile::parse(toml_src).expect("terminusdb entry parses");
        assert_eq!(
            file.connections[0].kind,
            ConnectionKind::TerminusDb {
                base_url: "http://127.0.0.1:6363".to_string(),
                organization: Some("team".to_string()),
                database: Some("shop".to_string()),
                user: "admin".to_string(),
                keyring_password_ref: "dbboard.graph.password".to_string(),
            }
        );
        assert_eq!(file.connections[0].kind.adapter_label(), "TerminusDB");
        assert!(!file.connections[0].kind.supports_ssh_tunnel());
    }

    /// A server-wide connection leaves both optional fields out of the file.
    #[test]
    fn a_terminusdb_entry_without_team_or_database_round_trips() {
        let kind = ConnectionKind::TerminusDb {
            base_url: "http://127.0.0.1:6363".to_string(),
            organization: None,
            database: None,
            user: "admin".to_string(),
            keyring_password_ref: "dbboard.graph.password".to_string(),
        };
        let written = toml::to_string(&kind).expect("serialises");
        assert!(written.contains(r#"kind = "terminusdb""#), "{written}");
        assert!(!written.contains("organization"), "{written}");
        assert!(!written.contains("database"), "{written}");
        assert!(!written.contains("password ="), "{written}");
    }

    #[test]
    fn parses_a_datomic_entry() {
        let toml_src = r#"
version = 1

[[connections]]
id       = "facts"
name     = "Facts"
kind     = "datomic"
base_url = "http://localhost:8001"
storage  = "dev"
database = "shop"
"#;
        let file = ConnectionFile::parse(toml_src).expect("datomic entry parses");
        assert_eq!(
            file.connections[0].kind,
            ConnectionKind::Datomic {
                base_url: "http://localhost:8001".to_string(),
                storage: "dev".to_string(),
                database: Some("shop".to_string()),
            }
        );
        assert_eq!(file.connections[0].kind.adapter_label(), "Datomic");
        assert!(!file.connections[0].kind.supports_ssh_tunnel());
    }

    /// A server-wide connection leaves the database out of the file.
    #[test]
    fn a_datomic_entry_without_a_database_round_trips() {
        let kind = ConnectionKind::Datomic {
            base_url: "http://localhost:8001".to_string(),
            storage: "dev".to_string(),
            database: None,
        };
        let written = toml::to_string(&kind).expect("serialises");
        assert!(written.contains(r#"kind = "datomic""#), "{written}");
        assert!(!written.contains("database"), "{written}");
        assert!(!written.contains("keyring"), "{written}");
    }

    #[test]
    fn parses_a_neon_entry() {
        let toml_src = r#"
version = 1

[[connections]]
id              = "neon-prod"
name            = "Neon (prod)"
kind            = "neon"
keyring_url_ref = "dbboard.neon-prod.url"
"#;
        let file = ConnectionFile::parse(toml_src).expect("neon entry parses");
        assert_eq!(
            file.connections[0].kind,
            ConnectionKind::Neon {
                keyring_url_ref: "dbboard.neon-prod.url".to_string(),
            }
        );
    }

    #[test]
    fn parses_a_supabase_entry() {
        let toml_src = r#"
version = 1

[[connections]]
id              = "supabase-prod"
name            = "Supabase (prod)"
kind            = "supabase"
keyring_url_ref = "dbboard.supabase-prod.url"
"#;
        let file = ConnectionFile::parse(toml_src).expect("supabase entry parses");
        assert_eq!(
            file.connections[0].kind,
            ConnectionKind::Supabase {
                keyring_url_ref: "dbboard.supabase-prod.url".to_string(),
            }
        );
    }

    #[test]
    fn parses_an_aurora_dsql_entry() {
        // The TOML discriminator is the kebab-case literal "aurora-dsql"
        // (matches `dbboard_postgres::FLAVOR_AURORA_DSQL`); a snake_case
        // "aurora_dsql" would *not* parse.
        let toml_src = r#"
version = 1

[[connections]]
id              = "dsql-prod"
name            = "Aurora DSQL (prod)"
kind            = "aurora-dsql"
keyring_url_ref = "dbboard.dsql-prod.url"
"#;
        let file = ConnectionFile::parse(toml_src).expect("aurora-dsql entry parses");
        assert_eq!(
            file.connections[0].kind,
            ConnectionKind::AuroraDsql {
                keyring_url_ref: "dbboard.dsql-prod.url".to_string(),
            }
        );
    }

    #[test]
    fn parses_an_aurora_dsql_iam_entry() {
        // The discriminator is the kebab-case literal "aurora-dsql-iam".
        // All fields except the secret-key reference live inline; the
        // AWS secret access key itself is never in the file.
        let toml_src = r#"
version = 1

[[connections]]
id                     = "store-b"
name                   = "store-b"
kind                   = "aurora-dsql-iam"
endpoint               = "abc123.dsql.ap-northeast-1.on.aws"
region                 = "ap-northeast-1"
database               = "postgres"
username               = "admin"
access_key_id          = "AKIAEXAMPLE"
keyring_secret_key_ref = "dbboard.store-b.secret_key"
"#;
        let file = ConnectionFile::parse(toml_src).expect("aurora-dsql-iam entry parses");
        assert_eq!(
            file.connections[0].kind,
            ConnectionKind::AuroraDsqlIam {
                endpoint: "abc123.dsql.ap-northeast-1.on.aws".to_string(),
                region: "ap-northeast-1".to_string(),
                database: "postgres".to_string(),
                username: "admin".to_string(),
                access_key_id: "AKIAEXAMPLE".to_string(),
                keyring_secret_key_ref: "dbboard.store-b.secret_key".to_string(),
            }
        );
    }

    #[test]
    fn parses_a_firestore_entry_with_a_service_account() {
        let toml_src = r#"
version = 1

[[connections]]
id                          = "fs-prod"
name                        = "Firestore (prod)"
kind                        = "firestore"
project_id                  = "example-project"
keyring_service_account_ref = "dbboard.fs-prod.service_account"
"#;
        let file = ConnectionFile::parse(toml_src).expect("firestore entry parses");
        assert_eq!(
            file.connections[0].kind,
            ConnectionKind::Firestore {
                project_id: "example-project".to_string(),
                database_id: None,
                base_url: None,
                keyring_service_account_ref: Some("dbboard.fs-prod.service_account".to_string()),
            }
        );
    }

    /// The emulator has no credential at all — not an empty one. Every other
    /// secret-bearing kind makes its keychain reference mandatory; Firestore
    /// cannot, or a local emulator connection would be unrepresentable.
    #[test]
    fn parses_a_firestore_emulator_entry_with_no_credential_reference() {
        let toml_src = r#"
version = 1

[[connections]]
id          = "fs-local"
name        = "Firestore (emulator)"
kind        = "firestore"
project_id  = "demo-project"
database_id = "(default)"
base_url    = "http://127.0.0.1:8080"
"#;
        let file = ConnectionFile::parse(toml_src).expect("firestore emulator entry parses");
        assert_eq!(
            file.connections[0].kind,
            ConnectionKind::Firestore {
                project_id: "demo-project".to_string(),
                database_id: Some("(default)".to_string()),
                base_url: Some("http://127.0.0.1:8080".to_string()),
                keyring_service_account_ref: None,
            }
        );
    }

    /// Firestore is an HTTPS REST API, so there is no `host:port` to forward.
    /// Like D1, a tunnel on it is a configuration error rather than a
    /// silently-ignored field.
    #[test]
    fn firestore_refuses_an_ssh_tunnel() {
        assert!(!ConnectionKind::Firestore {
            project_id: "p".into(),
            database_id: None,
            base_url: None,
            keyring_service_account_ref: None,
        }
        .supports_ssh_tunnel());
        assert_eq!(
            ConnectionKind::Firestore {
                project_id: "p".into(),
                database_id: None,
                base_url: None,
                keyring_service_account_ref: None,
            }
            .adapter_label(),
            "Firestore"
        );
    }

    #[test]
    fn parses_a_mongodb_entry() {
        let toml_src = r#"
version = 1

[[connections]]
id              = "mongo-local"
name            = "Mongo (local)"
kind            = "mongodb"
keyring_url_ref = "dbboard.mongo-local.url"
database        = "dbboard_test"
"#;
        let file = ConnectionFile::parse(toml_src).expect("mongodb entry parses");
        assert_eq!(
            file.connections[0].kind,
            ConnectionKind::MongoDb {
                keyring_url_ref: "dbboard.mongo-local.url".to_string(),
                database: Some("dbboard_test".to_string()),
            }
        );
    }

    /// The URI can name the database in its path (`mongodb://host/dbname`), so
    /// the explicit field is optional — but only one of the two may be absent.
    /// The adapter refuses a connection that names neither rather than picking
    /// one, and that refusal belongs there, not here.
    #[test]
    fn parses_a_mongodb_entry_that_leaves_the_database_to_the_uri() {
        let toml_src = r#"
version = 1

[[connections]]
id              = "mongo-atlas"
name            = "Mongo (atlas)"
kind            = "mongodb"
keyring_url_ref = "dbboard.mongo-atlas.url"
"#;
        let file = ConnectionFile::parse(toml_src).expect("mongodb entry parses");
        assert_eq!(
            file.connections[0].kind,
            ConnectionKind::MongoDb {
                keyring_url_ref: "dbboard.mongo-atlas.url".to_string(),
                database: None,
            }
        );
    }

    /// A plain Redis entry needs only its keychain reference: a single
    /// server, labelled Redis, is what an entry that says nothing more means.
    #[test]
    fn parses_a_redis_entry_with_its_defaults() {
        let toml_src = r#"
version = 1

[[connections]]
id              = "cache"
name            = "Cache"
kind            = "redis"
keyring_url_ref = "dbboard.cache.url"
"#;
        let file = ConnectionFile::parse(toml_src).expect("redis entry parses");
        assert_eq!(
            file.connections[0].kind,
            ConnectionKind::Redis {
                keyring_url_ref: "dbboard.cache.url".to_string(),
                cluster: false,
                service: RedisService::Redis,
            }
        );
        assert_eq!(file.connections[0].kind.adapter_label(), "Redis");
    }

    #[test]
    fn a_redis_entry_names_its_service_and_cluster_mode() {
        for (service, expected, label) in [
            ("memorydb", RedisService::MemoryDb, "Amazon MemoryDB"),
            (
                "elasticache",
                RedisService::ElastiCache,
                "Amazon ElastiCache",
            ),
            ("valkey", RedisService::Valkey, "Valkey"),
            ("upstash", RedisService::Upstash, "Upstash"),
        ] {
            let toml_src = format!(
                "version = 1\n[[connections]]\nid = \"c\"\nname = \"C\"\nkind = \"redis\"\n\
                 keyring_url_ref = \"dbboard.c.url\"\ncluster = true\nservice = \"{service}\"\n"
            );
            let file = ConnectionFile::parse(&toml_src).expect("redis entry parses");
            let kind = &file.connections[0].kind;
            assert_eq!(
                *kind,
                ConnectionKind::Redis {
                    keyring_url_ref: "dbboard.c.url".to_string(),
                    cluster: true,
                    service: expected,
                }
            );
            assert_eq!(kind.adapter_label(), label);
            assert!(
                kind.supports_ssh_tunnel(),
                "{service} can be reached through a bastion"
            );
        }
    }

    /// A managed store usually lives inside a private network, so the bastion
    /// block is accepted on a Redis-compatible entry (ADR-0166).
    #[test]
    fn a_redis_entry_may_carry_an_ssh_block() {
        let toml_src = r#"
version = 1
[[connections]]
id   = "cache"
name = "Cache"
kind = "redis"
keyring_url_ref = "dbboard.cache.url"
service = "memorydb"

[connections.ssh]
host = "bastion.example"
user = "deploy"
key_path = "/k"
fingerprint = "SHA256:abc"
"#;
        let file = ConnectionFile::parse(toml_src).expect("redis + ssh parses");
        assert_eq!(
            file.connections[0].ssh.as_ref().map(|s| s.host.as_str()),
            Some("bastion.example")
        );
    }

    /// The defaults are left out of the file, so an entry written by this
    /// build reads the same in one that predates `service`.
    #[test]
    fn a_plain_redis_entry_writes_no_defaults() {
        let kind = ConnectionKind::Redis {
            keyring_url_ref: "dbboard.cache.url".to_string(),
            cluster: false,
            service: RedisService::Redis,
        };
        let written = toml::to_string(&kind).expect("serialise");
        assert!(!written.contains("cluster"), "{written}");
        assert!(!written.contains("service"), "{written}");
    }

    /// `MongoDB` *is* a TCP protocol on `host:port`, so unlike D1 and Firestore
    /// the refusal is not "there is nothing to forward". It is that a
    /// `mongodb://` URI may name several hosts and `mongodb+srv://` resolves a
    /// whole replica set out of DNS; rewriting one host to a loopback forward
    /// would leave the driver talking to a different node than the one the
    /// tunnel fronts, and failing over to the untunnelled ones. Better refused
    /// than quietly wrong (ADR-0069).
    #[test]
    fn mongodb_refuses_an_ssh_tunnel() {
        let kind = ConnectionKind::MongoDb {
            keyring_url_ref: "r".into(),
            database: None,
        };
        assert!(!kind.supports_ssh_tunnel());
        assert_eq!(kind.adapter_label(), "MongoDB");
    }

    #[test]
    fn parses_a_postgres_entry() {
        let toml_src = r#"
version = 1

[[connections]]
id              = "neon-staging"
name            = "Neon Staging"
kind            = "postgres"
keyring_url_ref = "dbboard.neon-staging.url"
"#;
        let file = ConnectionFile::parse(toml_src).expect("postgres entry parses");
        assert_eq!(
            file.connections[0].kind,
            ConnectionKind::Postgres {
                keyring_url_ref: "dbboard.neon-staging.url".to_string(),
            }
        );
    }

    #[test]
    fn parses_a_mysql_entry() {
        let toml_src = r#"
version = 1

[[connections]]
id              = "shop-mysql"
name            = "Shop MySQL"
kind            = "mysql"
keyring_url_ref = "dbboard.shop-mysql.url"
"#;
        let file = ConnectionFile::parse(toml_src).expect("mysql entry parses");
        assert_eq!(
            file.connections[0].kind,
            ConnectionKind::MySql {
                keyring_url_ref: "dbboard.shop-mysql.url".to_string(),
            }
        );
    }

    #[test]
    fn parses_a_dolt_entry() {
        let toml_src = r#"
version = 1

[[connections]]
id              = "ledger-dolt"
name            = "Ledger"
kind            = "dolt"
keyring_url_ref = "dbboard.ledger-dolt.url"
"#;
        let file = ConnectionFile::parse(toml_src).expect("dolt entry parses");
        let kind = &file.connections[0].kind;
        assert_eq!(
            kind,
            &ConnectionKind::Dolt {
                keyring_url_ref: "dbboard.ledger-dolt.url".to_string(),
            }
        );
        // Dolt is reached over the MySQL wire, so it takes a bastion the way
        // a `mysql` connection does.
        assert!(kind.supports_ssh_tunnel());
        assert_eq!(kind.adapter_label(), "Dolt");
    }

    #[test]
    fn unknown_kind_is_a_parse_error() {
        // `oracle` is a genuinely unsupported engine — using a real-but-absent
        // adapter name keeps this a true "unknown kind" test even as new kinds
        // (mysql, …) graduate into the enum.
        let toml_src = r#"
version = 1

[[connections]]
id   = "bogus"
name = "Bogus"
kind = "oracle"
"#;
        let err = ConnectionFile::parse(toml_src).expect_err("unknown kind must fail");
        assert!(matches!(err, ConfigError::Parse(_)));
    }

    #[test]
    fn duplicate_id_is_rejected_loudly() {
        let toml_src = r#"
version = 1

[[connections]]
id   = "dup"
name = "First"
kind = "turso"
path = ":memory:"

[[connections]]
id   = "dup"
name = "Second"
kind = "turso"
path = "/tmp/x.db"
"#;
        let err = ConnectionFile::parse(toml_src).expect_err("duplicate id must fail");
        match err {
            ConfigError::DuplicateId(id) => assert_eq!(id, "dup"),
            other => panic!("expected DuplicateId, got {other:?}"),
        }
    }

    #[test]
    fn unsupported_version_is_rejected() {
        let toml_src = r#"
version = 2

[[connections]]
id   = "x"
name = "X"
kind = "turso"
path = ":memory:"
"#;
        let err = ConnectionFile::parse(toml_src).expect_err("v2 must be rejected");
        match err {
            ConfigError::UnsupportedVersion(v) => assert_eq!(v, 2),
            other => panic!("expected UnsupportedVersion, got {other:?}"),
        }
    }

    #[test]
    fn missing_version_field_is_a_parse_error() {
        let toml_src = r#"
[[connections]]
id   = "x"
name = "X"
kind = "turso"
path = ":memory:"
"#;
        let err = ConnectionFile::parse(toml_src).expect_err("missing version must fail");
        assert!(matches!(err, ConfigError::Parse(_)));
    }

    /// Every entry here is unmarked and agent-invisible; the fields those two
    /// features add are round-tripped by their own tests. What this one is for
    /// is the `kind` table, which is the part that differs per adapter.
    fn plain(id: &str, name: &str, kind: ConnectionKind) -> ConnectionEntry {
        ConnectionEntry {
            mcp_alias: None,
            color: None,
            tag: None,
            mcp_write: false,
            ssh: None,
            id: id.to_string(),
            name: name.to_string(),
            kind,
        }
    }

    #[test]
    fn serialize_then_parse_is_identity_for_every_kind() {
        let original = ConnectionFile {
            mcp_export: None,
            version: CONFIG_VERSION,
            connections: vec![
                plain(
                    "local-turso",
                    "Local libSQL",
                    ConnectionKind::Turso {
                        path: ":memory:".to_string(),
                    },
                ),
                plain(
                    "prod-d1",
                    "Prod D1",
                    ConnectionKind::D1 {
                        account_id: "acct".to_string(),
                        database_id: "db".to_string(),
                        base_url: Some("https://example.test".to_string()),
                        keyring_token_ref: "dbboard.prod-d1.token".to_string(),
                    },
                ),
                plain(
                    "neon",
                    "Neon",
                    ConnectionKind::Postgres {
                        keyring_url_ref: "dbboard.neon.url".to_string(),
                    },
                ),
                plain(
                    "shop-mysql",
                    "Shop MySQL",
                    ConnectionKind::MySql {
                        keyring_url_ref: "dbboard.shop-mysql.url".to_string(),
                    },
                ),
                plain(
                    "ledger-dolt",
                    "Ledger",
                    ConnectionKind::Dolt {
                        keyring_url_ref: "dbboard.ledger-dolt.url".to_string(),
                    },
                ),
                plain(
                    "neon-managed",
                    "Neon (managed)",
                    ConnectionKind::Neon {
                        keyring_url_ref: "dbboard.neon-managed.url".to_string(),
                    },
                ),
                plain(
                    "supabase-prod",
                    "Supabase (prod)",
                    ConnectionKind::Supabase {
                        keyring_url_ref: "dbboard.supabase-prod.url".to_string(),
                    },
                ),
                plain(
                    "dsql-prod",
                    "Aurora DSQL (prod)",
                    ConnectionKind::AuroraDsql {
                        keyring_url_ref: "dbboard.dsql-prod.url".to_string(),
                    },
                ),
                plain(
                    "dsql-iam",
                    "Aurora DSQL (IAM)",
                    ConnectionKind::AuroraDsqlIam {
                        endpoint: "abc123.dsql.ap-northeast-1.on.aws".to_string(),
                        region: "ap-northeast-1".to_string(),
                        database: "postgres".to_string(),
                        username: "admin".to_string(),
                        access_key_id: "AKIAEXAMPLE".to_string(),
                        keyring_secret_key_ref: "dbboard.dsql-iam.secret_key".to_string(),
                    },
                ),
            ],
        };
        let serialized = toml::to_string(&original).expect("serialize");
        let reparsed = ConnectionFile::parse(&serialized).expect("re-parse");
        assert_eq!(original, reparsed);
    }

    /// A grep-level guard: even when the caller injects values that
    /// *look* like secrets into the non-secret fields, the schema never
    /// surfaces them under a key named `token`, `password`, or `secret`
    /// in the serialized TOML. The only secret-adjacent keys are
    /// `keyring_token_ref` / `keyring_url_ref`, which by design carry
    /// keychain *references*, not material.
    #[test]
    fn serialized_toml_has_no_secret_value_keys() {
        let file = ConnectionFile {
            mcp_export: None,
            version: CONFIG_VERSION,
            connections: vec![ConnectionEntry {
                mcp_alias: None,
                color: None,
                tag: None,
                mcp_write: false,
                ssh: None,
                id: "prod-d1".to_string(),
                name: "Prod D1".to_string(),
                kind: ConnectionKind::D1 {
                    account_id: "acct".to_string(),
                    database_id: "db".to_string(),
                    base_url: None,
                    keyring_token_ref: "dbboard.prod-d1.token".to_string(),
                },
            }],
        };
        let serialized = toml::to_string(&file).expect("serialize");
        for forbidden_key in ["token =", "password =", "secret ="] {
            assert!(
                !serialized.contains(forbidden_key),
                "serialized TOML must not expose a `{forbidden_key}` field: {serialized}"
            );
        }
        // `keyring_token_ref =` is fine (and required), so the assertion
        // above must use the exact-key form ("token =" not "token").
        assert!(serialized.contains("keyring_token_ref ="));
    }

    #[test]
    fn omitted_base_url_is_not_emitted_during_serialization() {
        let file = ConnectionFile {
            mcp_export: None,
            version: CONFIG_VERSION,
            connections: vec![ConnectionEntry {
                mcp_alias: None,
                color: None,
                tag: None,
                mcp_write: false,
                ssh: None,
                id: "d1".to_string(),
                name: "D1".to_string(),
                kind: ConnectionKind::D1 {
                    account_id: "a".to_string(),
                    database_id: "b".to_string(),
                    base_url: None,
                    keyring_token_ref: "dbboard.d1.token".to_string(),
                },
            }],
        };
        let serialized = toml::to_string(&file).expect("serialize");
        assert!(
            !serialized.contains("base_url"),
            "absent base_url must not be emitted: {serialized}"
        );
    }

    fn pg_ssh_toml() -> &'static str {
        r#"
version = 1

[[connections]]
id   = "work-mysql"
name = "Work MySQL"
kind = "mysql"
keyring_url_ref = "dbboard.work-mysql.url"

[connections.ssh]
host = "bastion.example"
port = 2222
user = "deploy"
key_path = "/home/user/.ssh/id_ed25519"
keyring_passphrase_ref = "dbboard.work-mysql.ssh_passphrase"
fingerprint = "SHA256:abc123def456"
"#
    }

    #[test]
    fn parses_a_connection_with_an_ssh_tunnel_block() {
        let file = ConnectionFile::parse(pg_ssh_toml()).expect("ssh entry parses");
        let ssh = file.connections[0].ssh.as_ref().expect("ssh block present");
        assert_eq!(ssh.host, "bastion.example");
        assert_eq!(ssh.port, 2222);
        assert_eq!(ssh.user, "deploy");
        assert_eq!(ssh.key_path.as_deref(), Some("/home/user/.ssh/id_ed25519"));
        assert_eq!(
            ssh.keyring_passphrase_ref.as_deref(),
            Some("dbboard.work-mysql.ssh_passphrase")
        );
        assert_eq!(ssh.fingerprint.as_deref(), Some("SHA256:abc123def456"));
        assert!(ssh.keyring_password_ref.is_none());
        assert!(ssh.known_hosts.is_none());
    }

    #[test]
    fn ssh_port_defaults_to_22_when_omitted() {
        let toml_src = r#"
version = 1

[[connections]]
id   = "pg"
name = "PG"
kind = "postgres"
keyring_url_ref = "dbboard.pg.url"

[connections.ssh]
host = "bastion.example"
user = "deploy"
keyring_password_ref = "dbboard.pg.ssh_password"
known_hosts = "/home/user/.ssh/known_hosts"
"#;
        let file = ConnectionFile::parse(toml_src).expect("parses");
        assert_eq!(file.connections[0].ssh.as_ref().unwrap().port, 22);
    }

    #[test]
    fn ssh_block_round_trips_through_serialization() {
        let original = ConnectionFile::parse(pg_ssh_toml()).expect("parse");
        let serialized = toml::to_string(&original).expect("serialize");
        let reparsed = ConnectionFile::parse(&serialized).expect("re-parse");
        assert_eq!(original, reparsed);
    }

    #[test]
    fn ssh_tunnel_on_a_non_tunnelable_kind_is_rejected() {
        // Turso is a local file — an ssh tunnel makes no sense and must be a
        // hard error, not silently ignored.
        let toml_src = r#"
version = 1

[[connections]]
id   = "local"
name = "Local"
kind = "turso"
path = ":memory:"

[connections.ssh]
host = "bastion.example"
user = "deploy"
key_path = "/k"
fingerprint = "SHA256:abc"
"#;
        let err = ConnectionFile::parse(toml_src).expect_err("turso + ssh must fail");
        assert!(matches!(err, ConfigError::SshUnsupportedKind { .. }));
    }

    #[test]
    fn ssh_with_two_auth_methods_is_rejected() {
        let toml_src = r#"
version = 1

[[connections]]
id   = "pg"
name = "PG"
kind = "postgres"
keyring_url_ref = "dbboard.pg.url"

[connections.ssh]
host = "bastion.example"
user = "deploy"
key_path = "/k"
keyring_password_ref = "dbboard.pg.ssh_password"
fingerprint = "SHA256:abc"
"#;
        let err = ConnectionFile::parse(toml_src).expect_err("two auth methods must fail");
        assert!(matches!(err, ConfigError::SshInvalid { .. }));
    }

    #[test]
    fn ssh_without_a_host_key_policy_is_rejected() {
        let toml_src = r#"
version = 1

[[connections]]
id   = "pg"
name = "PG"
kind = "postgres"
keyring_url_ref = "dbboard.pg.url"

[connections.ssh]
host = "bastion.example"
user = "deploy"
key_path = "/k"
"#;
        let err = ConnectionFile::parse(toml_src).expect_err("no host-key policy must fail");
        assert!(matches!(err, ConfigError::SshInvalid { .. }));
    }

    #[test]
    fn serialized_ssh_block_has_no_secret_value_keys() {
        // The passphrase/password live behind keyring refs; even the ref key
        // names must not trip the `password =` / `secret =` grep guard.
        let file = ConnectionFile::parse(pg_ssh_toml()).expect("parse");
        let serialized = toml::to_string(&file).expect("serialize");
        for forbidden_key in ["password =", "passphrase =", "secret =", "token ="] {
            assert!(
                !serialized.contains(forbidden_key),
                "serialized ssh block must not expose `{forbidden_key}`: {serialized}"
            );
        }
        assert!(serialized.contains("keyring_passphrase_ref ="));
    }

    #[test]
    fn ssh_keyring_refs_lists_only_the_secret_references() {
        let ssh = SshTunnelToml {
            host: "h".into(),
            port: 22,
            user: "u".into(),
            key_path: Some("/k".into()),
            keyring_passphrase_ref: Some("dbboard.x.ssh_passphrase".into()),
            keyring_password_ref: None,
            fingerprint: Some("SHA256:abc".into()),
            known_hosts: None,
        };
        assert_eq!(ssh.keyring_refs(), vec!["dbboard.x.ssh_passphrase"]);

        let key_only = SshTunnelToml {
            keyring_passphrase_ref: None,
            ..ssh
        };
        assert!(key_only.keyring_refs().is_empty());
    }

    // `mcp_write` (ADR-0087) gates the dbboard-mcp write tools per connection.
    // Every existing `connections.toml` predates the key, so absence has to
    // mean "read-only" rather than a parse error.

    #[test]
    fn mcp_write_defaults_to_false_when_absent() {
        let file = ConnectionFile::parse(pg_ssh_toml()).expect("parses");
        assert!(
            !file.connections[0].mcp_write,
            "a connection that never opted in must not be writable"
        );
    }

    #[test]
    fn mcp_write_opt_in_parses() {
        let toml_src = r#"
version = 1

[[connections]]
id   = "pg"
name = "PG"
kind = "postgres"
keyring_url_ref = "dbboard.pg.url"
mcp_write = true
"#;
        let file = ConnectionFile::parse(toml_src).expect("parses");
        assert!(file.connections[0].mcp_write);
    }

    #[test]
    fn mcp_write_round_trips_and_stays_before_the_ssh_table() {
        let toml_src = r#"
version = 1

[[connections]]
id   = "work-mysql"
name = "Work MySQL"
kind = "mysql"
keyring_url_ref = "dbboard.work-mysql.url"
mcp_write = true

[connections.ssh]
host = "bastion.example"
user = "deploy"
keyring_password_ref = "dbboard.work-mysql.ssh_password"
known_hosts = "/home/user/.ssh/known_hosts"
"#;
        let original = ConnectionFile::parse(toml_src).expect("parse");
        let serialized = toml::to_string(&original).expect("serialize");
        // TOML requires scalars before tables: emitting `mcp_write` after
        // `[connections.ssh]` would put it inside the tunnel table instead.
        let write_at = serialized.find("mcp_write").expect("key is emitted");
        let ssh_at = serialized
            .find("[connections.ssh]")
            .expect("ssh table is emitted");
        assert!(
            write_at < ssh_at,
            "mcp_write must precede the ssh table: {serialized}"
        );
        assert_eq!(
            original,
            ConnectionFile::parse(&serialized).expect("re-parse")
        );
    }

    #[test]
    fn read_only_connections_do_not_gain_an_mcp_write_key() {
        // Serialization rewrites the whole file. Emitting `mcp_write = false`
        // for every entry would churn every existing config on first save.
        let file = ConnectionFile::parse(pg_ssh_toml()).expect("parse");
        let serialized = toml::to_string(&file).expect("serialize");
        assert!(
            !serialized.contains("mcp_write"),
            "the default must stay absent from disk: {serialized}"
        );
    }

    // `mcp_alias` (ADR-0088) is the name an AI agent sees instead of the id.
    // Ids routinely carry a host and an account (`app@db.internal`), and the
    // id is on the very first tool result an agent produces.

    #[test]
    fn mcp_alias_is_absent_by_default() {
        let file = ConnectionFile::parse(pg_ssh_toml()).expect("parses");
        assert_eq!(
            file.connections[0].mcp_alias, None,
            "no alias means the id is used, which is today's behaviour"
        );
    }

    #[test]
    fn mcp_alias_round_trips_and_stays_before_the_ssh_table() {
        let toml_src = r#"
version = 1

[[connections]]
id   = "work-mysql"
name = "Work MySQL"
kind = "mysql"
keyring_url_ref = "dbboard.work-mysql.url"
mcp_alias = "shop-db"

[connections.ssh]
host = "bastion.example"
user = "deploy"
keyring_password_ref = "dbboard.work-mysql.ssh_password"
known_hosts = "/home/user/.ssh/known_hosts"
"#;
        let original = ConnectionFile::parse(toml_src).expect("parse");
        assert_eq!(
            original.connections[0].mcp_alias.as_deref(),
            Some("shop-db")
        );

        let serialized = toml::to_string(&original).expect("serialize");
        // Same TOML constraint as `mcp_write`: a scalar emitted after
        // `[connections.ssh]` would land inside the tunnel table.
        let alias_at = serialized.find("mcp_alias").expect("key is emitted");
        let ssh_at = serialized
            .find("[connections.ssh]")
            .expect("ssh table is emitted");
        assert!(
            alias_at < ssh_at,
            "mcp_alias must precede the ssh table: {serialized}"
        );
        assert_eq!(
            original,
            ConnectionFile::parse(&serialized).expect("re-parse")
        );
    }

    #[test]
    fn connections_without_an_alias_do_not_gain_the_key() {
        let file = ConnectionFile::parse(pg_ssh_toml()).expect("parse");
        let serialized = toml::to_string(&file).expect("serialize");
        assert!(
            !serialized.contains("mcp_alias"),
            "the default must stay absent from disk: {serialized}"
        );
    }

    // --- the MCP export permission (ADR-0140) ------------------------

    #[test]
    fn a_file_without_the_export_table_leaves_the_permission_unset() {
        let file = ConnectionFile::parse(pg_ssh_toml()).expect("parse");
        assert_eq!(file.mcp_export, None, "absent must mean off, not a default");
        let serialized = toml::to_string(&file).expect("serialize");
        assert!(
            !serialized.contains("mcp_export"),
            "an unset permission must not be written back: {serialized}"
        );
    }

    #[test]
    fn the_export_directory_round_trips() {
        let toml_src = r#"
version = 1

[mcp_export]
dir = "/srv/dbboard-exports"

[[connections]]
id = "one"
name = "One"
kind = "turso"
path = "/tmp/one.db"
"#;
        let file = ConnectionFile::parse(toml_src).expect("parse");
        let export = file.mcp_export.clone().expect("permission present");
        assert_eq!(export.dir, PathBuf::from("/srv/dbboard-exports"));

        // The whole point of the round trip: `ConnectionAdmin` rewrites this
        // file from the struct on every connection edit. A permission that
        // did not survive that would be revoked by an unrelated write.
        let serialized = toml::to_string(&file).expect("serialize");
        let back = ConnectionFile::parse(&serialized).expect("reparse");
        assert_eq!(back, file);
        // The table must precede the array of tables, or it reads on disk as
        // though it belonged to the last connection.
        let table = serialized.find("[mcp_export]").expect("table emitted");
        let array = serialized.find("[[connections]]").expect("array emitted");
        assert!(table < array, "ordering wrong: {serialized}");
    }
}
