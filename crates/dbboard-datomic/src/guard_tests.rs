use super::*;

fn allowed(text: &str) -> CheckedQuery {
    check_text(text, Inputs::DatabaseOnly).unwrap_or_else(|e| panic!("{text}: {}", e.message()))
}

fn refused(text: &str) -> String {
    match check_text(text, Inputs::DatabaseOnly) {
        Ok(q) => panic!("{text} was allowed as {}", q.text()),
        Err(e) => {
            assert!(matches!(e, DbError::Query(_)), "{text}: {e:?}");
            e.message().to_owned()
        }
    }
}

// ---- the two exploits found against a live server ----

/// Seen on Datomic Pro 1.0.7745: this query, sent as a GET, returned the
/// server's OS user. A fully qualified symbol in function position is a Java
/// static method call.
#[test]
fn a_java_static_call_is_refused() {
    let message = refused(r#"[:find ?x :where [(java.lang.System/getProperty "user.name") ?x]]"#);
    assert!(
        message.contains("java.lang.System/getProperty"),
        "{message}"
    );
}

/// Also seen live: any Clojure function can be named by its namespace.
#[test]
fn a_qualified_clojure_function_is_refused() {
    let message = refused(r#"[:find ?x :where [(clojure.core/str "a" "b") ?x]]"#);
    assert!(message.contains("clojure.core/str"), "{message}");
}

/// An unqualified name resolves in `clojure.core`, so refusing only qualified
/// names would still let `slurp`, `spit` or `eval` through. That is why the
/// guard is an allow-list.
#[test]
fn an_unqualified_function_off_the_list_is_refused() {
    for text in [
        r#"[:find ?x :where [(slurp "/etc/passwd") ?x]]"#,
        r#"[:find ?x :where [(spit "/tmp/x" "y")]]"#,
        r"[:find ?x :where [(range 10) [?x ...]]]",
        r#"[:find ?x :where [(eval "x") ?x]]"#,
        r#"[:find ?x :where [(read-string "1") ?x]]"#,
        r#"[:find ?x :where [(resolve "x") ?x]]"#,
        r"[:find ?x :where [(q ?y) ?x]]",
        r"[:find ?x :where [(tx-data ?log ?t) ?x]]",
    ] {
        let message = refused(text);
        assert!(message.contains("not on the list"), "{text}: {message}");
    }
}

#[test]
fn java_interop_forms_are_refused() {
    for text in [
        r"[:find ?x :where [?e :a/b ?v] [(.getName ?v) ?x]]",
        r#"[:find ?x :where [(java.io.File. "x") ?x]]"#,
        r"[:find ?x :where [(System/exit 0)]]",
        r"[:find ?x :where [(Math/abs -1) ?x]]",
        r"[:find ?x :where [(datomic.api/q ?q ?db) ?x]]",
        r"[:find ?x :where [(datomic.api/transact ?c ?tx) ?x]]",
    ] {
        refused(text);
    }
}

#[test]
fn a_custom_aggregate_is_refused() {
    refused(r"[:find (my.ns/total ?q) :where [?e :product/qty ?q]]");
    refused(r"[:find (eval ?q) :where [?e :product/qty ?q]]");
}

/// A function bound to a variable is still a function call.
#[test]
fn a_variable_in_function_position_is_refused() {
    refused(r"[:find ?x :where [(?f 1) ?x]]");
}

#[test]
fn a_nested_call_is_refused() {
    refused(r#"[:find ?x :where [(str (slurp "x")) ?x]]"#);
    refused(r"[:find ?x :where [(str (inc 1)) ?x]]");
}

/// The adapter supplies the database and nothing else, so `:in` may name only
/// `$`. Rules are refused with it: a rule body is another place to put a
/// function call.
#[test]
fn inputs_beyond_the_database_are_refused() {
    let message = refused(r"[:find ?x :in $ % :where (rule ?x)]");
    assert!(message.contains(":in"), "{message}");
    refused(r"[:find ?x :in $ ?f :where [?x :a/b ?f]]");
    refused(r"[:find ?x :in $ [?x ...] :where [?x :a/b]]");
    allowed(r"[:find ?x :in $ :where [?x :a/b]]");
}

#[test]
fn a_rule_call_is_refused() {
    let message = refused(r"[:find ?x :where (ancestor ?x ?y)]");
    assert!(message.contains("rule"), "{message}");
}

#[test]
fn a_symbol_outside_function_position_must_be_on_the_list_too() {
    refused(r"[:find ?x :where [?x :a/b java.lang.Runtime]]");
    refused(r"[:find ?x :where [(ground java.lang.Runtime/getRuntime) ?x]]");
    refused(r"[:find ?x :where [(identity eval) ?x]]");
}

#[test]
fn tags_other_than_inst_and_uuid_are_refused() {
    refused(r"[:find ?x :where [?x :a/b #db/fn {:code 1}]]");
    allowed(r#"[:find ?x :where [?x :a/at ?t] [(> ?t #inst "2020-01-01")]]"#);
    allowed(r#"[:find ?x :where [?x :a/id #uuid "5f0c2f4e-0000-4000-8000-000000000000"]]"#);
}

#[test]
fn unknown_query_keys_are_refused() {
    let message = refused(r"[:find ?x :keys x :where [?x :a/b]]");
    assert!(message.contains(":keys"), "{message}");
    refused(r"[:find ?x :rules [] :where [?x :a/b]]");
    refused(r"{:find [?x] :where [[?x :a/b]] :timeout 1}");
}

#[test]
fn a_query_needs_a_find() {
    refused(r"[:where [?x :a/b]]");
    refused(r"[:find :where [?x :a/b]]");
    refused(r"[?x :a/b]");
    refused(r"42");
}

// ---- what is allowed ----

#[test]
fn a_plain_pattern_query_is_allowed() {
    let q = allowed(r"[:find ?sku ?qty :where [?e :product/sku ?sku] [?e :product/qty ?qty]]");
    assert_eq!(q.shape(), FindShape::Relation);
    assert_eq!(q.columns(), ["?sku", "?qty"]);
}

#[test]
fn predicates_and_functions_on_the_list_are_allowed() {
    allowed(r"[:find ?e :where [?e :product/qty ?q] [(> ?q 1)] [(<= ?q 10)] [(!= ?q 3)]]");
    allowed(r"[:find ?e ?d :where [?e :product/qty ?q] [(* ?q 2) ?d]]");
    allowed(r#"[:find ?n :where [?e :product/name ?n] [(re-pattern "^R") ?p] [(re-find ?p ?n)]]"#);
    allowed(r#"[:find ?e ?n :where [?e :product/sku] [(get-else $ ?e :product/name "-") ?n]]"#);
    allowed(r"[:find ?e :where [?e :product/sku] [(missing? $ ?e :product/qty)]]");
    allowed(r"[:find ?ns :where [?a :db/ident ?i] [(namespace ?i) ?ns]]");
    allowed(r"[:find ?x :where [(ground [1 2 3]) [?x ...]]]");
    allowed(r"[:find ?a ?b :where [(ground [[1 2] [3 4]]) [[?a ?b]]]]");
    allowed(r"[:find ?t :where [?e :product/sku ?s] [?e :product/qty ?q] [(tuple ?s ?q) ?t]]");
}

#[test]
fn every_listed_function_is_allowed_in_an_expression() {
    for f in FUNCTIONS {
        allowed(&format!("[:find ?x :where [?e :a/b ?v] [({f} ?v) ?x]]"));
    }
}

#[test]
fn aggregates_are_allowed() {
    for agg in [
        "(count ?e)",
        "(count-distinct ?e)",
        "(sum ?q)",
        "(avg ?q)",
        "(median ?q)",
        "(variance ?q)",
        "(stddev ?q)",
        "(distinct ?q)",
        "(min ?q)",
        "(max ?q)",
        "(min 3 ?q)",
        "(max 3 ?q)",
        "(rand 2 ?q)",
        "(sample 2 ?q)",
    ] {
        let q = allowed(&format!(
            "[:find {agg} :with ?e :where [?e :product/qty ?q]]"
        ));
        assert_eq!(q.columns(), [agg]);
    }
}

#[test]
fn pull_is_allowed_in_find() {
    let q = allowed(r#"[:find (pull ?e [*]) :where [?e :product/sku "RG-1"]]"#);
    assert!(q.single_pull());
    allowed(
        r"[:find (pull ?e [:db/id :product/name {:product/parts [:db/id]}]) :where [?e :product/sku]]",
    );
    allowed(r"[:find (pull $ ?e [[:product/parts :limit 5]]) :where [?e :product/sku]]");
    allowed(r"[:find (pull ?e [{:node/child ...}]) :where [?e :node/child]]");
    refused(r"[:find (pull ?e [(slurp :x)]) :where [?e :product/sku]]");
    refused(r"[:find (pull ?e [java.lang.Runtime]) :where [?e :product/sku]]");
}

#[test]
fn not_or_and_their_joins_are_allowed() {
    allowed(r"[:find ?e :where [?e :product/sku] (not [?e :product/qty 0])]");
    allowed(r"[:find ?e :where [?e :product/sku] (not-join [?e] [?e :product/qty ?q] [(< ?q 1)])]");
    allowed(r"[:find ?e :where (or [?e :product/sku] [?e :product/name])]");
    allowed(
        r"[:find ?e :where (or (and [?e :product/sku] [?e :product/qty 1]) [?e :product/name])]",
    );
    allowed(r"[:find ?e :where (or-join [?e] [?e :product/sku] [?e :product/name ?n])]");
    allowed(r"[:find ?e :where (or-join [[?e]] [?e :product/sku])]");
    refused(r#"[:find ?e :where (not [(slurp "x")])]"#);
    refused(r#"[:find ?e :where (or [?e :a/b] [(slurp "x") ?e])]"#);
}

#[test]
fn lookup_refs_and_sources_are_allowed_in_patterns() {
    allowed(r#"[:find ?n :where [[:product/sku "RG-1"] :product/name ?n]]"#);
    allowed(r"[:find ?n :where [$ ?e :product/name ?n]]");
    allowed(r"[:find ?e ?tx :where [?e :product/qty _ ?tx true]]");
}

#[test]
fn the_find_specs_set_the_shape() {
    let scalar = allowed(r"[:find ?n . :where [?e :a/n ?n]]");
    assert_eq!(scalar.shape(), FindShape::Scalar);
    // Sent as a relation: the REST server cannot return a bare scalar.
    assert_eq!(scalar.text(), "[:find ?n :where [?e :a/n ?n]]");
    assert_eq!(
        allowed(r"[:find [?n ...] :where [?e :a/n ?n]]").shape(),
        FindShape::Collection
    );
    let tuple = allowed(r"[:find [?e ?n] :where [?e :a/n ?n]]");
    assert_eq!(tuple.shape(), FindShape::Tuple);
    assert_eq!(tuple.columns(), ["?e", "?n"]);
}

#[test]
fn the_map_form_is_allowed() {
    let q = allowed(r"{:find [?e] :where [[?e :product/sku]]}");
    assert_eq!(q.shape(), FindShape::Relation);
    refused(r#"{:find [?x] :where [[(slurp "x") ?x]]}"#);
}

/// What is sent is the checked tree printed again, not the typed text, so
/// comments, discards and odd spacing never reach the server.
#[test]
fn the_text_sent_is_the_checked_tree() {
    let q = allowed("[:find ?e ; a comment\n :where #_ [(slurp \"x\")] [?e :product/sku]]");
    assert_eq!(q.text(), "[:find ?e :where [?e :product/sku]]");
}

#[test]
fn the_adapter_may_pass_more_inputs_than_the_database() {
    let q = check_text(
        r"[:find ?tx :in $ [?a ...] ?lo :where [?e ?a _ ?tx] [(>= ?tx ?lo)]]",
        Inputs::Adapter,
    )
    .unwrap();
    assert!(q.text().contains(":in $ [?a ...] ?lo"));
    // Its own queries go through the same allow-list.
    assert!(check_text(
        r#"[:find ?x :in $ ?lo :where [(slurp "x") ?x]]"#,
        Inputs::Adapter
    )
    .is_err());
    assert!(check_text(r"[:find ?x :in $ % :where (r ?x)]", Inputs::Adapter).is_err());
}

#[test]
fn text_that_is_not_edn_is_refused() {
    let message = refused(r"[:find ?x :where [?x :a/b]");
    assert!(message.contains("EDN"), "{message}");
    refused("#=(java.lang.System/exit 0)");
}
