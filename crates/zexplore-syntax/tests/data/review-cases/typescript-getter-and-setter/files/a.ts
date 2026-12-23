export class Box {
  get value(): number { return this.held(); }
  held() { return 1; }
  set value(given: number) { this.store(given); }
  store(given: number) {}
  grow() { this.value = this.value + 1; }
  values() {}
}
export class Bag {
  value() {}
  values() { this.value(); }
}
export interface Shape {
  get size(): number;
  set size(given: number);
  sizes(): number;
}
export function read(shape: Shape) { return shape.size; }
