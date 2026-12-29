//! Pointing a resolved connection at another database (ADR-0162).
//!
//! A Postgres connection is bound to one database. Showing a server's other
//! databases means opening each with the same credentials, which is a
//! different database name in the same URL. MySQL takes the same rewrite: there
//! it changes the default database, so unqualified SQL resolves against the one
//! the person picked.
//!
//! Kept apart from `config.rs`, which resolves *which* connection, because this
//! answers a different question: given one, *which database inside it*.

use dbboard_core::{DbError, DbResult};

use crate::BackendConfig;

/// `config` with its database replaced by `database`.
///
/// # Errors
///
/// [`DbError::Capability`] for engines that hold one database per connection
/// (libSQL, Aurora DSQL, Firestore), and
/// [`DbError::Connection`] when the stored URL cannot be parsed.
pub fn scoped_to_database(config: BackendConfig, database: &str) -> DbResult<BackendConfig> {
    // Blank cannot mean "the default": a caller that asks for a database and
    // gets whichever one the server falls back to would show the wrong tables.
    if database.trim().is_empty() {
        return Err(DbError::Connection("a database name is required".into()));
    }
    Ok(match config {
        BackendConfig::Postgres { url, ssh } => BackendConfig::Postgres {
            url: with_database(&url, database)?,
            ssh,
        },
        BackendConfig::Neon { url, ssh } => BackendConfig::Neon {
            url: with_database(&url, database)?,
            ssh,
        },
        BackendConfig::Supabase { url, ssh } => BackendConfig::Supabase {
            url: with_database(&url, database)?,
            ssh,
        },
        BackendConfig::MySql { url, ssh } => BackendConfig::MySql {
            url: with_database(&url, database)?,
            ssh,
        },
        BackendConfig::Dolt { url, ssh } => BackendConfig::Dolt {
            url: with_database(&url, database)?,
            ssh,
        },
        // `MongoDB` names its database in a field of its own, which wins over
        // the URI's path, so the URI (and the password in it) is left alone.
        BackendConfig::MongoDb(mut mongo) => {
            mongo.database = Some(database.to_owned());
            BackendConfig::MongoDb(mongo)
        }
        // A TerminusDB database is a path segment, set on its own field.
        BackendConfig::TerminusDb(mut terminus) => {
            terminus.database = Some(database.to_owned());
            BackendConfig::TerminusDb(terminus)
        }
        // A Datomic database is part of the alias the adapter builds.
        BackendConfig::Datomic(mut datomic) => {
            datomic.database = Some(database.to_owned());
            BackendConfig::Datomic(datomic)
        }
        // The tree lists D1 databases by name; the adapter looks the id up.
        BackendConfig::D1(mut d1) => {
            d1.database_id = String::new();
            d1.database_name = Some(database.to_owned());
            BackendConfig::D1(d1)
        }
        _ => {
            return Err(DbError::Capability(
                "this connection holds a single database".into(),
            ))
        }
    })
}

/// The database `config` was saved with, decoded, or `None` when it names none
/// or the engine holds a single database (ADR-0162). The UI reads this to keep
/// a connection saved with a database looking exactly as it did, and to offer
/// every database only for one saved without.
#[must_use]
pub fn configured_database(config: &BackendConfig) -> Option<String> {
    if let BackendConfig::MongoDb(mongo) = config {
        // The same precedence the adapter applies when it connects.
        return mongo
            .database
            .clone()
            .filter(|db| !db.trim().is_empty())
            .or_else(|| mongo_uri_database(&mongo.uri));
    }
    if let BackendConfig::TerminusDb(terminus) = config {
        return terminus.database.clone().filter(|db| !db.trim().is_empty());
    }
    if let BackendConfig::Datomic(datomic) = config {
        return datomic.database.clone().filter(|db| !db.trim().is_empty());
    }
    if let BackendConfig::D1(d1) = config {
        let id = d1.database_id.trim();
        return if id.is_empty() {
            d1.database_name.clone()
        } else {
            Some(id.to_owned())
        };
    }
    let (BackendConfig::Postgres { url, .. }
    | BackendConfig::Neon { url, .. }
    | BackendConfig::Supabase { url, .. }
    | BackendConfig::MySql { url, .. }
    | BackendConfig::Dolt { url, .. }) = config
    else {
        return None;
    };
    // The same reading the edit form uses, so the two never disagree about
    // what a connection was saved with.
    dbboard_config::parse_dsn(url)
        .map(|parts| parts.database)
        .filter(|db| !db.is_empty())
}

/// Where a Postgres-family connection saved without a database opens.
const POSTGRES_MAINTENANCE_DATABASE: &str = "postgres";

