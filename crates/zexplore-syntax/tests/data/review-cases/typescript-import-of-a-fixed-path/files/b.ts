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
