//! What a Datalog query may call (ADR-0199).
//!
//! Datomic's REST server runs a query sent with `GET`, so the verb proves
//! nothing: a function call in a query is resolved on the server, an
//! unqualified name in `clojure.core` and a qualified one anywhere on the
//! classpath. Checked against Datomic Pro 1.0.7745, a `GET` of
//! `[(java.lang.System/getProperty "user.name") ?x]` returned the server's OS
//! user. So every query this crate sends, typed or built, is parsed and walked
//! first, and refused unless every name in it is one of:
//!
//! - a variable (`?x`), a source (`$`), `_`, or the find-spec markers `.` and
//!   `...`;
//! - a function or predicate on [`FUNCTIONS`], in an expression clause;
//! - an aggregate on [`AGGREGATES`], or `pull`, in `:find`;
//! - `not`, `not-join`, `or`, `or-join` or `and`, as a clause;
//! - `*`, as a pull pattern's wildcard.
//!
//! The list is closed on purpose. A deny-list of "dangerous" functions would
//! have to know every function on the server's classpath; this list only has
//! to know the ones that are pure. It stops code from running, not a query
//! from being slow: a regular expression or a cross join can still cost the
//! server time, as any read can.
//!
//! What is sent is [`CheckedQuery::text`], the checked tree printed again,
//! never the text that was typed.

use dbboard_core::{DbError, DbResult};

use crate::edn::{self, Edn};

/// The functions and predicates an expression clause may call: Datomic's own
/// built-ins and pure `clojure.core` functions of their arguments. None reads
/// a file, the environment, a var or a class, and none calls a function it is
/// given.
pub(crate) const FUNCTIONS: &[&str] = &[
    // Comparison.
    "=",
    "==",
    "not=",
    "!=",
    "<",
    ">",
    "<=",
    ">=",
    "compare",
    // Arithmetic.
    "+",
    "-",
    "*",
    "/",
    "quot",
    "rem",
    "mod",
    "inc",
    "dec",
    "max",
    "min",
    "zero?",
    "pos?",
    "neg?",
    "even?",
    "odd?",
    // Text.
    "str",
    "subs",
    "re-find",
    "re-matches",
    "re-seq",
    "re-pattern",
    "name",
    "namespace",
    "count",
    // Datomic built-ins.
    "ground",
    "get-else",
    "get-some",
    "missing?",
    "tuple",
    "untuple",
    "fulltext",
    "identity",
    "get",
];

/// The aggregates `:find` may use: Datomic's built-ins. A custom aggregate is
/// a qualified function name and so is refused with the rest.
pub(crate) const AGGREGATES: &[&str] = &[
    "count",
    "count-distinct",
    "sum",
    "avg",
    "median",
    "variance",
    "stddev",
    "distinct",
    "min",
    "max",
    "rand",
    "sample",
];

/// The keys a query may have, vector form or map form. `:keys`, `:strs` and
/// `:syms` would change the result's shape to maps; `:rules` is not a key
/// Datomic reads; anything else is a typo or a newer feature, and is refused
/// rather than passed through unchecked.
const QUERY_KEYS: &[&str] = &["find", "with", "in", "where"];

/// The clause heads a list may have in `:where`.
const CLAUSE_HEADS: &[&str] = &["not", "not-join", "or", "or-join", "and"];

/// The shape of a query's result, from its find spec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FindShape {
    /// `:find ?a ?b` — a set of tuples.
    Relation,
    /// `:find [?a ...]` — a collection of single values.
    Collection,
    /// `:find [?a ?b]` — one tuple.
    Tuple,
    /// `:find ?a .` — one value.
    Scalar,
}

/// Who supplies the query's inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Inputs {
    /// Typed text: the adapter passes the database and nothing else, so `:in`
    /// may name only `$`.
    DatabaseOnly,
    /// One of the adapter's own queries, which passes values after the
    /// database. Still no rules and no functions: only variables and binding
    /// forms are accepted.
    Adapter,
}

/// A query that passed the guard. The only way to build one is [`check`], and
/// the query endpoint takes nothing else.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CheckedQuery {
    form: Edn,
    shape: FindShape,
    columns: Vec<String>,
    single_pull: bool,
}

impl CheckedQuery {
    /// The query as sent: the checked tree, printed, with a scalar find asked
    /// for as a relation.
    pub(crate) fn text(&self) -> String {
        edn::write(&self.form)
    }

    pub(crate) fn shape(&self) -> FindShape {
        self.shape
    }

    /// One name per find element, as written: `?e`, `(count ?e)`.
    pub(crate) fn columns(&self) -> &[String] {
        &self.columns
    }

