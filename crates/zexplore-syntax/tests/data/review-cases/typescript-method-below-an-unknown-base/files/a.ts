export class Up {
  size = 1;
  make() {}
  run() { this.make(); }
  read() { return this.size; }
  static build() {}
  static all() { this.build(); }
}
export class Maker {
  maker() {}
  paint() {}
  render() {}
  go() { this.maker(); this.paint(); this.render(); }
}
export class Alone {
  make() {}
  run() { this.make(); }
}
export class Holds {
  load() {}
  run() { this.load(); }
}
