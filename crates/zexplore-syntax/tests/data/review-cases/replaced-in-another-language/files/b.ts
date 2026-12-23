export class B {
  close() {}
  seek() {}
  run() { this.close(); this.seek(); }
}
