export class A {
  read() {}
  close() {}
  run() { this.read(); this.close(); }
}
export class B extends A {
  read = () => {};
}
