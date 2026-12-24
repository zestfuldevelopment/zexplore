export class Box {
  get handler() { return () => 1; }
  handlers() {}
  run() { this.handler(); }
  runAll() { this.handlers(); }
}
