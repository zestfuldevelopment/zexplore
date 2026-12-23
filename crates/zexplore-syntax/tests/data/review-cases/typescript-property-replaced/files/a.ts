export class Box {
  get value() { return 1; }
  set value(given: number) {}
  get values() { return 1; }
  get size() { return 1; }
  read() { return this.value + this.values + this.size; }
}
Object.defineProperty(Box.prototype, "value", { value: 2 });
Object.defineProperties(Box.prototype, { size: { value: 2 } });
