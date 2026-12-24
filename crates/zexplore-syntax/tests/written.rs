//! EXP-COV-003: every place that writes a name is found, and what stands there.
use zexplore_syntax::facts::Position;
use zexplore_syntax::lang::Grammar;
use zexplore_syntax::written::{What, written};

/// `line:column what`, for each place that writes `parse`.
fn places(grammar: Grammar, source: &str) -> Vec<String> {
    let found = written(grammar, source.as_bytes(), &|word| word == "parse");
    let show = |w: &zexplore_syntax::written::Written| {
        format!("{}:{} {:?}", w.at.line, w.at.column, w.what)
    };
    found.iter().map(show).collect()
}

const START: Position = Position { line: 1, column: 1 };
/// An import's path, wherever its statement is.
const PATH: What = What::ImportPath {
    first: START,
    last: START,
};

/// Each line writes the name once, or not at all where a comment or a longer text has it.
fn check(grammar: Grammar, lines: &[(&str, Option<What>)]) {
    for (source, expected) in lines {
        let found = written(grammar, source.as_bytes(), &|word| word == "parse");
        let found = found.iter().map(|w| match w.what {
            What::ImportPath { .. } => PATH,
            what => what,
        });
        let found: Vec<What> = found.collect();
        assert_eq!(found, Vec::from_iter(*expected), "{source}");
    }
}

#[test]
fn exp_cov_003_every_place_in_python_is_sorted() {
    use What::{Code, Declares, Key, Naming};
    check(
        Grammar::Python,
        &[
            ("parse(1)", Some(Code)),
            ("x.parse", Some(Code)),
            ("from a import parse", Some(Code)),
            ("from a import b as parse", Some(Code)),
            ("global parse", Some(Code)),
            ("def parse(): pass", Some(Code)),
            ("parses(1); _parse(1)", None),
            ("# parse(1)", None),
            // Places that bind it.
            ("parse = 1", Some(Declares)),
            ("a, (*parse, b) = c", Some(Declares)),
            ("for parse in b: pass", Some(Declares)),
            ("[1 for parse in b]", Some(Declares)),
            ("with a as parse: pass", Some(Declares)),
            ("def f(parse): pass", Some(Declares)),
            ("def f(parse: int = 1): pass", Some(Declares)),
            ("def f(*parse): pass", Some(Declares)),
            ("lambda parse: 1", Some(Declares)),
            ("(parse := 1)", Some(Declares)),
            ("match a:\n  case parse: pass", Some(Declares)),
            // A type parameter, and what only looks like one.
            ("def f[parse](a): pass", Some(Declares)),
            ("class C[A, parse]: pass", Some(Declares)),
            ("def f[parse: int](a): pass", Some(Declares)),
            ("def f[*parse](a): pass", Some(Declares)),
            ("def f[**parse](a): pass", Some(Declares)),
            ("type A[parse] = int", Some(Declares)),
            ("type A[parse: int] = int", Some(Declares)),
            ("def f[T: parse](a): pass", Some(Code)),
            ("def f[T: list[parse]](a): pass", Some(Code)),
            ("def f(a: list[parse]): pass", Some(Code)),
            ("a: parse[int] = 1", Some(Code)),
            ("type A[T] = list[parse]", Some(Code)),
            ("type parse[T] = int", Some(Code)),
            // A target that is no plain name, a default, an annotation and a compared value.
            ("parse[0] = 1", Some(Code)),
            ("def f(a=parse): pass", Some(Code)),
            ("def f(a: parse): pass", Some(Code)),
            ("match a:\n  case b.parse: pass", Some(Code)),
            ("f(parse=1)", Some(Key)),
            ("f(a=parse)", Some(Code)),
            ("import a.parse", Some(PATH)),
            ("import a.parse as b", Some(PATH)),
            ("from .parse import b", Some(PATH)),
            ("from a import b.parse", Some(Code)),
            // Strings.
            ("x = 'parse'", Some(Naming)),
            ("x = 'pkg.cli:parse'", Some(Naming)),
            ("x = b'parse'", Some(Naming)),
            ("x = 'parse(text)'", None),
            ("x = 'parse-mode'", None),
            ("x = 'could not parse'", None),
            ("x = 'p\\u0061rse'", Some(Naming)),
            ("x = 'p\\x61rse'", Some(Naming)),
            ("x = 'p\\141rse'", Some(Naming)),
            ("x = r'p\\x61rse'", None),
            ("x = 'p\\N{LATIN SMALL LETTER A}rse'", Some(Naming)),
            ("x = '\\N{BULLET}'", None),
            ("x = f'{parse}'", Some(Code)),
            ("x = f'{a}parse'", None),
            ("def f(a: 'list[parse]'): pass", Some(Naming)),
            ("__all__ = ['parse']", None),
            ("__all__ += ('parse',)", None),
            ("__all__ = a + ['parse']", None),
            ("names = ['parse']", Some(Naming)),
        ],
    );
}