/// `config`, made connectable when it names no database (ADR-0162).
///
/// A Postgres server given no database falls back to one named after the
/// user, which rarely exists. The `postgres` maintenance database does on a
/// self-hosted server, Neon and Supabase, so a connection saved without a
/// database opens there and lists the rest. A saved database is never
/// overridden, and every other engine passes through unchanged.
///
/// # Errors
///
/// Only what [`scoped_to_database`] returns for an unparseable URL.
pub fn with_listing_default(config: BackendConfig) -> DbResult<BackendConfig> {
    let postgres_family = matches!(
        config,
        BackendConfig::Postgres { .. }
            | BackendConfig::Neon { .. }
            | BackendConfig::Supabase { .. }
    );
    if postgres_family && configured_database(&config).is_none() {
        scoped_to_database(config, POSTGRES_MAINTENANCE_DATABASE)
    } else {
        Ok(config)
    }
}

/// The database a `mongodb://` or `mongodb+srv://` URI names in its path.
///
/// Read by hand rather than with the URL parser, which rejects the
/// comma-separated host list of a replica set. The path is whatever follows
/// the first `/` after the authority, up to the options.
fn mongo_uri_database(uri: &str) -> Option<String> {
    let rest = uri.split_once("://")?.1;
    let path = rest.split_once('/')?.1;
    let name = path.split('?').next().unwrap_or_default();
    let decoded = percent_encoding::percent_decode_str(name)
        .decode_utf8()
        .ok()?
        .into_owned();
    (!decoded.is_empty()).then_some(decoded)
}

/// `url` with its path replaced by `database` as one percent-encoded segment.
/// The error never carries the URL: it embeds the password.
fn with_database(url: &str, database: &str) -> DbResult<String> {
    let mut parsed = url::Url::parse(url)
        .map_err(|_| DbError::Connection("the stored connection URL is not valid".into()))?;
    parsed
        .path_segments_mut()
        .map_err(|()| DbError::Connection("the stored connection URL has no host".into()))?
        .clear()
        .push(database);
    Ok(parsed.into())
}

#[cfg(test)]
mod tests {
    use super::{configured_database, scoped_to_database, with_listing_default};
    use crate::BackendConfig;
    use dbboard_core::DbError;
    use dbboard_d1::D1Config;
    use dbboard_mongodb::MongoConfig;

    fn url_of(config: &BackendConfig) -> &str {
        match config {
            BackendConfig::Postgres { url, .. }
            | BackendConfig::Neon { url, .. }
            | BackendConfig::Supabase { url, .. }
            | BackendConfig::MySql { url, .. }
            | BackendConfig::Dolt { url, .. } => url,
            _ => panic!("not a URL-shaped backend"),
        }
    }

    #[test]
    fn a_postgres_url_gets_the_new_database_and_keeps_everything_else() {
        let config = BackendConfig::Postgres {
            url: "postgres://app:s%40cret@db.internal:5432/shop?sslmode=require".into(),
            ssh: None,
        };
        let scoped = scoped_to_database(config, "crm").expect("scoped");
        assert_eq!(
            url_of(&scoped),
            "postgres://app:s%40cret@db.internal:5432/crm?sslmode=require"
        );
    }

    /// The case this exists for: a connection saved with no database at all.
    #[test]
    fn a_url_with_no_database_gains_one() {
        let config = BackendConfig::Neon {
            url: "postgres://app@ep-x.neon.tech".into(),
            ssh: None,
        };
        let scoped = scoped_to_database(config, "analytics").expect("scoped");
        assert_eq!(url_of(&scoped), "postgres://app@ep-x.neon.tech/analytics");
    }

    /// A database name is an identifier, not a path. `a/b` or a space must
    /// reach the server as the name it is, not as two path segments.
    #[test]
    fn the_name_is_percent_encoded() {
        let config = BackendConfig::Supabase {
            url: "postgres://app@h:5432/postgres".into(),
            ssh: None,
        };
        let scoped = scoped_to_database(config, "my db/2").expect("scoped");
        assert_eq!(url_of(&scoped), "postgres://app@h:5432/my%20db%2F2");
    }

    #[test]
    fn mysql_changes_its_default_database() {
        let config = BackendConfig::MySql {
            url: "mysql://app@h:3306?ssl-mode=disabled".into(),
            ssh: None,
        };
        let scoped = scoped_to_database(config, "shop").expect("scoped");
        assert_eq!(url_of(&scoped), "mysql://app@h:3306/shop?ssl-mode=disabled");
    }

