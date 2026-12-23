export class A {
  read() {}
  seek() {}
  close() {}
  run() { this.read(); this.seek(); this.close(); }
}
