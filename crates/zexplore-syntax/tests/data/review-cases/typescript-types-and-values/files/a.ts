export interface Config { size: number }
export function Config(): void {}
export interface Configs { size: number }
export const Configs = 1;
export type Box = { part: number };
export namespace Box { export const Part = 1; export interface Kind { n: number } }
export interface Shape { side: number }
export const Shape = class { side = 1 };
export namespace Only { export interface Inner { n: number } }
export const Only = { Inner: 1 };
type Alone = number;
interface Solo { n: number }
function use() {
  Config();
  const a = Config;
  new Config();
  const b = Configs;
  Box.Part;
  Only.Inner;
  let c: typeof Config;
  let d: typeof Box.Part;
  let e: typeof Only.Inner;
  let f: typeof Configs;
  [Shape];
  new Shape();
}
class Sub extends Shape {}
class Subs extends Config {}
export { Alone, Solo as Renamed };
let g: Config; let h: Box; let j: Shape; let k: Box.Kind; let l: Only.Inner;
export interface Note { n: number }
export namespace Note { export interface Kind { n: number } }
let m: Note; let n: Note.Kind;
namespace Runs { use(); }
interface Runs { n: number }
Runs;
