export function parse(text: string) { return text; }
export namespace parse {
  function helper(text: string) { return text; }
  export function first(text: string) { return helper(text); }
  export interface Opts {}
}
export namespace parse {
  export function helper(text: string) { return text; }
  export function helpers() {}
  export function Opts() {}
}
parse.helper("a");
parse.Opts();
let opts: parse.Opts;
function lone() {}
namespace lone { function helper() {} }
lone.helper();
namespace Tools {
  function hidden() {}
  export function open() { hidden(); }
}
Tools.hidden();
Tools.open();
namespace Two { function hidden() {} }
namespace Two { export function hidden() {} }
Two.hidden();
enum Level { Low }
namespace Level { function secret() {} export function parse() {} }
Level.secret();
Level.parse();
Level.Low;
namespace Half { export interface Box {} function Box() {} }
Half.Box();
let box: Half.Box;
declare namespace Known { function open(): void; }
Known.open();