    /// Dolt is listed and scoped exactly like MySQL (ADR-0191): one server,
    /// many databases, the picked one becomes the default.
    #[test]
    fn dolt_changes_its_default_database_and_reads_it_back() {
        let config = BackendConfig::Dolt {
            url: "mysql://root@h:3306?ssl-mode=disabled".into(),
            ssh: None,
        };
        assert_eq!(configured_database(&config), None);
        let scoped = scoped_to_database(config, "ledger").expect("scoped");
        assert!(matches!(scoped, BackendConfig::Dolt { .. }), "{scoped:?}");
        assert_eq!(
            url_of(&scoped),
            "mysql://root@h:3306/ledger?ssl-mode=disabled"
        );
        assert_eq!(configured_database(&scoped).as_deref(), Some("ledger"));
        // No maintenance-database default: like MySQL it opens without one.
        let listed = with_listing_default(BackendConfig::Dolt {
            url: "mysql://root@h:3306".into(),
            ssh: None,
        })
        .expect("ok");
        assert_eq!(url_of(&listed), "mysql://root@h:3306");
    }

    #[test]
    fn a_single_database_engine_refuses() {
        let err = scoped_to_database(BackendConfig::turso(":memory:"), "other")
            .expect_err("libSQL holds one database");
        assert!(matches!(err, DbError::Capability(_)), "{err:?}");
    }

    #[test]
    fn an_empty_name_is_refused_rather_than_meaning_the_default() {
        let config = BackendConfig::Postgres {
            url: "postgres://app@h/shop".into(),
            ssh: None,
        };
        let err = scoped_to_database(config, "  ").expect_err("blank");
        assert!(matches!(err, DbError::Connection(_)), "{err:?}");
    }

    /// What the connection was saved with, so the UI can tell "show this one
    /// database, as before" from "show every database it can reach".
    #[test]
    fn the_saved_database_is_read_back_decoded() {
        let named = BackendConfig::Postgres {
            url: "postgres://app@h:5432/my%20db?sslmode=require".into(),
            ssh: None,
        };
        assert_eq!(configured_database(&named).as_deref(), Some("my db"));

        let blank = BackendConfig::MySql {
            url: "mysql://app@h:3306?ssl-mode=disabled".into(),
            ssh: None,
        };
        assert_eq!(configured_database(&blank), None);

        let trailing_slash = BackendConfig::Neon {
            url: "postgres://app@h/".into(),
            ssh: None,
        };
        assert_eq!(configured_database(&trailing_slash), None);
    }

    /// An engine with one database per connection has nothing to choose
    /// between, so there is no "saved database" to report.
    #[test]
    fn a_single_database_engine_reports_none() {
        assert_eq!(configured_database(&BackendConfig::turso(":memory:")), None);
    }

    fn terminus(database: Option<&str>) -> BackendConfig {
        BackendConfig::TerminusDb(dbboard_terminusdb::TerminusConfig {
            base_url: "http://127.0.0.1:6363".into(),
            organization: None,
            database: database.map(str::to_owned),
            user: "admin".into(),
            password: "pw".into(),
        })
    }

    /// A server-wide TerminusDB connection opens one of the team's databases
    /// by setting its database field (ADR-0197).
    #[test]
    fn terminusdb_is_scoped_by_its_database_field() {
        let BackendConfig::TerminusDb(scoped) =
            scoped_to_database(terminus(None), "shop").expect("scoped")
        else {
            panic!("still TerminusDB")
        };
        assert_eq!(scoped.database.as_deref(), Some("shop"));
        assert_eq!(scoped.password, "pw");
    }

    #[test]
    fn terminusdb_reports_the_database_it_was_saved_with() {
        assert_eq!(
            configured_database(&terminus(Some("shop"))).as_deref(),
            Some("shop")
        );
        assert_eq!(configured_database(&terminus(None)), None);
        assert_eq!(configured_database(&terminus(Some(" "))), None);
    }

    fn datomic(database: Option<&str>) -> BackendConfig {
        BackendConfig::Datomic(dbboard_datomic::DatomicConfig {
            base_url: "http://localhost:8001".into(),
            storage: "dev".into(),
            database: database.map(str::to_owned),
        })
    }

    /// A server-wide Datomic connection opens one of the alias's databases
    /// by setting its database field (ADR-0199).
    #[test]
    fn datomic_is_scoped_by_its_database_field() {
        let BackendConfig::Datomic(scoped) =
            scoped_to_database(datomic(None), "shop").expect("scoped")
        else {
            panic!("still Datomic")
        };
        assert_eq!(scoped.database.as_deref(), Some("shop"));
        assert_eq!(scoped.storage, "dev");
    }

    #[test]
    fn datomic_reports_the_database_it_was_saved_with() {
        assert_eq!(
            configured_database(&datomic(Some("shop"))).as_deref(),
            Some("shop")
        );
        assert_eq!(configured_database(&datomic(None)), None);
        assert_eq!(configured_database(&datomic(Some(" "))), None);
    }

