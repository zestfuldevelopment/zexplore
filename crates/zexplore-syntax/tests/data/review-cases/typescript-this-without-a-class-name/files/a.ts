export class A {
  read() {}
  seek() {}
  tell() {}
  close() {}
  run() { this.read(); this.seek(); this.tell(); this.close(); }
}
