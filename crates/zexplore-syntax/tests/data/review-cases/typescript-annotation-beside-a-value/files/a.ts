export interface Config { port: number }
export function Config() {}
export function f(Config: Config) { return Config.port; }
export function g(Config: number, { port }: Config) {}
export const h = { port: 80 } as Config;
export namespace ns { export interface Part { size: number } }
export function i(ns: number) { let x: ns.Part; }
export class K implements ns.Part { size = 1 }