    /// The find is one `pull` and nothing else, so each result is one entity
    /// map that reads best spread over columns.
    pub(crate) fn single_pull(&self) -> bool {
        self.single_pull
    }
}

fn refuse<T>(message: impl Into<String>) -> DbResult<T> {
    Err(DbError::Query(message.into()))
}

/// Parse `text` and [`check`] it.
pub(crate) fn check_text(text: &str, inputs: Inputs) -> DbResult<CheckedQuery> {
    let form = edn::parse(text)
        .map_err(|e| DbError::Query(format!("the query is not EDN this adapter reads: {e}")))?;
    check(&form, inputs)
}

/// Check a query in vector form (`[:find … :where …]`) or map form
/// (`{:find […] :where […]}`).
pub(crate) fn check(query: &Edn, inputs: Inputs) -> DbResult<CheckedQuery> {
    let sections = sections(query)?;
    let mut find = None;
    let mut out: Vec<Edn> = Vec::new();
    for (key, items) in &sections {
        match key.as_str() {
            "find" => find = Some(check_find(items)?),
            "with" => check_vars(items, ":with")?,
            "in" => check_in(items, inputs)?,
            "where" => items.iter().try_for_each(check_clause)?,
            _ => unreachable!("sections() admits only QUERY_KEYS"),
        }
        // An empty `:in` or `:with` is dropped rather than sent bare.
        if items.is_empty() {
            continue;
        }
        out.push(Edn::keyword(key));
        match (key.as_str(), &find) {
            // The REST server turns every answer into a sequence, so a scalar
            // would arrive as its characters; it is asked for as a relation
            // and its first row is the answer.
            ("find", Some((FindShape::Scalar, ..))) => out.push(items[0].clone()),
            _ => out.extend(items.iter().cloned()),
        }
    }
    let Some((shape, columns, single_pull)) = find else {
        return refuse("a query needs a :find");
    };
    Ok(CheckedQuery {
        form: Edn::Vector(out),
        shape,
        columns,
        single_pull,
    })
}

/// The query's sections, keyword and items, in the order written.
fn sections(query: &Edn) -> DbResult<Vec<(String, Vec<Edn>)>> {
    let pairs: Vec<(String, Vec<Edn>)> = match query {
        Edn::Vector(items) => {
            let mut pairs: Vec<(String, Vec<Edn>)> = Vec::new();
            for item in items {
                match (item, pairs.last_mut()) {
                    (Edn::Keyword(k), _) => pairs.push((k.clone(), Vec::new())),
                    (other, Some((_, section))) => section.push(other.clone()),
                    (_, None) => return refuse("a query starts with :find"),
                }
            }
            pairs
        }
        Edn::Map(entries) => entries
            .iter()
            .map(|(k, v)| match (k, v) {
                (Edn::Keyword(k), Edn::Vector(items)) => Ok((k.clone(), items.clone())),
                (Edn::Keyword(k), _) => refuse(format!(":{k} takes a vector in the map form")),
                _ => refuse("a query map's keys are keywords"),
            })
            .collect::<DbResult<_>>()?,
        _ => return refuse("a Datomic query is a vector such as [:find ?e :where [?e :a/b]]"),
    };
    let mut seen: Vec<&str> = Vec::new();
    for (key, _) in &pairs {
        if !QUERY_KEYS.contains(&key.as_str()) {
            return refuse(format!(
                ":{key} is not accepted in a query here; use :find, :with, :in and :where"
            ));
        }
        if seen.contains(&key.as_str()) {
            return refuse(format!(":{key} appears twice"));
        }
        seen.push(key);
    }
    Ok(pairs)
}

// ---- :find ----

fn check_find(items: &[Edn]) -> DbResult<(FindShape, Vec<String>, bool)> {
    let (shape, elements): (FindShape, &[Edn]) = match items {
        [] => return refuse(":find needs at least one element"),
        [element, Edn::Symbol(dot)] if dot == "." => {
            (FindShape::Scalar, std::slice::from_ref(element))
        }
        [Edn::Vector(inner)] => match inner.as_slice() {
            [element, Edn::Symbol(dots)] if dots == "..." => {
                (FindShape::Collection, std::slice::from_ref(element))
            }
            [] => return refuse("a tuple find needs at least one element"),
            inner => (FindShape::Tuple, inner),
        },
        items => (FindShape::Relation, items),
    };
    elements.iter().try_for_each(check_find_element)?;
    let single_pull = matches!(elements, [Edn::List(l)] if l.first() == Some(&Edn::symbol("pull")));
    let columns = elements.iter().map(edn::write).collect();
    Ok((shape, columns, single_pull))
}

