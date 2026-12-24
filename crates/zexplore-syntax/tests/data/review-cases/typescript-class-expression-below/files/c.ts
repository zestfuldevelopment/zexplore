import { Held } from 'outside';
class Loaded {}
export const load = async () => class extends (await import('./a')).Loaded { seek() {} };
export class Factory {
  Held: any;
  build() { return class extends this.Held { poll() {} }; }
}
