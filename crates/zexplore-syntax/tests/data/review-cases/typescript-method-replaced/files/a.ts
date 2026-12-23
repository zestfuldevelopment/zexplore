export class A {
  read() {}
  close() {}
  seek() {}
  tell() {}
  run() { this.read(); this.close(); this.seek(); this.tell(); }
}
