export enum Level { Low = 1 }
export enum Levels { Low = 5 }
export enum Level { High = Low + 1 }
export namespace Level { export function parse() {} }
export interface Shape { area(): number; }
export interface Shape { name: string; }
export interface Shapes { name: string; }
export function use(shape: Shape) {
  shape.area();
  Level.parse();
  return [shape.name, Level.High, Level.Low];
}
