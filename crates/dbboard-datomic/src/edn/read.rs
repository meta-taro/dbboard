//! Reading EDN text.
//!
//! Strict where Clojure's reader is lenient: a form EDN does not define
//! (quote, regex, `#=`, ratios, hex) is an error rather than a guess, because
//! the guard's whole argument is that it sees the same tree Datomic will.

use super::{Edn, EdnError};

/// Nesting deeper than this is refused rather than recursed into. Queries are
/// a few levels deep; the bound keeps a hostile answer or query from
/// exhausting the stack.
const MAX_DEPTH: usize = 128;

/// Read exactly one form from `text`.
pub(crate) fn parse(text: &str) -> Result<Edn, EdnError> {
    let mut reader = Reader {
        chars: text.chars().collect(),
        at: 0,
        discarding: 0,
    };
    reader.skip_blank()?;
    if reader.peek().is_none() {
        return Err(EdnError("the text is empty".into()));
    }
    let form = reader.form(0)?;
    reader.skip_blank()?;
    if reader.peek().is_some() {
        return Err(EdnError(
            "expected exactly one form; more text follows it".into(),
        ));
    }
    Ok(form)
}

struct Reader {
    chars: Vec<char>,
    at: usize,
    /// `#_` discards being read inside one another; bounded like nesting.
    discarding: usize,
}

fn fail<T>(message: impl Into<String>) -> Result<T, EdnError> {
    Err(EdnError(message.into()))
}

/// Characters that end a token.
fn is_delimiter(c: char) -> bool {
    c.is_whitespace() || matches!(c, ',' | '(' | ')' | '[' | ']' | '{' | '}' | '"' | ';')
}

