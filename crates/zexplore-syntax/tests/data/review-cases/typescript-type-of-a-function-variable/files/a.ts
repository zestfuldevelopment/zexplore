export type Transform = (n: number) => number
export type Transforms = (n: number) => number
export const twice: Transform = (n) => n * 2
export const thrice: Transforms = function (n) { return n * 3 }
export interface Shape {}
export const Square: new () => Shape = class {}
