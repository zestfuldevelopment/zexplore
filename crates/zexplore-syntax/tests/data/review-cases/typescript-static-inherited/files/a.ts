class Up {
  static make() { this.build(); }
  static build() {}
  build() {}
  static makes() {}
  end() {}
}
class Low extends Up {
  make() { this.make(); this.build(); super.build(); super.make(); }
  static build() { super.build(); super.make(); super.end(); }
  static run() { this.make(); this.makes(); }
}
Low.make();
new Low().make();
Low.build();
Up.build();
Low.makes();
Low.end();
class Other { end() {} }
interface Closed { make(): void }
class Kid extends Other implements Up, Closed {
  make() {}
  build() {}
  static begin() { this.build(); super.end(); }
  stop() { super.build(); super.end(); }
}
Kid.build();
class Page { show() {} static start() { this.show(); this.open(); } go() { this.show(); } }
namespace Page { export function show() {} export function open() {} }
class Sheet extends Page { open() {} static show() {} }
Sheet.open();
Sheet.show();
Page.show();
class Only implements Up { static make() {} build() {} end() {} }
class Fields extends Up { static makes = () => 1; makes = () => 2; }
Fields.makes;
new Fields().makes;
class Tall { static make() { this.make(); } static run() { this.make(); } }
class Held extends Tall { static make = () => 1; static at() { this.make(); super.make(); } }
class Below extends Held {}
Held.make();
Below.make();
Tall.make();
