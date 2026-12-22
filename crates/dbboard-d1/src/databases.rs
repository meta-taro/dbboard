//! The databases of a Cloudflare account, and finding one by name
//! (ADR-0188).
//!
//! A D1 connection is bound to one database id, but the API token that
//! reaches it can be one that reads the whole account. `GET
//! /accounts/{account}/d1/database` then lists every database there, which is
//! what the sidebar draws as a tree for a connection saved without an id.
//! Opening one of them names it, and the `/raw` endpoint wants its id, so the
//! name is looked up again in the same listing.
//!
//! Kept apart from `lib.rs`, which is about running SQL in one database; this
//! is about which database that is.

use dbboard_core::{DbError, DbResult};
use serde::Deserialize;

/// Databases asked for per page. Cloudflare's documented default is far
/// smaller than an account can hold, and every page is a round trip.
const PER_PAGE: u32 = 100;

/// Pages read before giving up. 50 × 100 is far beyond any account this
/// client is aimed at; the cap is there so a server that keeps answering
/// with a next page cannot keep the sidebar waiting forever.
pub(crate) const MAX_PAGES: u32 = 50;

/// One database of the account, as the list endpoint names it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct AccountDatabase {
    pub uuid: String,
    pub name: String,
}

/// One page of the list endpoint, narrowed to what is used.
#[derive(Debug, Deserialize)]
pub(crate) struct ListPage {
    pub success: bool,
    /// `null` on a refusal, which a plain `Vec` would not accept.
    #[serde(default)]
    pub result: Option<Vec<AccountDatabase>>,
    #[serde(default)]
    pub result_info: Option<ResultInfo>,
    #[serde(default)]
    pub errors: Vec<super::D1ApiError>,
}

impl ListPage {
    pub fn databases(&self) -> &[AccountDatabase] {
        self.result.as_deref().unwrap_or_default()
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct ResultInfo {
    #[serde(default)]
    pub total_count: Option<u64>,
}

/// The list endpoint's URL for `page` (counting from 1).
pub(crate) fn list_url(base: &str, account_id: &str, page: u32) -> String {
    let base = base.trim_end_matches('/');
    format!("{base}/accounts/{account_id}/d1/database?page={page}&per_page={PER_PAGE}")
}

/// Whether another page has to be read after one that brought the total
/// collected so far to `collected`.
///
/// An empty page always ends the walk, whatever the totals say. Without a
/// `total_count`, a full page means there may be more.
pub(crate) fn wants_next_page(page: &ListPage, collected: usize) -> bool {
    if page.databases().is_empty() {
        return false;
    }
    match page.result_info.as_ref().and_then(|info| info.total_count) {
        Some(total) => (collected as u64) < total,
        None => page.databases().len() >= PER_PAGE as usize,
    }
}

/// Names, sorted, for the tree.
pub(crate) fn names(databases: &[AccountDatabase]) -> Vec<String> {
    let mut names: Vec<String> = databases.iter().map(|db| db.name.clone()).collect();
    names.sort();
    names.dedup();
    names
}

/// The id of the database called `name`.
///
/// # Errors
///
/// [`DbError::Connection`] when no database has that name: the tree offered
/// a name that has since gone, or the token cannot see it.
pub(crate) fn id_of(databases: &[AccountDatabase], name: &str) -> DbResult<String> {
    databases
        .iter()
        .find(|db| db.name == name)
        .map(|db| db.uuid.clone())
        .ok_or_else(|| {
            DbError::Connection(format!(
                "no D1 database named {name} in this account, or the token cannot see it"
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn page(value: serde_json::Value) -> ListPage {
        serde_json::from_value(value).expect("parses")
    }

    fn db(uuid: &str, name: &str) -> AccountDatabase {
        AccountDatabase {
            uuid: uuid.into(),
            name: name.into(),
        }
    }

    #[test]
    fn the_list_url_names_the_account_and_the_page() {
        assert_eq!(
            list_url("https://api.cloudflare.com/client/v4/", "acc", 2),
            "https://api.cloudflare.com/client/v4/accounts/acc/d1/database?page=2&per_page=100"
        );
    }

    /// The shape Cloudflare documents for the list endpoint, with the fields
    /// this does not use left in to show they are ignored.
    #[test]
    fn a_documented_list_reply_parses() {
        let reply = page(json!({
            "success": true,
            "errors": [],
            "messages": [],
            "result": [
                { "uuid": "0d5f…a1", "name": "shop", "created_at": "2026-01-01T00:00:00Z",
                  "version": "production", "num_tables": 4, "file_size": 12288 },
                { "uuid": "7c1e…b2", "name": "crm" }
            ],
            "result_info": { "page": 1, "per_page": 100, "count": 2, "total_count": 2 }
        }));
        assert!(reply.success);
        assert_eq!(
            reply.databases(),
            [db("0d5f…a1", "shop"), db("7c1e…b2", "crm")]
        );
        assert!(!wants_next_page(&reply, 2));
    }

    #[test]
    fn a_page_short_of_the_total_asks_for_the_next() {
        let reply = page(json!({
            "success": true,
            "result": [{ "uuid": "a", "name": "a" }],
            "result_info": { "total_count": 3 }
        }));
        assert!(wants_next_page(&reply, 1));
    }

    #[test]
    fn an_empty_page_ends_the_walk_whatever_the_total_says() {
        let reply = page(json!({
            "success": true, "result": [], "result_info": { "total_count": 900 }
        }));
        assert!(!wants_next_page(&reply, 100));
    }

    #[test]
    fn without_a_total_only_a_full_page_asks_for_more() {
        let full: Vec<_> = (0..PER_PAGE)
            .map(|i| json!({ "uuid": format!("u{i}"), "name": format!("n{i}") }))
            .collect();
        assert!(wants_next_page(
            &page(json!({ "success": true, "result": full })),
            100
        ));
        let short = page(json!({ "success": true, "result": [{ "uuid": "u", "name": "n" }] }));
        assert!(!wants_next_page(&short, 1));
    }

    #[test]
    fn a_refusal_parses_with_its_errors() {
        let reply = page(json!({
            "success": false, "result": null,
            "errors": [{ "code": 10000, "message": "Authentication error" }]
        }));
        assert!(!reply.success);
        assert_eq!(reply.errors.len(), 1);
    }

    #[test]
    fn names_are_sorted_for_the_tree() {
        assert_eq!(names(&[db("1", "shop"), db("2", "crm")]), ["crm", "shop"]);
    }

    #[test]
    fn a_name_finds_its_id_and_an_unknown_one_is_refused() {
        let all = [db("id-shop", "shop"), db("id-crm", "crm")];
        assert_eq!(id_of(&all, "crm").unwrap(), "id-crm");
        let err = id_of(&all, "gone").unwrap_err();
        assert!(matches!(err, DbError::Connection(_)), "{err:?}");
    }
}
