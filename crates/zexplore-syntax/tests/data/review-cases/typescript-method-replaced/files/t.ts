import { A } from './a';
export function patch(o: any, f: any, name: string) {
  A.prototype.read = f;
  Object.defineProperty(o, 'seek', { value: f });
  Object.assign(o, { tell: f });
  o[name] = f;
}
