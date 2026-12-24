import { brought } from './b';
function target() {}
function targets() {}
export class Up {
  make() {}
  draw() {}
  load() {}
  stay() {}
  static open() {}
  static shut() {}
  run() { this.make(); this.draw(); this.load(); this.stay(); }
  static go() { this.open(); this.shut(); }
}
export class Low extends Up {
  make = target;
  draw = () => targets();
  load = brought;
  stay() {}
  static open = target;
}
export class Other {
  make() {}
  stay = target;
  run() { this.make(); }
}
export function use(x: Up) { x.make(); Up.open(); }
