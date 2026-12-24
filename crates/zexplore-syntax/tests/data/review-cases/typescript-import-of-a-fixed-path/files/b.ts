export async function one() { const { run } = await import('./a'); run(); }
export async function two() { (await import('./a')).ran(); }
export async function three() { await import('./a'); }
let x: import('./a').Foo;
let y: typeof import('./a');
export async function four() { const { default: Case } = await import('./a'); new Case(); }
export async function five() { import('./a').then(({ ran }) => ran()); }
export function six() { return import('./a'); }
export async function seven() { const m = await import('./a'); m.run(); }
export async function eight(p: string) { await import(p); }
export async function nine() { const fs = await import('fs'); fs.readFile(); }
export async function ten() { const { run, ...rest } = await import('./a'); }
class Up { make() {} }
class Wrong extends (await import('./a')).Up { go() { this.make(); } }
export async function eleven(k: string) { const { [k]: some } = await import('./a'); return some; }
export function twelve(k: string) { return import('./a').then(({ [k]: some }) => some); }
export async function thirteen() { const { default: { ...all } } = await import('./a'); return all; }
export async function fourteen() { const { 'run': named } = await import('./a'); return named; }
export async function fifteen() { const { default: { size } } = await import('./a'); return size; }