fn check_find_element(element: &Edn) -> DbResult<()> {
    match element {
        Edn::Symbol(s) if is_variable(s) => Ok(()),
        Edn::List(items) => match items.split_first() {
            Some((Edn::Symbol(head), args)) if head == "pull" => check_pull(args),
            Some((Edn::Symbol(head), args)) if AGGREGATES.contains(&head.as_str()) => {
                args.iter().try_for_each(|a| match a {
                    Edn::Symbol(s) if is_variable(s) => Ok(()),
                    Edn::Int(_) => Ok(()),
                    other => refuse(format!("`{other}` is not an aggregate argument")),
                })
            }
            Some((head, _)) => refuse_call(head),
            None => refuse("an empty list is not a find element"),
        },
        other => refuse(format!("`{other}` is not a find element")),
    }
}

/// `(pull ?e pattern)` or `(pull $ ?e pattern)`.
fn check_pull(args: &[Edn]) -> DbResult<()> {
    let rest = match args.first() {
        Some(Edn::Symbol(s)) if is_source(s) => &args[1..],
        _ => args,
    };
    match rest {
        [Edn::Symbol(var), pattern] if is_variable(var) => check_pattern(pattern),
        _ => refuse("pull takes a variable and a pattern: (pull ?e [*])"),
    }
}

/// A pull pattern: attributes, `*`, maps of attribute to sub-pattern, and
/// attribute expressions such as `[:a :limit 5]`.
fn check_pattern(pattern: &Edn) -> DbResult<()> {
    let Edn::Vector(items) = pattern else {
        return refuse("a pull pattern is a vector");
    };
    items.iter().try_for_each(check_pattern_item)
}

fn check_pattern_item(item: &Edn) -> DbResult<()> {
    match item {
        Edn::Keyword(_) => Ok(()),
        Edn::Symbol(s) if s == "*" => Ok(()),
        Edn::Str(s) if s == "*" => Ok(()),
        Edn::Vector(expr) => expr.iter().try_for_each(check_constant),
        Edn::Map(entries) => entries.iter().try_for_each(|(k, v)| {
            check_pattern_item(k)?;
            match v {
                Edn::Vector(_) => check_pattern(v),
                Edn::Symbol(s) if s == "..." => Ok(()),
                Edn::Int(_) => Ok(()),
                other => refuse(format!("`{other}` is not a pull sub-pattern")),
            }
        }),
        other => refuse(format!("`{other}` is not part of a pull pattern")),
    }
}

// ---- :in and :with ----

fn check_in(items: &[Edn], inputs: Inputs) -> DbResult<()> {
    match (items, inputs) {
        ([], _) => Ok(()),
        ([Edn::Symbol(s)], _) if s == "$" => Ok(()),
        ([Edn::Symbol(s), rest @ ..], Inputs::Adapter) if s == "$" => {
            rest.iter().try_for_each(check_binding)
        }
        _ => refuse(
            "the database is the only input here, so :in may name only $; \
             write constants into the query instead, and rules are not accepted",
        ),
    }
}

fn check_vars(items: &[Edn], section: &str) -> DbResult<()> {
    items.iter().try_for_each(|item| match item {
        Edn::Symbol(s) if is_variable(s) => Ok(()),
        other => refuse(format!("`{other}` in {section} is not a variable")),
    })
}

/// A binding form: `?x`, `_`, `[?x ...]`, `[?a ?b]` or `[[?a ?b]]`.
fn check_binding(binding: &Edn) -> DbResult<()> {
    match binding {
        Edn::Symbol(s) if is_variable(s) || s == "_" => Ok(()),
        Edn::Vector(items) => match items.as_slice() {
            [Edn::Symbol(_), Edn::Symbol(dots)] if dots == "..." => check_binding(&items[0]),
            [Edn::Vector(_)] => check_binding(&items[0]),
            items => items.iter().try_for_each(|i| match i {
                Edn::Symbol(s) if is_variable(s) || s == "_" => Ok(()),
                other => refuse(format!("`{other}` is not a binding")),
            }),
        },
        other => refuse(format!("`{other}` is not a binding")),
    }
}

// ---- :where ----

fn check_clause(clause: &Edn) -> DbResult<()> {
    match clause {
        Edn::Vector(items) => match items.first() {
            Some(Edn::List(call)) => check_expression(call, &items[1..]),
            Some(_) => items.iter().try_for_each(check_pattern_term),
            None => refuse("an empty clause matches nothing"),
        },
        Edn::List(items) => check_compound(items),
        other => refuse(format!("`{other}` is not a clause")),
    }
}

