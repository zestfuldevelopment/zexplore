export class Page {
  static show() { this.show(); this.shown(); this.title; }
  show() { this.show(); this.shown(); this.title; }
  static shown() {}
  static title = "class";
  title = "object";
  static get size() { return this.title; }
  get size() { return this.title; }
  static last = this.title;
  first = this.title;
  static { this.show(); [1].map(() => this.show()); }
  later = () => this.show();
  static sooner = () => this.show();
  only() {}
}
export const page = new Page();
Page.show();
new Page().show();
Page.title;
Page.size;
Page.only();
new Page().shown();
declare class Known {
  static make(text: string): void;
  make(text: string): void;
}
Known.make("a");
new Known().make("a");
const Held = class {
  static open() {}
  open() {}
};
Held.open();
class Keys {
  static show() {}
  show() {}
  [this.show()]() {}
  static [this.show()] = 1;
}
function either(page: Page | typeof Page, any) { page.show(); any.show(); }
function itself(page: typeof Page) { page.show(); }
