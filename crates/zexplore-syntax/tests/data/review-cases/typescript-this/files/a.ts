export class A {
  helper() {}
  run() {
    const o = { go() { this.helper(); }, helper() {} };
    function f() { this.helper(); }
    const g = function () { this.helper(); };
    const h = () => this.helper();
  }
}
