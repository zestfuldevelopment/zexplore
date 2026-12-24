export class Up {
  val = 1;
  vals = 1;
  held = 1;
  far = 1;
  static kind = 1;
  get size() { return 1; }
  make() {}
  read() { return [this.val, this.vals, this.size, this.make, this.far]; }
  write() { this.val = 2; this.vals = 2; this.held = 2; }
  call() { this.val(); this.size(); this.make(); this.vals(); }
  static sort() { return this.kind; }
}
export class Other { val = 1; size = 1; make = 1; read() { return [this.val, this.size, this.make]; } }
export class Shape implements Up { vals = 3; read() { return this.vals; } }
const up = new Up();
up.val;
