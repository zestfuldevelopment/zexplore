export function parse(text: string) { return text; }
export function parser() {}
export namespace parse {
  export function strict(text: string) { return parse(text); }
  export function stricter() {}
  strict("now");
}
parse.strict("a");
parse("b");
