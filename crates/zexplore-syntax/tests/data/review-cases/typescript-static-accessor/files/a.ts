export class Box {
  static get value() { return 1; }
  get value() { return 2; }
  set value(given: number) {}
  static set value(given: number) {}
  static get size() { return 1; }
  static set size(given: number) {}
  static sizes() { return Box.size; }
}
