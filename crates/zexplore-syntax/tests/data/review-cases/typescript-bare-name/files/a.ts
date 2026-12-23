function load() {}
export class A<Item> {
  load() {}
  run(x: Item) { load(); }
}
export enum E { One = 1, Two = One + 1 }
