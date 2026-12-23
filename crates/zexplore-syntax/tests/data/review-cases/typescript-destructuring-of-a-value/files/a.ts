export class Source { read(): void {} reed(): void {} }
export function fallback(): void {}
export function one({ read }: Source) {}
export function two(source: Source) { const { read = fallback } = source; }
export function three(o: any) { const { read: r, 'reed': s } = o; }
export function four(all: any[]) { for (const { read } of all) {} }
export function five() { try {} catch ({ reed }) {} }
export function six(o: any) { let read; ({ read } = o); }
export function seven(o: any) { const { nested: { read } } = o; }
