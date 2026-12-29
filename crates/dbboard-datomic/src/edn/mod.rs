//! A small EDN reader and writer (ADR-0199).
//!
//! Datomic's REST server answers in EDN only, and takes its query and its
//! arguments as EDN text, so the adapter has to read and write it. The subset
//! is the one Datomic's own reader accepts for data: no reader macros beyond
//! `#{}`, `#_` and tagged literals, no regex or quote syntax.
//!
//! The reader is also the first half of the query guard: a query is parsed
//! here, checked as a tree by [`crate::guard`], and what is sent is the tree
//! printed again by [`write`], never the text that was typed. Anything this
//! reader cannot read is refused, so a form that Datomic's reader would see
//! differently from this one has no way through.

mod read;
mod write;

pub(crate) use read::parse;
pub(crate) use write::write;

/// One EDN value.
///
/// Maps keep their entries as pairs in the order read: EDN maps are unordered,
/// but floats have no total order to sort by, and a query's map form reads
/// more naturally printed back in the order it was written.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Edn {
    Nil,
    Bool(bool),
    Str(String),
    Char(char),
    Int(i64),
    /// An integer past `i64`, or one written with the `N` suffix; the digits
    /// with their sign.
    BigInt(String),
    Float(f64),
    /// A decimal written with the `M` suffix; the text before the suffix.
    BigDec(String),
    /// A keyword without its leading colon: `product/sku`.
    Keyword(String),
    Symbol(String),
    List(Vec<Edn>),
    Vector(Vec<Edn>),
    Map(Vec<(Edn, Edn)>),
    Set(Vec<Edn>),
    /// `#inst "…"`, the text as written.
    Inst(String),
    /// `#uuid "…"`, the text as written.
    Uuid(String),
    /// Any other tagged literal, kept whole so it can be shown or refused.
    Tagged(String, Box<Edn>),
}

impl Edn {
    pub(crate) fn keyword(name: &str) -> Self {
        Self::Keyword(name.to_owned())
    }

    pub(crate) fn symbol(name: &str) -> Self {
        Self::Symbol(name.to_owned())
    }

    pub(crate) fn string(text: &str) -> Self {
        Self::Str(text.to_owned())
    }

    /// The value under `key` in a map; `None` for anything else.
    pub(crate) fn get(&self, key: &Edn) -> Option<&Edn> {
        match self {
            Self::Map(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// The value under the keyword `name` in a map.
    pub(crate) fn get_kw(&self, name: &str) -> Option<&Edn> {
        self.get(&Self::keyword(name))
    }

    /// The items of a vector, list or set.
    pub(crate) fn items(&self) -> Option<&[Edn]> {
        match self {
            Self::Vector(items) | Self::List(items) | Self::Set(items) => Some(items),
            _ => None,
        }
    }

    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(text) => Some(text),
            _ => None,
        }
    }

    pub(crate) fn as_keyword(&self) -> Option<&str> {
        match self {
            Self::Keyword(name) => Some(name),
            _ => None,
        }
    }

    pub(crate) fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            _ => None,
        }
    }
}

impl std::fmt::Display for Edn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&write(self))
    }
}

/// Why a text is not EDN this reader accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EdnError(pub String);

impl std::fmt::Display for EdnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_is_looked_up_by_keyword() {
        let map = parse("{:db/alias \"dev/shop\", :basis-t 1004}").unwrap();
        assert_eq!(map.get_kw("basis-t").and_then(Edn::as_i64), Some(1004));
        assert_eq!(
            map.get_kw("db/alias").and_then(Edn::as_str),
            Some("dev/shop")
        );
        assert_eq!(map.get_kw("missing"), None);
        assert_eq!(Edn::Nil.get_kw("x"), None);
    }

    #[test]
    fn written_text_reads_back_the_same() {
        for text in [
            "[:find ?e :where [?e :product/sku \"RG-1\"]]",
            "{:a [1 2.5 -3N 4.25M], :b #{nil true}}",
            "(pull ?e [*])",
            "#inst \"2026-12-28T05:49:59.807-00:00\"",
            "[\\a \\newline \"tab\\there\"]",
        ] {
            let once = parse(text).unwrap();
            let again = parse(&write(&once)).unwrap();
            assert_eq!(once, again, "{text}");
        }
    }
}
