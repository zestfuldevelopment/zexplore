export function other(x: number): number { return x + 1; }
export const pickFixed = (x: number): number => x;
export let pick = (x: number): number => x;
export let pickOnce = (x: number): number => x;
export var pickVar = function (x: number): number { return x; };
export function swap(): void { pick = other; }
pickVar = other;
export function one(): number { return pickFixed(1); }
export function two(): number { return pick(1); }
export function three(): number { return pickOnce(1); }
export function four(): number { return pickVar(1); }