/// `[(f args…)]` or `[(f args…) binding]`.
fn check_expression(call: &[Edn], binding: &[Edn]) -> DbResult<()> {
    let Some((head, args)) = call.split_first() else {
        return refuse("an expression clause names a function");
    };
    match head {
        Edn::Symbol(f) if FUNCTIONS.contains(&f.as_str()) => {}
        other => return refuse_call(other),
    }
    args.iter().try_for_each(check_argument)?;
    match binding {
        [] => Ok(()),
        [b] => check_binding(b),
        _ => refuse("an expression clause binds one form"),
    }
}

/// An argument is a variable, a source, or a constant. A list here would be a
/// nested call, which Datomic does not evaluate as one, but which has no
/// reason to be there either.
fn check_argument(arg: &Edn) -> DbResult<()> {
    match arg {
        Edn::Symbol(s) if is_variable(s) || is_source(s) => Ok(()),
        other => check_constant(other),
    }
}

/// A data pattern's term: a source, a variable, `_`, or a constant, which may
/// be a lookup ref such as `[:product/sku "RG-1"]`.
fn check_pattern_term(term: &Edn) -> DbResult<()> {
    match term {
        Edn::Symbol(s) if is_variable(s) || is_source(s) || s == "_" => Ok(()),
        other => check_constant(other),
    }
}

/// A value with no names in it: scalars, and collections of them.
fn check_constant(value: &Edn) -> DbResult<()> {
    match value {
        Edn::Nil
        | Edn::Bool(_)
        | Edn::Str(_)
        | Edn::Char(_)
        | Edn::Int(_)
        | Edn::BigInt(_)
        | Edn::Float(_)
        | Edn::BigDec(_)
        | Edn::Keyword(_)
        | Edn::Inst(_)
        | Edn::Uuid(_) => Ok(()),
        Edn::Vector(items) | Edn::Set(items) => items.iter().try_for_each(check_constant),
        Edn::Map(entries) => entries.iter().try_for_each(|(k, v)| {
            check_constant(k)?;
            check_constant(v)
        }),
        Edn::Symbol(s) => refuse_name(s),
        Edn::List(items) => match items.first() {
            Some(head) => refuse_call(head),
            None => refuse("an empty list is not a value"),
        },
        Edn::Tagged(tag, _) => refuse(format!(
            "#{tag} is not accepted in a query; only #inst and #uuid are"
        )),
    }
}

/// `(not …)`, `(not-join […] …)`, `(or …)`, `(or-join […] …)`, `(and …)`.
fn check_compound(items: &[Edn]) -> DbResult<()> {
    let Some((Edn::Symbol(head), rest)) = items.split_first() else {
        return refuse("a list clause starts with not, not-join, or, or-join or and");
    };
    if !CLAUSE_HEADS.contains(&head.as_str()) {
        return refuse(format!(
            "({head} …) is a rule call; rules cannot be supplied here, \
             so a list clause is one of not, not-join, or, or-join and and"
        ));
    }
    let clauses = if head.ends_with("-join") {
        match rest.split_first() {
            Some((vars @ Edn::Vector(_), clauses)) => {
                check_binding(vars)?;
                clauses
            }
            _ => return refuse(format!("({head} …) starts with a vector of variables")),
        }
    } else {
        rest
    };
    clauses.iter().try_for_each(check_clause)
}

// ---- names ----

fn is_variable(s: &str) -> bool {
    s.len() > 1 && s.starts_with('?') && !s.contains(['/', '.'])
}

fn is_source(s: &str) -> bool {
    s.starts_with('$') && !s.contains(['/', '.'])
}

/// The refusal for a name in function position.
fn refuse_call<T>(head: &Edn) -> DbResult<T> {
    match head {
        Edn::Symbol(s) => refuse_name(s),
        other => refuse(format!("`{other}` cannot be called")),
    }
}

/// The refusal for a name that is not on any list, saying which kind it is.
fn refuse_name<T>(name: &str) -> DbResult<T> {
    if is_variable(name) {
        return refuse(format!(
            "a function bound to {name} cannot be called; name the function itself"
        ));
    }
    let interop = name.contains('/') || name.contains('.');
    let kind = if interop {
        "a qualified name or Java interop, which runs code on the server"
    } else {
        "not on the list of functions a query may call"
    };
    refuse(format!(
        "`{name}` is {kind}; the functions accepted are {}, and the aggregates {}",
        FUNCTIONS.join(" "),
        AGGREGATES.join(" ")
    ))
}

#[cfg(test)]
#[path = "guard_tests.rs"]
mod tests;
