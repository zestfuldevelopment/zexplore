import * as config from './config';
export function one(x: string) { const { parse } = config; return parse(x); }
export function two(x: string) { const { parse: p } = config; return p(x); }
export function three(x: string) { let { parseAll } = config; return parseAll(x); }
export const { parseAll: all } = config;
