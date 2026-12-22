//! The read-only check for SQL that names a point or span of time on a
//! table (ADR-0193).
//!
//! Bitemporal databases such as XTDB qualify a table reference with
//! `FOR SYSTEM_TIME AS OF …`, `FOR ALL VALID_TIME` and similar clauses.
//! `sqlparser`'s Postgres grammar does not know them, so
//! [`classify_read_only`] refuses every such query as unparseable — the
//! safe answer, but one that leaves an agent unable to read history at all.
//!
//! [`classify_read_only_temporal`] cuts those clauses out of a copy of the
//! SQL and classifies what is left. Only clauses whose operands are
//! literals are cut: a string, a typed literal such as `TIMESTAMP '…'`,
//! `CURRENT_TIMESTAMP`, `CURRENT_DATE` or `NULL`. Nothing cut can therefore
//! hold a statement, a subquery or a function call, so the check still
//! sees every part of the SQL that could write. A clause with any other
//! operand is left in place, and the parser refuses it as before.
//!
//! The cut is made by byte ranges of the original text, never by printing
//! tokens back out: `sqlparser` prints a string token without re-escaping
//! its quotes, which would change what the rest of the text means.

use sqlparser::tokenizer::{Location, Token, TokenWithSpan, Tokenizer};

use crate::read_only::{classify_read_only, parser_dialect, ReadOnlyStatement, ReadOnlyViolation};
use crate::SqlDialect;

/// The two time axes a table reference can be qualified on.
const PERIODS: [&str; 2] = ["SYSTEM_TIME", "VALID_TIME"];

/// Words that turn the string after them into a typed literal.
const TYPED_LITERALS: [&str; 3] = ["TIMESTAMP", "TIMESTAMPTZ", "DATE"];

/// Words that are a literal on their own.
const BARE_LITERALS: [&str; 3] = ["CURRENT_TIMESTAMP", "CURRENT_DATE", "NULL"];

/// Like [`classify_read_only`], but first removes the temporal clauses
/// described in the module docs. For a database that understands them;
/// any other caller should use [`classify_read_only`] directly.
///
/// # Errors
///
/// Returns [`ReadOnlyViolation`] when the SQL cannot be tokenized, or when
/// what is left after the cut is not a single read-only statement.
pub fn classify_read_only_temporal(
    sql: &str,
    dialect: SqlDialect,
) -> Result<ReadOnlyStatement, ReadOnlyViolation> {
    classify_read_only(&mask_temporal_clauses(sql, dialect)?, dialect)
}

/// `sql` with every literal-only temporal clause replaced by a space.
///
/// # Errors
///
/// Returns [`ReadOnlyViolation`] when the SQL cannot be tokenized.
pub fn mask_temporal_clauses(sql: &str, dialect: SqlDialect) -> Result<String, ReadOnlyViolation> {
    let parser_dialect = parser_dialect(dialect);
    let tokens = Tokenizer::new(parser_dialect.as_ref(), sql)
        .tokenize_with_location()
        .map_err(|e| ReadOnlyViolation::new(format!("could not parse SQL ({e})")))?;
    let significant: Vec<&TokenWithSpan> = tokens
        .iter()
        .filter(|t| !matches!(t.token, Token::Whitespace(_)))
        .collect();
    let offsets = LineOffsets::new(sql);

    let mut out = String::with_capacity(sql.len());
    let mut copied_to = 0;
    let mut i = 0;
    while i < significant.len() {
        let Some(end) = temporal_clause(&significant, i) else {
            i += 1;
            continue;
        };
        let start = offsets.byte(significant[i].span.start);
        let stop = significant
            .get(end)
            .map_or(sql.len(), |t| offsets.byte(t.span.start));
        out.push_str(&sql[copied_to..start]);
        out.push(' ');
        copied_to = stop;
        i = end;
    }
    out.push_str(&sql[copied_to..]);
    Ok(out)
}