impl Reader {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.at + offset).copied()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += 1;
        Some(c)
    }

    /// Skip whitespace, commas, comments and `#_` discards.
    fn skip_blank(&mut self) -> Result<(), EdnError> {
        loop {
            match self.peek() {
                Some(c) if c.is_whitespace() || c == ',' => self.at += 1,
                Some(';') => {
                    while self.peek().is_some_and(|c| c != '\n') {
                        self.at += 1;
                    }
                }
                Some('#') if self.peek_at(1) == Some('_') => {
                    self.at += 2;
                    self.discarding += 1;
                    if self.discarding > MAX_DEPTH {
                        return fail("the form is nested too deep");
                    }
                    self.skip_blank()?;
                    self.form(self.discarding)?;
                    self.discarding -= 1;
                }
                _ => return Ok(()),
            }
        }
    }

    fn form(&mut self, depth: usize) -> Result<Edn, EdnError> {
        if depth > MAX_DEPTH {
            return fail("the form is nested too deep");
        }
        let Some(c) = self.next() else {
            return fail("the text ended where a form was expected");
        };
        match c {
            '(' => self.sequence(')', depth).map(Edn::List),
            '[' => self.sequence(']', depth).map(Edn::Vector),
            '{' => self.map(depth),
            '"' => self.string().map(Edn::Str),
            '\\' => self.character(),
            '#' => self.dispatch(depth),
            ')' | ']' | '}' => fail(format!("unexpected `{c}`")),
            _ => {
                self.at -= 1;
                self.atom()
            }
        }
    }

    fn sequence(&mut self, close: char, depth: usize) -> Result<Vec<Edn>, EdnError> {
        let mut items = Vec::new();
        loop {
            self.skip_blank()?;
            match self.peek() {
                None => return fail(format!("the text ended before the closing `{close}`")),
                Some(c) if c == close => {
                    self.at += 1;
                    return Ok(items);
                }
                Some(_) => items.push(self.form(depth + 1)?),
            }
        }
    }

    fn map(&mut self, depth: usize) -> Result<Edn, EdnError> {
        let items = self.sequence('}', depth)?;
        if items.len() % 2 != 0 {
            return fail("a map needs a value for every key");
        }
        let mut entries = Vec::with_capacity(items.len() / 2);
        let mut items = items.into_iter();
        while let (Some(k), Some(v)) = (items.next(), items.next()) {
            entries.push((k, v));
        }
        Ok(Edn::Map(entries))
    }

    fn dispatch(&mut self, depth: usize) -> Result<Edn, EdnError> {
        match self.peek() {
            Some('{') => {
                self.at += 1;
                self.sequence('}', depth).map(Edn::Set)
            }
            Some('#') => {
                self.at += 1;
                match self.token().as_str() {
                    "Inf" => Ok(Edn::Float(f64::INFINITY)),
                    "-Inf" => Ok(Edn::Float(f64::NEG_INFINITY)),
                    "NaN" => Ok(Edn::Float(f64::NAN)),
                    other => fail(format!("`##{other}` is not an EDN value")),
                }
            }
            Some(c) if c.is_ascii_alphabetic() => self.tagged(depth),
            _ => fail("`#` here is Clojure reader syntax, which EDN does not have"),
        }
    }

    fn tagged(&mut self, depth: usize) -> Result<Edn, EdnError> {
        let tag = self.token();
        if !is_symbol(&tag) {
            return fail(format!("`#{tag}` is not a valid tag"));
        }
        self.skip_blank()?;
        let value = self.form(depth + 1)?;
        match (tag.as_str(), value) {
            ("inst", Edn::Str(text)) => Ok(Edn::Inst(text)),
            ("uuid", Edn::Str(text)) => Ok(Edn::Uuid(text)),
            ("inst" | "uuid", _) => fail(format!("#{tag} takes a string")),
            (_, value) => Ok(Edn::Tagged(tag, Box::new(value))),
        }
    }

    fn string(&mut self) -> Result<String, EdnError> {
        let mut out = String::new();
        loop {
            match self.next() {
                None => return fail("the text ended inside a string"),
                Some('"') => return Ok(out),
                Some('\\') => out.push(self.escape()?),
                Some(c) => out.push(c),
            }
        }
    }

    fn escape(&mut self) -> Result<char, EdnError> {
        match self.next() {
            Some('"') => Ok('"'),
            Some('\\') => Ok('\\'),
            Some('n') => Ok('\n'),
            Some('t') => Ok('\t'),
            Some('r') => Ok('\r'),
            Some('b') => Ok('\u{8}'),
            Some('f') => Ok('\u{c}'),
            Some('u') => self.unicode(),
            other => fail(format!(
                "`\\{}` is not a string escape",
                other.unwrap_or(' ')
            )),
        }
    }

    fn unicode(&mut self) -> Result<char, EdnError> {
        let digits: String = (0..4).filter_map(|_| self.next()).collect();
        u32::from_str_radix(&digits, 16)
            .ok()
            .filter(|_| digits.len() == 4)
            .and_then(char::from_u32)
            .map_or_else(
                || fail(format!("`\\u{digits}` is not a unicode escape")),
                Ok,
            )
    }

    fn character(&mut self) -> Result<Edn, EdnError> {
        // The first character is taken whatever it is, so `\(` and `\,` work.
        let Some(first) = self.next() else {
            return fail("the text ended inside a character");
        };
        let mut name = String::from(first);
        while self.peek().is_some_and(|c| !is_delimiter(c)) {
            name.extend(self.next());
        }
        let c = match name.as_str() {
            "newline" => '\n',
            "space" => ' ',
            "tab" => '\t',
            "return" => '\r',
            "backspace" => '\u{8}',
            "formfeed" => '\u{c}',
            _ if name.chars().count() == 1 => first,
            _ if name.len() == 5 && name.starts_with('u') => u32::from_str_radix(&name[1..], 16)
                .ok()
                .and_then(char::from_u32)
                .map_or_else(|| fail(format!("`\\{name}` is not a character")), Ok)?,
            _ => return fail(format!("`\\{name}` is not a character")),
        };
        Ok(Edn::Char(c))
    }

    fn token(&mut self) -> String {
        let mut token = String::new();
        while self.peek().is_some_and(|c| !is_delimiter(c)) {
            token.extend(self.next());
        }
        token
    }

    fn atom(&mut self) -> Result<Edn, EdnError> {
        let token = self.token();
        if token.is_empty() {
            return fail(format!("unexpected `{}`", self.peek().unwrap_or(' ')));
        }
        match token.as_str() {
            "nil" => return Ok(Edn::Nil),
            "true" => return Ok(Edn::Bool(true)),
            "false" => return Ok(Edn::Bool(false)),
            _ => {}
        }
        let bytes = token.as_bytes();
        let numeric = bytes[0].is_ascii_digit()
            || (matches!(bytes[0], b'+' | b'-') && bytes.get(1).is_some_and(u8::is_ascii_digit));
        if numeric {
            return number(&token);
        }
        if let Some(name) = token.strip_prefix(':') {
            return if is_symbol(name) && name != "/" {
                Ok(Edn::Keyword(name.to_owned()))
            } else {
                fail(format!("`{token}` is not a keyword"))
            };
        }
        if is_symbol(&token) {
            Ok(Edn::Symbol(token))
        } else {
            fail(format!("`{token}` is not EDN"))
        }
    }
}

/// A symbol as EDN defines one: a name, optionally `prefix/name`, made of
/// alphanumerics and `. * + ! - _ ? $ % & = < > /`, plus `#`, `:` and `'`
/// after the first character, and not starting like a number. `/` alone is
/// the division symbol.
fn is_symbol(text: &str) -> bool {
    if text == "/" {
        return true;
    }
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    let constituent = |c: char| c.is_alphanumeric() || ".*+!-_?$%&=<>/".contains(c);
    if !constituent(first) || first.is_ascii_digit() {
        return false;
    }
    if matches!(first, '-' | '+' | '.') && text[1..].starts_with(|c: char| c.is_ascii_digit()) {
        return false;
    }
    let parts: Vec<&str> = text.split('/').collect();
    parts.len() <= 2
        && parts.iter().all(|p| !p.is_empty())
        && text.chars().all(|c| constituent(c) || "#:'".contains(c))
}

