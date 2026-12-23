export class Box {
  get value() { return 1; }
  set value(given: number) {}
  get size() { return 1; }
  read() { return this.value + this.size; }
}
export function fill(box: Box, other: any) {
  box.value = 1;
  other.value = 2;
  other.size = 2;
  Object.assign(box, { value: 3 });
}
