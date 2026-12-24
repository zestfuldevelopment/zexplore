export class Page {
  show() {}
  run() { this.show(); }
  static start() { this.show(); this.make(); }
}
export namespace Page {
  export function show() {}
  export function make() {}
  function quiet() {}
}
class Sheet extends Page { go() { super.show(); } }
function use(page: Page, sheet: Sheet) { page.show(); sheet.show(); page.make(); }
Page.show();
Page.make();
Page.quiet();
Sheet.show();
class Own extends Page { static make() {} }
Own.make();
class Other { static make() {} }
class Kid extends Other implements Page { show() {} }
Kid.make();
class Low extends Page { make() {} }
Low.make();
