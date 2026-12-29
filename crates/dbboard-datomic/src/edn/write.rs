//! Printing EDN text.
//!
//! Every query and argument the adapter sends is printed here, so the output
//! has to read back as exactly the tree it came from: strings escape every
//! quote, backslash and control character, and a float never prints like an
//! integer.

use std::fmt::Write as _;

use super::Edn;

/// `value` as EDN text.
pub(crate) fn write(value: &Edn) -> String {
    let mut out = String::new();
    put(&mut out, value);
    out
}

fn put(out: &mut String, value: &Edn) {
    match value {
        Edn::Nil => out.push_str("nil"),
        Edn::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Edn::Str(text) => put_string(out, text),
        Edn::Char(c) => put_char(out, *c),
        Edn::Int(n) => {
            let _ = write!(out, "{n}");
        }
        Edn::BigInt(digits) => {
            let _ = write!(out, "{digits}N");
        }
        Edn::Float(f) => put_float(out, *f),
        Edn::BigDec(digits) => {
            let _ = write!(out, "{digits}M");
        }
        Edn::Keyword(name) => {
            out.push(':');
            out.push_str(name);
        }
        Edn::Symbol(name) => out.push_str(name),
        Edn::List(items) => put_seq(out, "(", items, ")"),
        Edn::Vector(items) => put_seq(out, "[", items, "]"),
        Edn::Set(items) => put_seq(out, "#{", items, "}"),
        Edn::Map(entries) => {
            out.push('{');
            for (i, (k, v)) in entries.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                put(out, k);
                out.push(' ');
                put(out, v);
            }
            out.push('}');
        }
        Edn::Inst(text) => {
            out.push_str("#inst ");
            put_string(out, text);
        }
        Edn::Uuid(text) => {
            out.push_str("#uuid ");
            put_string(out, text);
        }
        Edn::Tagged(tag, inner) => {
            out.push('#');
            out.push_str(tag);
            out.push(' ');
            put(out, inner);
        }
    }
}

fn put_seq(out: &mut String, open: &str, items: &[Edn], close: &str) {
    out.push_str(open);
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        put(out, item);
    }
    out.push_str(close);
}

fn put_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn put_char(out: &mut String, c: char) {
    match c {
        '\n' => out.push_str("\\newline"),
        ' ' => out.push_str("\\space"),
        '\t' => out.push_str("\\tab"),
        '\r' => out.push_str("\\return"),
        '\u{8}' => out.push_str("\\backspace"),
        '\u{c}' => out.push_str("\\formfeed"),
        c if c.is_control() => {
            let _ = write!(out, "\\u{:04x}", u32::from(c));
        }
        c => {
            out.push('\\');
            out.push(c);
        }
    }
}

fn put_float(out: &mut String, f: f64) {
    if f.is_nan() {
        out.push_str("##NaN");
    } else if f.is_infinite() {
        out.push_str(if f > 0.0 { "##Inf" } else { "##-Inf" });
    } else {
        // `{:?}` keeps a fraction (`2.0`) or an exponent (`1e300`), either of
        // which reads back as a float.
        let _ = write!(out, "{f:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalars_print_as_edn() {
        assert_eq!(write(&Edn::Nil), "nil");
        assert_eq!(write(&Edn::Bool(true)), "true");
        assert_eq!(write(&Edn::Int(-3)), "-3");
        assert_eq!(write(&Edn::BigInt("12".into())), "12N");
        assert_eq!(write(&Edn::BigDec("1.10".into())), "1.10M");
        assert_eq!(write(&Edn::keyword("db/alias")), ":db/alias");
        assert_eq!(write(&Edn::symbol("?e")), "?e");
        assert_eq!(write(&Edn::Char('a')), "\\a");
        assert_eq!(write(&Edn::Char('\n')), "\\newline");
        assert_eq!(write(&Edn::Char(' ')), "\\space");
    }

    /// A float always prints as a float, so `2.0` is not read back as the
    /// integer 2.
    #[test]
    fn floats_stay_floats() {
        assert_eq!(write(&Edn::Float(2.0)), "2.0");
        assert_eq!(write(&Edn::Float(0.015)), "0.015");
        assert_eq!(write(&Edn::Float(f64::INFINITY)), "##Inf");
        assert_eq!(write(&Edn::Float(f64::NEG_INFINITY)), "##-Inf");
        assert_eq!(write(&Edn::Float(f64::NAN)), "##NaN");
        let big = write(&Edn::Float(1e300));
        assert!(
            matches!(super::super::parse(&big), Ok(Edn::Float(f)) if f.to_bits() == 1e300_f64.to_bits())
        );
    }

    /// The writer is what puts user text in front of the server, so a string
    /// must not be able to end early: every quote and backslash is escaped,
    /// and so is every control character.
    #[test]
    fn strings_are_escaped() {
        assert_eq!(write(&Edn::string("a\"b")), r#""a\"b""#);
        assert_eq!(write(&Edn::string("back\\slash")), r#""back\\slash""#);
        assert_eq!(write(&Edn::string("l\nt\tr\r")), r#""l\nt\tr\r""#);
        assert_eq!(write(&Edn::string("\u{1}")), r#""\u0001""#);
        assert_eq!(write(&Edn::string("日本")), "\"日本\"");
    }

    #[test]
    fn collections_print_with_their_brackets() {
        let value = Edn::Vector(vec![
            Edn::List(vec![Edn::symbol("pull"), Edn::symbol("?e")]),
            Edn::Map(vec![
                (Edn::keyword("a"), Edn::Int(1)),
                (Edn::keyword("b"), Edn::Int(2)),
            ]),
            Edn::Set(vec![Edn::Int(3)]),
        ]);
        assert_eq!(write(&value), "[(pull ?e) {:a 1, :b 2} #{3}]");
    }

    #[test]
    fn tagged_values_print_with_their_tag() {
        assert_eq!(
            write(&Edn::Inst("2026-12-28T05:49:59.807-00:00".into())),
            "#inst \"2026-12-28T05:49:59.807-00:00\""
        );
        assert_eq!(write(&Edn::Uuid("u".into())), "#uuid \"u\"");
        assert_eq!(
            write(&Edn::Tagged("db/fn".into(), Box::new(Edn::Nil))),
            "#db/fn nil"
        );
    }
}
