let a: import('./a').Foo;
let b: import('./a').Both;
let c: typeof import('./a').Both;
export async function f() { (await import('./a')).Both; }
