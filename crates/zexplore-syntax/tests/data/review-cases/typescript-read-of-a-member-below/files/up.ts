export class Up {
  val = 1;
  vals = 1;
  held = 1;
  far = 1;
  static kind = 1;
  get size() { return 1; }
  set size(to) {}
  make() {}
  turn() {}
  get wide() { return 1; }
  set wide(to) {}
  read() { return [this.val, this.vals, this.size, this.make, this.far]; }
  write() { this.val = 2; this.vals = 2; this.held = 2; this.size = 2; }
  call() { this.val(); this.size(); this.make(); this.vals(); }
  swap() { this.turn(); return [this.turn, this.wide]; }
  static sort() { return this.kind; }
}
export class Other { val = 1; size = 1; make = 1; read() { return [this.val, this.size, this.make]; } }
export class Shape implements Up { vals = 3; read() { return this.vals; } }
new Up().val;
new Up().size = 1;