/// When a temporal clause starts at `i`, the index just past it.
fn temporal_clause(tokens: &[&TokenWithSpan], i: usize) -> Option<usize> {
    let word = |at: usize, kw: &str| is_word(tokens.get(at), kw);
    let period = |at: usize| PERIODS.iter().any(|p| word(at, p));
    if !word(i, "FOR") {
        return None;
    }
    let p = i + 1;
    // `FOR ALL SYSTEM_TIME`
    if word(p, "ALL") && period(p + 1) {
        return Some(p + 2);
    }
    if !period(p) {
        return None;
    }
    let q = p + 1;
    if word(q, "ALL") {
        return Some(q + 1);
    }
    if word(q, "AS") && word(q + 1, "OF") {
        return literal(tokens, q + 2);
    }
    let joiner = if word(q, "FROM") {
        "TO"
    } else if word(q, "BETWEEN") {
        "AND"
    } else {
        return None;
    };
    let after_first = literal(tokens, q + 1)?;
    if !word(after_first, joiner) {
        return None;
    }
    literal(tokens, after_first + 1)
}

/// When a literal starts at `i`, the index just past it.
fn literal(tokens: &[&TokenWithSpan], i: usize) -> Option<usize> {
    let is_string = |at: usize| {
        matches!(
            tokens.get(at).map(|t| &t.token),
            Some(Token::SingleQuotedString(_))
        )
    };
    if is_string(i) {
        return Some(i + 1);
    }
    if TYPED_LITERALS.iter().any(|kw| is_word(tokens.get(i), kw)) && is_string(i + 1) {
        return Some(i + 2);
    }
    BARE_LITERALS
        .iter()
        .any(|kw| is_word(tokens.get(i), kw))
        .then_some(i + 1)
}

/// An unquoted word equal to `kw`. A quoted identifier that happens to read
/// `"FOR"` is a name, not the keyword.
fn is_word(token: Option<&&TokenWithSpan>, kw: &str) -> bool {
    match token.map(|t| &t.token) {
        Some(Token::Word(w)) => w.quote_style.is_none() && w.value.eq_ignore_ascii_case(kw),
        _ => false,
    }
}

/// Turns the tokenizer's 1-based line and character column into a byte
/// offset of the original text.
struct LineOffsets<'a> {
    sql: &'a str,
    starts: Vec<usize>,
}

