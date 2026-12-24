export const slots = { run() {}, ran() {} };
export function one() { slots['run'](); }
export function two() { slots[`ran`](); }
export function three(key: 'run') { slots[key](); }
export function four(list: any[]) { list[1](); list['2'](); list[''](); }
export function five(api: any) { const f = api['run']; }
export function six(api: any) { api['ran'](); }
export function seven(api: any) { api['nan'](); }
export const steps = { 10() {}, 100() {} };
export function eight() { steps[0xa](); }
