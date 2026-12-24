interface Base { origin(): string; }
export interface Fault extends Base { code: string; report(): void; }
export interface Faults { code: string; }
export class Fault extends Error {
  show() { return this.code + this.origin(); }
  send() { this.report(); this.show(); }
}
export function make(): Fault { return new Fault(); }
export function read(fault: Fault) { return fault.code; }
