export let port = 80;
export interface Input { port: number }
export function f(o: Input) { ({ port } = o); }
export function g(items: Input[]) { for ({ port } of items) {} }
export function h(o: Input) { let ports = 1; ({ port: ports = 2 } = o); }
export function i(o: Input) { var { port } = o; }
