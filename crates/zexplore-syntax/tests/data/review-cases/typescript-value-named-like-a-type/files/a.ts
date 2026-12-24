export interface Config { port: number }
export interface Shape { side: number }
export function configure(Config: Config) { return 1; }
export function make() { const Config = { port: 80 } as Config; }
export function draw(Shape: number) { let s: Shape; }
export function join(Shape: number) { class Box implements Shape {} }
export function generic<Config>(x: Config) { return x; }
export function value(Config: number) { return Config; }
