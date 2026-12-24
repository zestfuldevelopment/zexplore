export function parse(text: string) { return text; }
export namespace parse {
  export function helper(text: string) { return helped(text); }
  export function Opts() {}
}
export namespace parse {
  function helper(text: string) { return text; }
  export function first(text: string) { return helper(text); }
  function helped(text: string) { return text; }
  export interface Opts {}
}
function helped(text: string) { return text; }
export namespace Tools { export function open() {} }
export namespace Tools { function open() {} open(); }
export class Page { show() {} run() { this.show(); } }
export namespace Page { export function show() {} function quiet() {} }
parse.helper("a");
