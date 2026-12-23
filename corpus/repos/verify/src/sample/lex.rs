//! Finds the names in a source file for the accuracy sample (EXP-ACC-001).
//!
//! The rule is in `docs/evaluation/unseen-code.md`: a whole name in code,
//! outside comments and strings. Code inside an interpolated string counts.
//! This is separate from the scan in `perf.rs`, whose output is frozen,
//! and from the engine's parser, which the sample measures.

/// A name's first byte and the byte after its last.
pub type Span = (usize, usize);

/// Words that are never a name. Words that are keywords only in some places,
/// such as `type` or `match` in Python, are kept, and a labeller rejects them.
fn reserved(language: &str, word: &str) -> bool {
    let words = match language {
        "rust" => {
            "as async await break const continue crate dyn else enum extern false fn for if \
             impl in let loop match mod move mut pub ref return self Self static struct super \
             trait true type unsafe use where while _"
        }
        "typescript" => {
            "break case catch class const continue debugger default delete do else enum export \
             extends false finally for function if import in instanceof new null return super \
             switch this throw true try typeof var void while with yield await let"
        }
        _ => {
            "False None True and as assert async await break class continue def del elif else \
             except finally for from global if import in is lambda nonlocal not or pass raise \
             return try while with yield"
        }
    };
    words.split_whitespace().any(|w| w == word)
}

/// After these an expression starts, so `/` opens a regular expression and `<`
/// opens an element.
const BEFORE_EXPRESSION: &[&str] = &[
    "await",
    "case",
    "default",
    "delete",
    "do",
    "else",
    "extends",
    "in",
    "instanceof",
    "new",
    "of",
    "return",
    "throw",
    "typeof",
    "void",
    "yield",
];

/// The names in `source`, in order. `jsx` says whether `<` may open an element.
pub fn names(language: &str, jsx: bool, source: &str) -> Vec<Span> {
    let mut lexer = Lexer {
        language,
        jsx,
        source,
        bytes: source.as_bytes(),
        at: 0,
        names: Vec::new(),
    };
    if source.starts_with("#!") && !source.starts_with("#![") {
        lexer.line_end();
    }
    // An unmatched `}` ends one round, so go on until the end of the file.
    while lexer.at < lexer.bytes.len() {
        lexer.code();
    }
    lexer.names
}

/// The length of the text that could be a name at `at`, whether it is code or
/// not: a whole word, or a quoted key or path, as in `{ 'my-key': 1 }`.
pub fn text_name(language: &str, source: &str, at: usize) -> Option<usize> {
    let dollar = language == "typescript";
    let in_word = |c: char| c.is_alphanumeric() || c == '_' || (dollar && c == '$');
    let (before, rest) = (&source[..at], &source[at..]);
    if rest.starts_with("${") {
        return None;
    }
    let last = before.chars().next_back();
    if let Some(quote) = last.filter(|c| language != "rust" && "'\"".contains(*c)) {
        let quoted = rest.find(|c: char| !(in_word(c) || "./@-".contains(c)));
        if let Some(end) = quoted.filter(|end| *end > 0 && rest[*end..].starts_with(quote)) {
            return Some(end);
        }
    }
    let end = rest.find(|c| !in_word(c)).unwrap_or(rest.len());
    let starts = !last.is_some_and(in_word) && !rest.starts_with(|c: char| c.is_numeric());
    (end > 0 && starts).then_some(end)
}

struct Lexer<'a> {
    language: &'a str,
    jsx: bool,
    source: &'a str,
    bytes: &'a [u8],
    at: usize,
    names: Vec<Span>,
}

