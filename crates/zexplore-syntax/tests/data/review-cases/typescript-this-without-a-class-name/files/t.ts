import { A } from './a';
export function wrap(f: any) {
  return class extends A { constructor() { super(); this.read = f; } };
}
this.seek = null;
export const later = (f: any) => { this.tell = f; };