    /// A `MongoDB` connection chooses its database with a field of its own,
    /// so scoping sets that and leaves the URI — and its password — untouched
    /// (ADR-0187).
    #[test]
    fn mongodb_is_scoped_by_its_database_field() {
        let config = BackendConfig::MongoDb(MongoConfig {
            uri: "mongodb://app:pw@h1:27017,h2:27017/?replicaSet=rs0".into(),
            database: None,
        });
        let BackendConfig::MongoDb(scoped) = scoped_to_database(config, "shop").expect("scoped")
        else {
            panic!("still MongoDB")
        };
        assert_eq!(scoped.database.as_deref(), Some("shop"));
        assert_eq!(
            scoped.uri,
            "mongodb://app:pw@h1:27017,h2:27017/?replicaSet=rs0"
        );
    }

    /// The field wins over the URI, as the adapter decides; a URI path names
    /// one when the field is blank; neither means every database.
    #[test]
    fn mongodb_reports_the_database_it_was_saved_with() {
        let mongo = |uri: &str, database: Option<&str>| {
            BackendConfig::MongoDb(MongoConfig {
                uri: uri.into(),
                database: database.map(str::to_owned),
            })
        };
        let field = mongo("mongodb://h/shop", Some("crm"));
        assert_eq!(configured_database(&field).as_deref(), Some("crm"));
        let path = mongo(
            "mongodb+srv://app:pw@cluster0.x.net/my%20db?retryWrites=true",
            None,
        );
        assert_eq!(configured_database(&path).as_deref(), Some("my db"));
        let blank_field = mongo("mongodb://h1,h2/shop", Some("  "));
        assert_eq!(configured_database(&blank_field).as_deref(), Some("shop"));
        for none in [
            "mongodb://h:27017",
            "mongodb://h:27017/",
            "mongodb://h/?tls=true",
        ] {
            assert_eq!(configured_database(&mongo(none, None)), None, "{none}");
        }
    }

    fn d1(database_id: &str, database_name: Option<&str>) -> BackendConfig {
        BackendConfig::D1(D1Config {
            account_id: "acc".into(),
            database_id: database_id.into(),
            api_token: "token".into(),
            base_url: None,
            database_name: database_name.map(str::to_owned),
        })
    }

    /// D1 is scoped by name: the tree lists names, and the adapter finds the
    /// id from the account's list (ADR-0188).
    #[test]
    fn d1_is_scoped_by_name_and_drops_any_saved_id() {
        let BackendConfig::D1(scoped) = scoped_to_database(d1("", None), "shop").expect("scoped")
        else {
            panic!("still D1")
        };
        assert_eq!(scoped.database_name.as_deref(), Some("shop"));
        assert_eq!(scoped.database_id, "");
        assert_eq!(scoped.api_token, "token");
    }

    #[test]
    fn d1_reports_a_saved_id_and_otherwise_none() {
        assert_eq!(
            configured_database(&d1("0d5f-a1", None)).as_deref(),
            Some("0d5f-a1")
        );
        assert_eq!(configured_database(&d1(" ", None)), None);
        assert_eq!(
            configured_database(&d1("", Some("shop"))).as_deref(),
            Some("shop")
        );
    }

    /// A Postgres server falls back to a database named after the user when
    /// the URL names none, and that one rarely exists. `postgres` does, on a
    /// self-hosted server, Neon and Supabase alike, so a connection saved
    /// without a database opens there to list the rest.
    #[test]
    fn a_blank_postgres_connection_opens_the_maintenance_database() {
        let blank = BackendConfig::Neon {
            url: "postgres://app@ep-x.neon.tech?sslmode=require".into(),
            ssh: None,
        };
        let opened = with_listing_default(blank).expect("defaulted");
        assert_eq!(
            url_of(&opened),
            "postgres://app@ep-x.neon.tech/postgres?sslmode=require"
        );
    }

    /// A saved database is never overridden, and MySQL needs no default: one
    /// MySQL connection sees every database without being "in" any.
    #[test]
    fn a_named_database_and_mysql_are_left_alone() {
        let named = BackendConfig::Postgres {
            url: "postgres://app@h/shop".into(),
            ssh: None,
        };
        assert_eq!(
            url_of(&with_listing_default(named).expect("ok")),
            "postgres://app@h/shop"
        );
        let mysql = BackendConfig::MySql {
            url: "mysql://app@h:3306".into(),
            ssh: None,
        };
        assert_eq!(
            url_of(&with_listing_default(mysql).expect("ok")),
            "mysql://app@h:3306"
        );
    }
}
