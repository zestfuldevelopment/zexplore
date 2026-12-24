export class Page { static Show = 1; static open() {} static Shows = 2; static Part = 3; }
export namespace Page { export interface Show { n: number } export type open = number; export namespace Part { export interface Inner { n: number } } }
const a = Page.Show;
const { Show } = Page;
const b = Page.open;
Page.open();
let c: Page.Show;
class Leaf extends Page { static read() { return [this.Show, super.Show, this.open]; } }
Leaf.Show;
class Up {
  static val = 1;
  static vals = 1;
  static get size() { return 1; }
  static make() { return () => 1; }
  static lone() {}
  static read() { return [this.val, this.vals, this.size, this.make, this.lone]; }
  static call() { this.make(); this.size(); this.lone(); }
}
class Low extends Up {
  static val = 2;
  static get size() { return 2; }
  static make() { return () => 2; }
}
class Got extends Low { static get make() { return () => () => 3; } }
Low.val;
Low.make;
Got.make();
class Held { static run = () => 1; static runs() {} static at() { this.run(); this.runs(); } }
class Below extends Held {}
Held.run();
Below.run();
Held.runs();
Page.Part;