impl Lexer<'_> {
    fn peek(&self, ahead: usize) -> u8 {
        self.bytes.get(self.at + ahead).copied().unwrap_or(0)
    }

    fn sees(&self, text: &str) -> bool {
        self.bytes[self.at..].starts_with(text.as_bytes())
    }

    fn skip(&mut self, bytes: usize) {
        self.at = (self.at + bytes).min(self.bytes.len());
    }

    /// Past one character. Strings and text can hold any, so a byte step
    /// could stop inside one.
    fn skip_char(&mut self) {
        self.at += 1;
        while self.at < self.bytes.len() && !self.source.is_char_boundary(self.at) {
            self.at += 1;
        }
    }

    fn line_end(&mut self) {
        while self.at < self.bytes.len() && self.bytes[self.at] != b'\n' {
            self.at += 1;
        }
    }

    /// The length of the word that starts here, digits first or not.
    fn word(&self) -> usize {
        let dollar = self.language == "typescript";
        self.source[self.at..]
            .char_indices()
            .find(|(_, c)| !(c.is_alphanumeric() || *c == '_' || (dollar && *c == '$')))
            .map_or(self.bytes.len() - self.at, |(end, _)| end)
    }

    fn comment(&mut self) -> bool {
        if self.language == "python" {
            if self.peek(0) != b'#' {
                return false;
            }
            self.line_end();
        } else if self.sees("//") {
            self.line_end();
        } else if self.sees("/*") {
            let mut depth = 1;
            self.skip(2);
            while self.at < self.bytes.len() && depth > 0 {
                if self.sees("*/") {
                    depth -= 1;
                    self.skip(2);
                } else if self.language == "rust" && self.sees("/*") {
                    depth += 1;
                    self.skip(2);
                } else {
                    self.skip_char();
                }
            }
        } else {
            return false;
        }
        true
    }

    /// Past a string that starts here, prefix included. A name that only looks
    /// like a prefix is left alone.
    fn string(&mut self) -> bool {
        match self.language {
            "rust" => self.rust_string(),
            "typescript" => match self.peek(0) {
                quote @ (b'"' | b'\'') => {
                    self.skip(1);
                    self.quoted(quote);
                    true
                }
                b'`' => {
                    self.template();
                    true
                }
                _ => false,
            },
            _ => self.python_string(),
        }
    }

    /// To the closing quote, or to the end of the line if there is none.
    fn quoted(&mut self, quote: u8) {
        while self.at < self.bytes.len() && self.peek(0) != b'\n' {
            if self.peek(0) == quote {
                self.skip(1);
                return;
            }
            self.escaped();
        }
    }

    fn escaped(&mut self) {
        if self.peek(0) == b'\\' {
            self.skip(1);
        }
        if self.at < self.bytes.len() {
            self.skip_char();
        }
    }

    fn rust_string(&mut self) -> bool {
        let rest = &self.bytes[self.at..];
        let prefix = ["br", "cr", "r", "b", "c", ""].into_iter().find(|p| {
            let after = &rest[(p.len()).min(rest.len())..];
            let hashes = after.iter().take_while(|b| **b == b'#').count();
            rest.starts_with(p.as_bytes())
                && match after.get(hashes) {
                    Some(b'"') => hashes == 0 || p.ends_with('r'),
                    Some(b'\'') => hashes == 0 && *p == "b",
                    _ => false,
                }
        });
        let Some(prefix) = prefix else {
            return self.peek(0) == b'\'' && self.character();
        };
        self.skip(prefix.len());
        if self.peek(0) == b'\'' {
            return self.character();
        }
        if prefix.ends_with('r') {
            let hashes = self.bytes[self.at..]
                .iter()
                .take_while(|b| **b == b'#')
                .count();
            let close = format!("\"{}", "#".repeat(hashes));
            self.skip(hashes + 1);
            let end = self.source[self.at..].find(&close);
            self.at = end.map_or(self.bytes.len(), |end| self.at + end + close.len());
            return true;
        }
        self.skip(1);
        while self.at < self.bytes.len() && self.peek(0) != b'"' {
            self.escaped();
        }
        self.skip(1);
        true
    }

    /// A character literal, or a lifetime or label, which is no name either.
    fn character(&mut self) -> bool {
        self.skip(1);
        if self.peek(0) == b'\\' {
            self.quoted(b'\'');
            return true;
        }
        let mut rest = self.source[self.at..].chars();
        if let (Some(c), Some('\'')) = (rest.next(), rest.next()) {
            self.skip(c.len_utf8() + 1);
        } else {
            self.skip(self.word());
        }
        true
    }

    fn python_string(&mut self) -> bool {
        let rest = &self.bytes[self.at..];
        let prefix = rest.iter().take_while(|b| b.is_ascii_alphabetic()).count();
        let letters = rest[..prefix].to_ascii_lowercase();
        let known: [&[u8]; 11] = [
            b"", b"r", b"b", b"u", b"f", b"t", b"br", b"rb", b"fr", b"rf", b"tr",
        ];
        let Some(quote @ (b'"' | b'\'')) = rest.get(prefix).copied() else {
            return false;
        };
        if !known.contains(&letters.as_slice()) && letters != b"rt" {
            return false;
        }
        let open = if rest[prefix..].starts_with(&[quote; 3]) {
            3
        } else {
            1
        };
        let close = &[quote; 3][..open];
        let code = letters.contains(&b'f') || letters.contains(&b't');
        self.skip(prefix + open);
        while self.at < self.bytes.len() {
            if self.bytes[self.at..].starts_with(close) {
                self.skip(open);
                break;
            }
            match self.peek(0) {
                b'\n' if open == 1 => break,
                b'{' if code && self.peek(1) == b'{' => self.skip(2),
                b'{' if code => {
                    self.skip(1);
                    self.replacement();
                }
                // `\N{DASH}` is a character, and `\{` does not escape the brace.
                b'\\' if code && self.sees("\\N{") && !letters.contains(&b'r') => {
                    self.quoted(b'}');
                }
                b'\\' if code && self.peek(1) == b'{' => self.skip(1),
                _ => self.escaped(),
            }
        }
        true
    }

    /// The code between the braces of a Python f-string, and past the `}`.
    fn replacement(&mut self) {
        let mut depth = 0;
        while self.at < self.bytes.len() {
            // Python 3.12 allows comments, and the same quotes again.
            if self.comment() || self.string() {
                continue;
            }
            let length = self.word();
            if length > 0 {
                self.keep(length);
                continue;
            }
            match self.peek(0) {
                b'(' | b'[' | b'{' => depth += 1,
                b'}' if depth == 0 => {
                    self.skip(1);
                    return;
                }
                b')' | b']' | b'}' => depth -= 1,
                // A conversion, as in `{name!r}`.
                b'!' if depth == 0 && self.peek(1) != b'=' => {
                    self.skip(1);
                    self.skip(self.word());
                    continue;
                }
                b':' if depth == 0 => {
                    self.skip(1);
                    self.format_spec();
                    return;
                }
                _ => {}
            }
            self.skip_char();
        }
    }

    /// The format after the `:`, which can hold braces of its own.
    fn format_spec(&mut self) {
        while self.at < self.bytes.len() {
            match self.peek(0) {
                b'{' => {
                    self.skip(1);
                    self.replacement();
                }
                b'}' => {
                    self.skip(1);
                    return;
                }
                _ => self.skip_char(),
            }
        }
    }

    /// A template string. Its `${}` parts are code.
    fn template(&mut self) {
        self.skip(1);
        while self.at < self.bytes.len() {
            if self.peek(0) == b'`' {
                self.skip(1);
                return;
            }
            if self.sees("${") {
                self.skip(2);
                self.code();
            } else {
                self.escaped();
            }
        }
    }

    /// Past a regular expression, unless the line ends first.
    fn regex(&mut self) -> bool {
        let start = self.at;
        let mut class = false;
        self.skip(1);
        while self.at < self.bytes.len() && self.peek(0) != b'\n' {
            match self.peek(0) {
                b'/' if !class => {
                    self.skip(1);
                    self.skip(self.word());
                    return true;
                }
                b'[' => class = true,
                b']' => class = false,
                _ => {}
            }
            self.escaped();
        }
        self.at = start;
        false
    }

    fn keep(&mut self, length: usize) {
        let span = (self.at, self.at + length);
        let word = &self.source[span.0..span.1];
        let digit = word.starts_with(|c: char| c.is_numeric());
        if length > 0 && !digit && !reserved(self.language, word) {
            self.names.push(span);
        }
        self.skip(length);
    }

    /// Code up to the `}` that closes it, or the end of the file.
    fn code(&mut self) {
        let typescript = self.language == "typescript";
        let mut depth = 0;
        // Whether the last token ends a value, which decides what `/` and `<` mean.
        let mut value = false;
        let mut property = false;
        // The last byte that is not a space or in a comment.
        let mut last = 0;
        while self.at < self.bytes.len() {
            if self.comment() {
                continue;
            }
            if self.string() {
                (value, property) = (true, false);
                continue;
            }
            // `r#type` is the name `type`, although the word is reserved.
            if self.language == "rust" && self.sees("r#") {
                self.skip(2);
                let length = self.word();
                if length > 0 {
                    self.names.push((self.at, self.at + length));
                }
                self.skip(length);
                (value, property) = (true, false);
                continue;
            }
            let length = self.word();
            if length > 0 {
                let word = &self.source[self.at..self.at + length];
                let named = typescript && (property || self.named_like_a_keyword(last, length));
                value = named || property || !BEFORE_EXPRESSION.contains(&word);
                (property, last) = (false, b'a');
                if named && !word.starts_with(|c: char| c.is_numeric()) {
                    self.names.push((self.at, self.at + length));
                    self.skip(length);
                } else {
                    self.keep(length);
                }
                continue;
            }
            let byte = self.peek(0);
            if typescript && !value && byte == b'/' && self.regex() {
                value = true;
                continue;
            }
            if self.jsx && !value && byte == b'<' && self.opens_element() {
                self.element();
                value = true;
                continue;
            }
            match byte {
                b' ' | b'\t' | b'\r' | b'\n' => {}
                b'{' => {
                    depth += 1;
                    value = false;
                }
                b'}' if depth == 0 => {
                    self.skip(1);
                    return;
                }
                b'}' => {
                    depth -= 1;
                    value = false;
                }
                b')' | b']' => value = true,
                // `a! / b` still divides.
                b'!' if value && self.peek(1) != b'=' => {}
                b'.' => {
                    property = true;
                    value = false;
                }
                _ => value = false,
            }
            if !matches!(byte, b'.' | b' ' | b'\t' | b'\r' | b'\n') {
                property = false;
            }
            if !byte.is_ascii_whitespace() {
                last = byte;
            }
            self.skip_char();
        }
    }

    /// Whether a reserved TypeScript word here is a member's own name, as in
    /// `{ default: 1 }` or `delete(key) {}`. A `default:` in a `switch` can be
    /// taken for one. A member called like a statement, such as `catch() {}`,
    /// is missed.
    fn named_like_a_keyword(&self, last: u8, length: usize) -> bool {
        let word = &self.source[self.at..self.at + length];
        if !reserved(self.language, word) {
            return false;
        }
        let starts = matches!(last, b'{' | b'}' | b',' | b';');
        // Without semicolons, a member starts on a line of its own.
        let line = self.source[..self.at].rfind('\n').map_or(0, |at| at + 1);
        let first = self.source[line..self.at].trim().is_empty();
        let after = self.source[self.at + length..].trim_start();
        let key = after.starts_with(':') || after.starts_with("?:");
        let method = after.starts_with('(')
            && [
                "class", "default", "delete", "enum", "export", "extends", "finally",
            ]
            .contains(&word);
        (key && (starts || first)) || (method && starts)
    }

    /// Whether `<` here opens an element and not the type parameters of an
    /// arrow function, which a `.tsx` file writes as `<T,>` or `<T extends U>`.
    fn opens_element(&self) -> bool {
        let rest = &self.source[self.at + 1..];
        if rest.starts_with('>') {
            return true;
        }
        let name = rest
            .find(|c: char| !(c.is_alphanumeric() || "_$.-:".contains(c)))
            .unwrap_or(rest.len());
        let after = rest[name..].trim_start();
        name > 0 && !after.starts_with(',') && !after.starts_with("extends ")
    }

    /// A tag or attribute name. One with a hyphen or a colon names nothing in
    /// the source.
    fn tag(&mut self) {
        let rest = &self.source[self.at..];
        let end = rest
            .find(|c: char| !(c.is_alphanumeric() || "_$.-:".contains(c)))
            .unwrap_or(rest.len());
        if rest[..end].contains(['-', ':']) {
            self.skip(end);
            return;
        }
        let end = self.at + end;
        while self.at < end {
            // A reserved word is a name here, as in `<A class="b" />`.
            let length = self.word();
            if length > 0 {
                self.names.push((self.at, self.at + length));
            }
            self.skip(length);
            if self.at < end {
                self.skip(1);
            }
        }
    }

    fn element(&mut self) {
        self.skip(1);
        self.tag();
        let mut generic = 0;
        while self.at < self.bytes.len() {
            if self.comment() {
                continue;
            }
            match self.peek(0) {
                b'/' if self.peek(1) == b'>' => {
                    self.skip(2);
                    return;
                }
                b'<' => {
                    generic += 1;
                    self.skip(1);
                }
                b'>' if generic > 0 => {
                    generic -= 1;
                    self.skip(1);
                }
                b'>' => {
                    self.skip(1);
                    self.children();
                    return;
                }
                b'{' => {
                    self.skip(1);
                    self.code();
                }
                // Attribute strings have no escapes and may span lines.
                quote @ (b'"' | b'\'') => {
                    self.skip(1);
                    let end = self.bytes[self.at..].iter().position(|b| *b == quote);
                    self.skip(end.map_or(self.bytes.len(), |end| end + 1));
                }
                b'=' if self.peek(1) == b'<' => {
                    self.skip(1);
                    self.element();
                }
                _ if self.word() > 0 => self.tag(),
                _ => self.skip_char(),
            }
        }
    }

    fn children(&mut self) {
        while self.at < self.bytes.len() {
            if self.sees("</") {
                self.skip(2);
                self.tag();
                while self.at < self.bytes.len() && self.peek(0) != b'>' {
                    self.skip_char();
                }
                self.skip(1);
                return;
            }
            match self.peek(0) {
                b'{' => {
                    self.skip(1);
                    self.code();
                }
                b'<' => self.element(),
                _ => self.skip_char(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(language: &str, source: &str) -> String {
        names(language, language == "typescript", source)
            .into_iter()
            .map(|(from, to)| &source[from..to])
            .collect::<Vec<_>>()
            .join(" ")
    }

    // Each source holds the similar names `parse` and `parse_config`. A name
    // starting with `no` must never be found.

    #[test]
    fn exp_acc_001_rust_names() {
        for (source, expected) in [
            (
                "fn parse(x: u32) { parse_config(x) }",
                "parse x u32 parse_config x",
            ),
            ("// no\n/* no /* no */ no */ parse", "parse"),
            (
                r##"f("no \" no", r"no\", r#"no " no"#, b"no", br"no", c"no")"##,
                "f",
            ),
            (r"f('n', '\'', '\u{6e}', b'n', 'é') + parse", "f parse"),
            (
                "fn f<'no>(x: &'no str) { 'no: loop { break 'no } }",
                "f x str",
            ),
            ("r#type.r#match(brr, r, b)", "type match brr r b"),
            ("1u32 + 0xno + 1.max(2) + 1_000.5e3", "max"),
            ("println!(\"{no}\", parse)", "println parse"),
            ("größe + _x + _", "größe _x"),
            ("#![allow(dead_code)]\nparse", "allow dead_code parse"),
        ] {
            assert_eq!(found("rust", source), expected, "{source}");
        }
    }

    #[test]
    fn exp_acc_001_python_names() {
        for (source, expected) in [
            (
                "def parse(x): return parse_config(x)",
                "parse x parse_config x",
            ),
            ("'no' \"no # no\" # no\nparse", "parse"),
            ("'''no\n'no' ''' + parse", "parse"),
            ("rb'no\\'' + Rb\"no\" + parse", "parse"),
            (
                "f'{a} no {{no}} {b[\"no\"]:>{c}} {d!r:no}' + parse",
                "a b c d parse",
            ),
            (
                "f'{a:%Y-%m-%d} {x if a != b else y}' + parse",
                "a x a b y parse",
            ),
            (
                "f'\\N{NO DASH} \\{a} {f(b, k=lambda: {c: 1})}' + parse",
                "a f b k c parse",
            ),
            ("f'{a", "a"),
            ("f'{a['no']}' + parse", "a parse"),
            ("f\"\"\"{\na}\nno\"\"\" + parse", "a parse"),
            ("'no\nparse", "parse"),
            ("self.x = foo'no'", "self x foo"),
            ("@parse\nclass A(B): größe = 0x1f", "parse A B größe"),
            ("#!/usr/bin/env no\nparse", "parse"),
        ] {
            assert_eq!(found("python", source), expected, "{source}");
        }
    }

    #[test]
    fn exp_acc_001_typescript_names() {
        for (source, expected) in [
            (
                "function parse($x) { parse_config($x) }",
                "parse $x parse_config $x",
            ),
            ("'no' + \"no\" /* no */ + parse // no", "parse"),
            ("`no ${a + `no ${ {b} }`} no` + parse", "a b parse"),
            ("x = /no[/]no\\/no/gi.test(parse)", "x test parse"),
            ("return /no/", ""),
            ("a / b / c", "a b c"),
            (
                "f(a) / b / c; a[0] / b / c; a! / b / c",
                "f a b c a b c a b c",
            ),
            ("a.in / b / c", "a in b c"),
            ("class A {\n  x: B\n  default?: C\n}", "A x B default C"),
            ("this.#x = <T,>(y: T) => y", "x T y T y"),
            ("a < b && c > d", "a b c d"),
            ("a.delete(b); c?.return / d / e", "a delete b c return d e"),
            ("x = { default: a, class: b }", "x default a class b"),
            ("class A { delete(x) {} }", "A delete x"),
            ("delete a.b; if (x) {} for (;;) {}", "a b x"),
            ("x ? null : this", "x"),
        ] {
            assert_eq!(found("typescript", source), expected, "{source}");
        }
    }

    #[test]
    fn exp_acc_001_text_in_an_element_is_not_a_name() {
        for (source, expected) in [
            ("x = <a>no it's no {parse} no</a>; y", "x a parse a y"),
            (
                "return <A.B c=\"no\" d={parse} {...e} aria-no />; y",
                "A B c d parse e y",
            ),
            ("(<>no<br/>no{ok && <b>no</b>}</>)", "br ok b b"),
            ("<L<T> x='no\nno'>no</L>", "L T x L"),
            ("<T extends U>(x: T) => x", "T U x T x"),
            ("x = <A class='no' />", "x A class"),
        ] {
            assert_eq!(found("typescript", source), expected, "{source}");
        }
        // Without elements, `<` opens a cast.
        let cast = "x = <T>y; z";
        let spans = names("typescript", false, cast);
        assert_eq!(spans.len(), 4);
    }

    #[test]
    fn exp_acc_001_broken_source_ends_and_keeps_to_characters() {
        for source in [
            "\"é", "'é", "`é${", "/*é", "r#\"é", "f'{é", "'''é", "<a>é", "<a é", "/é", "}}é",
            "'\\", "\\",
        ] {
            for language in ["rust", "python", "typescript"] {
                for (from, to) in names(language, true, source) {
                    assert!(source.get(from..to).is_some(), "{language} {source}");
                }
            }
        }
    }
}
