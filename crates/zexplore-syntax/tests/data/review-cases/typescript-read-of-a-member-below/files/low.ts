import { Up } from './up';
export class Low extends Up {
  val = 2;
  static kind = 2;
  get size() { return 2; }
  set size(to) {}
  make() {}
  swapped(other: () => void) { this.turn = other; this.wide = 2; }
  fill() { this.held = 3; return [this.val, this.far, super.make]; }
}
export class Lower extends Low { far = 2; val = 3; }
