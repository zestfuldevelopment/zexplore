class F { read() {} }
class M { read() {} }
function parse() {}
export function two() { let s = new F(); s.read(); s = new M(); }
export function once() { let s = new F(); s.read(); }
export function written() { let s: F = new F(); s = new M(); s.read(); }
export function swapped() { let f = () => 1; f = parse; f(); }
export function inner() { let g = () => 1; const set = () => { g = parse; }; g(); }
export function still() { let h = () => 1; h = () => 2; h(); }
export function block(c: boolean) { var i = () => 1; if (c) { var i = parse; } i(); }
export function spread(x: any) { let j = () => 1; [j] = x; j(); }