#[test]
fn exp_cov_003_every_place_in_typescript_is_sorted() {
    use What::{
        Code, Declares, DeclaresType, Key, Member, Naming, NamingMember, NotFollowed, Signature,
        Type, VariableAndKey,
    };
    check(
        Grammar::TypeScript,
        &[
            ("parse(1)", Some(Code)),
            ("x.parse", Some(Code)),
            ("parse = 1", Some(Code)),
            ("x = { parse }", Some(VariableAndKey)),
            ("import { parse } from 'a'", Some(Code)),
            ("import parse from 'a'", Some(Code)),
            ("// parse(1)", None),
            ("/** parse */", None),
            ("x = /parse/", None),
            // The three forms of ZEXP-99.
            ("const a: parse = (n) => n", Some(Type)),
            ("type A = { [parse]?: number }", Some(Code)),
            ("class A { readonly [B.parse] = 1 }", Some(Code)),
            // Places that bind it.
            ("const parse = 1", Some(Declares)),
            ("const { a: parse } = b", Some(Declares)),
            ("const { parse = 1 } = b", Some(Member)),
            ("const { parse } = b", Some(Member)),
            // It writes a variable and reads a member.
            ("({ parse } = b)", Some(VariableAndKey)),
            ("function f({ parse }: a) {}", Some(Member)),
            ("const [, ...parse] = b", Some(Declares)),
            ("function f(parse: number) {}", Some(Declares)),
            ("parse => 1", Some(Declares)),
            ("try {} catch (parse) {}", Some(Declares)),
            ("for (const parse of b) {}", Some(Declares)),
            ("for (parse of b) {}", Some(Code)),
            ("function f<parse>() {}", Some(DeclaresType)),
            ("type A = { [parse in B]: 1 }", Some(DeclaresType)),
            ("function f(a = parse) {}", Some(Code)),
            ("const { a = parse } = b", Some(Code)),
            ("function parse(a: number): void", Some(Signature)),
            ("function parse() {}", Some(Code)),
            ("x = { parse: 1 }", Some(Key)),
            ("const { parse: a } = b", Some(Member)),
            ("interface A { parse: number }", Some(Key)),
            ("parse: for (;;) {}", Some(Key)),
            ("x = { a: parse }", Some(Code)),
            // Types, and values beside them.
            ("const a = b as parse", Some(Type)),
            ("class A implements parse {}", Some(Type)),
            ("a<parse>()", Some(Type)),
            ("let a: b.parse", Some(Type)),
            ("let a: parse.B", Some(Member)),
            ("import a = parse.B", Some(Member)),
            ("let a: typeof parse", Some(Code)),
            ("class A extends parse {}", Some(Code)),
            ("export = parse", Some(NotFollowed)),
            ("export default parse", Some(Code)),
            ("export { parse }", Some(Code)),
            // Strings.
            ("x = 'parse'", Some(Naming)),
            ("x = `parse`", Some(Naming)),
            ("x['parse']", Some(NamingMember)),
            ("const { 'parse': a } = b", Some(NamingMember)),
            ("import { 'parse' as a } from 'b'", Some(NamingMember)),
            ("let a: B['parse']", Some(NamingMember)),
            ("x['parse' + a]", Some(Naming)),
            ("type A = Pick<B, 'parse'>", Some(Naming)),
            ("x = 'p\\u{61}rse'", Some(Naming)),
            // Half of a character and a whole one.
            ("x = '\\ud83d'", None),
            ("x = '\\ud83d\\ude42.parse'", Some(Naming)),
            ("x = 'could not parse'", None),
            ("x = `parse ${a}`", None),
            ("x = `${parse}`", Some(Code)),
            ("import { a } from './parse'", Some(PATH)),
            ("export * from './parse'", Some(PATH)),
            ("import a = require('./parse')", Some(PATH)),
            // A function that loads something, and `import()` is one.
            ("import('./parse')", Some(Naming)),
            ("load('./parse')", Some(Naming)),
            ("p\\u0061rse(1)", Some(Code)),
        ],
    );
    let jsx = "x = <a parse=\"b\" c='parse'>parse {parse}</a>";
    assert_eq!(
        places(Grammar::Tsx, jsx),
        ["1:8 Key", "1:21 Naming", "1:35 Code"]
    );
    let import = "a();\nimport {\n  b,\n} from './parse';";
    let path = What::ImportPath {
        first: Position { line: 2, column: 1 },
        last: Position {
            line: 4,
            column: 18,
        },
    };
    let found = written(Grammar::TypeScript, import.as_bytes(), &|w| w == "parse");
    assert_eq!((found.len(), found[0].what), (1, path));
    // A private member has the sign in its name.
    let private = "class A { #parse = 1; parse = this.#parse }";
    let found = |name: &'static str| {
        let found = written(Grammar::TypeScript, private.as_bytes(), &|w| w == name);
        found.iter().map(|w| w.at.column).collect::<Vec<_>>()
    };
    assert_eq!((found("#parse"), found("parse")), (vec![11, 36], vec![23]));
}

#[test]
fn exp_plat_003_a_place_counts_bytes_and_lines_as_everywhere() {
    let source = "\u{feff}parse(1)\r\nx = 'é'; parse(2)\r\n\r\n  parse(3)";
    let expected = ["1:4 Code", "2:11 Code", "4:3 Code"];
    assert_eq!(places(Grammar::Python, source), expected);
    assert_eq!(places(Grammar::TypeScript, source), expected);
}

/// A field may be called `function`, and then the keyword is still no use of it.
#[test]
fn exp_cov_003_a_keyword_is_not_a_name() {
    let count = |grammar, source: &str, name: &str| {
        written(grammar, source.as_bytes(), &|word| word == name).len()
    };
    let field = "function f(o) { return o.function }";
    assert_eq!(count(Grammar::TypeScript, field, "function"), 1);
    let from = "import { from } from './a'; type type = 1; from(1);";
    assert_eq!(count(Grammar::TypeScript, from, "from"), 2);
    assert_eq!(count(Grammar::TypeScript, from, "type"), 1);
    assert_eq!(
        count(Grammar::Python, "match match:\n  case 1: pass", "match"),
        1
    );
    // The grammar takes the second for a statement of Python 2.
    let print = "print(1)\nprint >> 1";
    assert_eq!(count(Grammar::Python, print, "print"), 2);
}
