interface Source { name: string }
interface Sink { name: string }
export function f(n: string) {
    const a: Source = { name: n };
    const b = { name: n } as Sink;
    const c = { name: n } satisfies Source;
}
