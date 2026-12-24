const Symbol = { iterator: 'run' };
export function run(items: any) { items[Symbol.iterator](); }
