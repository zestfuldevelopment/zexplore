export interface Item {}
export interface Items {}
export class Box<Item> {
  held?: Item
  take(x: Item): Items { return null! }
}
export function other(x: Item) {}
