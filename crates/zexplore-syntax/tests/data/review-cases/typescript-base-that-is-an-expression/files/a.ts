function get(): any { return {}; }
class Up { make() {} run() { this.make(); } static open() {} static at() { this.open(); } }
class Wrong extends get().Up { go() { this.make(); super.make(); } static on() { this.open(); } }
class Right extends Up { go() { this.make(); super.make(); } static on() { this.open(); } }
class Ups { make() {} static open() {} }
