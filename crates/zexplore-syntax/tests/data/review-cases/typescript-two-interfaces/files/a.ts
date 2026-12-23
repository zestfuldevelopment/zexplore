export interface Reader { close(): void }
export interface Writer { close(): void }
export interface Both extends Reader, Writer {}
export class Base { close() {} }
export class Real extends Base implements Reader {}
export function f(x: Both, y: Real) {
  x.close();
  y.close();
}