fn number(token: &str) -> Result<Edn, EdnError> {
    let bad = || fail(format!("`{token}` is not an EDN number"));
    if let Some(digits) = token.strip_suffix('N') {
        return if is_integer(digits) {
            Ok(Edn::BigInt(digits.trim_start_matches('+').to_owned()))
        } else {
            bad()
        };
    }
    if let Some(digits) = token.strip_suffix('M') {
        return if is_integer(digits) || is_float(digits) {
            Ok(Edn::BigDec(digits.trim_start_matches('+').to_owned()))
        } else {
            bad()
        };
    }
    if is_integer(token) {
        return Ok(token.parse::<i64>().map_or_else(
            |_| Edn::BigInt(token.trim_start_matches('+').to_owned()),
            Edn::Int,
        ));
    }
    if is_float(token) {
        return token.parse::<f64>().map(Edn::Float).or_else(|_| bad());
    }
    bad()
}

/// `[+-]?digits`, without the leading zeros EDN forbids.
fn is_integer(text: &str) -> bool {
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
        && (digits == "0" || !digits.starts_with('0'))
}

/// An integer part, then a fraction, an exponent or both.
fn is_float(text: &str) -> bool {
    let (mantissa, exponent) = match text.find(['e', 'E']) {
        Some(at) => (&text[..at], Some(&text[at + 1..])),
        None => (text, None),
    };
    let (int, frac) = match mantissa.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (mantissa, None),
    };
    let int_ok = is_integer(int) || int.trim_start_matches(['+', '-']) == "0";
    let frac_ok = frac.is_none_or(|f| f.bytes().all(|b| b.is_ascii_digit()));
    let exp_ok = exponent.is_none_or(|e| {
        let d = e.strip_prefix(['+', '-']).unwrap_or(e);
        !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())
    });
    int_ok && frac_ok && exp_ok && (frac.is_some() || exponent.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(text: &str) -> Edn {
        parse(text).unwrap_or_else(|e| panic!("{text}: {e}"))
    }

    fn err(text: &str) -> String {
        parse(text).expect_err(text).0
    }

    #[test]
    fn scalars() {
        assert_eq!(ok("nil"), Edn::Nil);
        assert_eq!(ok("true"), Edn::Bool(true));
        assert_eq!(ok("false"), Edn::Bool(false));
        assert_eq!(ok("42"), Edn::Int(42));
        assert_eq!(ok("-7"), Edn::Int(-7));
        assert_eq!(ok("+7"), Edn::Int(7));
        assert_eq!(ok("2.5"), Edn::Float(2.5));
        assert_eq!(ok("-1e3"), Edn::Float(-1000.0));
        assert_eq!(ok("1.5E-2"), Edn::Float(0.015));
        assert_eq!(ok(":product/sku"), Edn::keyword("product/sku"));
        assert_eq!(ok(":find"), Edn::keyword("find"));
        assert_eq!(ok("?e"), Edn::symbol("?e"));
        assert_eq!(
            ok("java.lang.System/getProperty"),
            Edn::symbol("java.lang.System/getProperty")
        );
        assert_eq!(ok("/"), Edn::symbol("/"));
        assert_eq!(ok("..."), Edn::symbol("..."));
        assert_eq!(ok("-"), Edn::symbol("-"));
        assert_eq!(ok("not="), Edn::symbol("not="));
    }

    #[test]
    fn big_numbers_keep_their_digits() {
        assert_eq!(ok("12N"), Edn::BigInt("12".into()));
        assert_eq!(
            ok("123456789012345678901234567890"),
            Edn::BigInt("123456789012345678901234567890".into())
        );
        assert_eq!(ok("-9223372036854775808"), Edn::Int(i64::MIN));
        assert_eq!(ok("1.10M"), Edn::BigDec("1.10".into()));
        assert_eq!(ok("3M"), Edn::BigDec("3".into()));
    }

    #[test]
    fn non_finite_floats() {
        assert_eq!(ok("##Inf"), Edn::Float(f64::INFINITY));
        assert_eq!(ok("##-Inf"), Edn::Float(f64::NEG_INFINITY));
        assert!(matches!(ok("##NaN"), Edn::Float(f) if f.is_nan()));
    }

    #[test]
    fn strings_and_their_escapes() {
        assert_eq!(ok(r#""plain""#), Edn::string("plain"));
        assert_eq!(
            ok(r#""a\"b\\c\nd\te\rfé""#),
            Edn::string("a\"b\\c\nd\te\rf\u{e9}")
        );
        assert_eq!(ok("\"line\nbreak\""), Edn::string("line\nbreak"));
        assert!(err(r#""\q""#).contains("escape"));
        assert!(err(r#""open"#).contains("string"));
        assert!(err(r#""\u12""#).contains("escape"));
    }

    #[test]
    fn characters() {
        assert_eq!(ok("\\a"), Edn::Char('a'));
        assert_eq!(ok("\\N"), Edn::Char('N'));
        assert_eq!(ok("\\newline"), Edn::Char('\n'));
        assert_eq!(ok("\\space"), Edn::Char(' '));
        assert_eq!(ok("\\tab"), Edn::Char('\t'));
        assert_eq!(ok("\\return"), Edn::Char('\r'));
        assert_eq!(ok("\\u0041"), Edn::Char('A'));
        assert_eq!(
            ok("[\\- \\2]"),
            Edn::Vector(vec![Edn::Char('-'), Edn::Char('2')])
        );
        assert!(err("\\bogus").contains("character"));
    }

    #[test]
    fn collections() {
        assert_eq!(
            ok("[1 (2 3) {:a 4} #{5}]"),
            Edn::Vector(vec![
                Edn::Int(1),
                Edn::List(vec![Edn::Int(2), Edn::Int(3)]),
                Edn::Map(vec![(Edn::keyword("a"), Edn::Int(4))]),
                Edn::Set(vec![Edn::Int(5)]),
            ])
        );
        assert_eq!(ok("[]"), Edn::Vector(vec![]));
        assert_eq!(ok("{}"), Edn::Map(vec![]));
        assert!(err("{:a}").contains("map"));
        assert!(err("[1 2").contains("end"));
        assert!(err("]").contains("unexpected"));
    }

    #[test]
    fn commas_comments_and_discards_are_whitespace() {
        assert_eq!(
            ok("[1,2 ; a comment\n #_ 99 3 #_[nested (form)]]"),
            Edn::Vector(vec![Edn::Int(1), Edn::Int(2), Edn::Int(3)])
        );
        assert_eq!(ok("; leading\n:k"), Edn::keyword("k"));
    }

    #[test]
    fn tagged_literals() {
        assert_eq!(
            ok("#inst \"2026-12-28T05:49:59.807-00:00\""),
            Edn::Inst("2026-12-28T05:49:59.807-00:00".into())
        );
        assert_eq!(
            ok("#uuid \"5f0c2f4e-0000-4000-8000-000000000000\""),
            Edn::Uuid("5f0c2f4e-0000-4000-8000-000000000000".into())
        );
        assert_eq!(
            ok("#db/fn {:lang :clojure}"),
            Edn::Tagged(
                "db/fn".into(),
                Box::new(Edn::Map(vec![(
                    Edn::keyword("lang"),
                    Edn::keyword("clojure")
                )]))
            )
        );
        assert!(err("#inst 5").contains("#inst"));
    }

    /// Clojure reader syntax that EDN does not have. Each one means something
    /// to a Clojure reader — `#=` even evaluates — so none may be read as
    /// anything at all.
    #[test]
    fn clojure_only_syntax_is_refused() {
        for text in [
            "#=(java.lang.System/exit 0)",
            "#\"regex\"",
            "'quoted",
            "`syntax",
            "~unquote",
            "@deref",
            "#(inc %)",
            "#'var",
            "^:meta x",
            "::auto",
            "0x10",
            "1/2",
            "#?(:clj 1)",
            "##Other",
        ] {
            assert!(parse(text).is_err(), "{text} was read");
        }
    }

    #[test]
    fn exactly_one_form_is_read() {
        assert!(err("1 2").contains("one form"));
        assert!(err("").contains("empty"));
        assert!(err("  ; only a comment").contains("empty"));
        assert_eq!(ok("  [1]  ; trailing\n"), Edn::Vector(vec![Edn::Int(1)]));
    }

    #[test]
    fn a_keyword_needs_a_name() {
        assert!(parse(":").is_err());
        assert!(parse(":/").is_err());
    }

    #[test]
    fn deep_nesting_is_bounded() {
        let deep = "[".repeat(500) + &"]".repeat(500);
        assert!(err(&deep).contains("deep"));
    }

    #[test]
    fn chained_discards_are_bounded() {
        let chained = "#_".repeat(10_000) + "1";
        assert!(err(&chained).contains("deep"));
    }

    #[test]
    fn a_datomic_answer_reads() {
        let answer = ok(
            "[[{:db/id 17592186045418, :product/sku \"RG-1\", :product/qty 2}] \
             [{:db/id 17592186045419, :product/tags #{\"a\" \"b\"}}]]",
        );
        assert_eq!(answer.items().map(<[Edn]>::len), Some(2));
    }
}
