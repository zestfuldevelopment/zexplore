export class A {
  read() {}
  close() {}
  constructor(f: () => void) {
    this.read = f;
    this.close = this.close.bind(this);
  }
  run() { this.read(); this.close(); }
}