impl<'a> LineOffsets<'a> {
    fn new(sql: &'a str) -> Self {
        let starts = std::iter::once(0)
            .chain(sql.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        Self { sql, starts }
    }

    fn byte(&self, at: Location) -> usize {
        let line = usize::try_from(at.line.saturating_sub(1)).unwrap_or(usize::MAX);
        let Some(&start) = self.starts.get(line) else {
            return self.sql.len();
        };
        let column = usize::try_from(at.column.saturating_sub(1)).unwrap_or(usize::MAX);
        self.sql[start..]
            .char_indices()
            .nth(column)
            .map_or(self.sql.len(), |(i, _)| start + i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mask(sql: &str) -> String {
        mask_temporal_clauses(sql, SqlDialect::Postgres).expect("tokenizes")
    }

    fn accepts(sql: &str) -> bool {
        classify_read_only_temporal(sql, SqlDialect::Postgres).is_ok()
    }

    #[test]
    fn sql_without_a_temporal_clause_is_unchanged() {
        let sql = "SELECT a, 'FOR ALL SYSTEM_TIME' FROM t WHERE b = 1";
        assert_eq!(mask(sql), sql);
    }

    #[test]
    fn every_whole_axis_form_is_cut() {
        for clause in [
            "FOR ALL SYSTEM_TIME",
            "FOR ALL VALID_TIME",
            "FOR SYSTEM_TIME ALL",
            "for valid_time all",
        ] {
            let sql = format!("SELECT * FROM t {clause} WHERE x = 1");
            assert_eq!(mask(&sql), "SELECT * FROM t  WHERE x = 1", "{clause}");
        }
    }

    #[test]
    fn a_point_in_time_is_cut_with_its_literal() {
        for operand in [
            "TIMESTAMP '2026-12-22 17:29:37.322999+00:00'",
            "DATE '2026-01-01'",
            "'2026-01-01T00:00:00Z'",
            "CURRENT_TIMESTAMP",
        ] {
            let sql = format!("SELECT * FROM t FOR SYSTEM_TIME AS OF {operand} AS p");
            assert_eq!(mask(&sql), "SELECT * FROM t  AS p", "{operand}");
        }
    }

    #[test]
    fn a_span_of_time_is_cut_with_both_literals() {
        assert_eq!(
            mask("SELECT * FROM t FOR VALID_TIME FROM TIMESTAMP '2020-01-01 00:00:00Z' TO NULL"),
            "SELECT * FROM t  "
        );
        assert_eq!(
            mask("SELECT * FROM t FOR VALID_TIME BETWEEN DATE '2020-01-01' AND DATE '2021-01-01'"),
            "SELECT * FROM t  "
        );
    }

    #[test]
    fn clauses_on_several_lines_and_tables_are_each_cut() {
        // The cut runs to the next token, so it takes the line break with
        // it; the multi-byte characters check that columns count characters.
        let sql = "SELECT 'é', 'ü'\nFROM a FOR ALL SYSTEM_TIME\nJOIN b FOR VALID_TIME AS OF DATE '2020-01-01' ON a.x = b.x";
        assert_eq!(mask(sql), "SELECT 'é', 'ü'\nFROM a  JOIN b  ON a.x = b.x");
    }

    #[test]
    fn a_bitemporal_query_is_read_only() {
        assert!(accepts(
            "SELECT _id, n FROM t FOR ALL VALID_TIME FOR SYSTEM_TIME AS OF TIMESTAMP '2026-01-01 00:00:00Z' ORDER BY _id"
        ));
    }

    /// Only literals are cut. A subquery or function as the operand stays
    /// in the text, so the parser sees it and refuses the clause.
    #[test]
    fn a_non_literal_operand_is_left_for_the_parser_to_refuse() {
        let sql = "SELECT * FROM t FOR SYSTEM_TIME AS OF (SELECT max(x) FROM u)";
        assert_eq!(mask(sql), sql);
        assert!(!accepts(sql));
        assert!(!accepts("SELECT * FROM t FOR SYSTEM_TIME AS OF now()"));
    }

    #[test]
    fn a_write_is_still_refused_after_the_cut() {
        assert!(!accepts("DELETE FROM t FOR ALL SYSTEM_TIME WHERE x = 1"));
        assert!(!accepts(
            "SELECT * FROM t FOR ALL SYSTEM_TIME; DELETE FROM t"
        ));
        assert!(!accepts(
            "WITH gone AS (DELETE FROM t RETURNING *) SELECT * FROM gone FOR ALL VALID_TIME"
        ));
        assert!(!accepts("SELECT * FROM t FOR ALL SYSTEM_TIME FOR UPDATE"));
    }

    /// A string whose quote is escaped by doubling must survive the cut
    /// byte for byte; printing the token back would drop the escape and
    /// split the string in two.
    #[test]
    fn an_escaped_quote_outside_the_clause_is_kept_verbatim() {
        let sql = "SELECT 'it''s; DELETE FROM t' FROM t FOR ALL SYSTEM_TIME";
        assert_eq!(mask(sql), "SELECT 'it''s; DELETE FROM t' FROM t  ");
        assert!(accepts(sql));
    }

    #[test]
    fn a_quoted_for_is_a_name_not_the_keyword() {
        let sql = r#"SELECT "FOR" FROM t"#;
        assert_eq!(mask(sql), sql);
    }

    #[test]
    fn an_incomplete_clause_is_left_alone() {
        for sql in [
            "SELECT * FROM t FOR SYSTEM_TIME",
            "SELECT * FROM t FOR SYSTEM_TIME AS OF",
            "SELECT * FROM t FOR VALID_TIME FROM DATE '2020-01-01'",
            "SELECT * FROM t FOR VALID_TIME BETWEEN '2020-01-01' TO '2021-01-01'",
        ] {
            assert_eq!(mask(sql), sql);
            assert!(!accepts(sql), "{sql}");
        }
    }

    #[test]
    fn an_untokenizable_string_is_a_violation() {
        assert!(mask_temporal_clauses("SELECT 'unterminated", SqlDialect::Postgres).is_err());
    }
}
