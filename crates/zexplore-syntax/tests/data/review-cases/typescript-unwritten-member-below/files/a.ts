declare function pick(): string;

export class A {
  load() {}
}

export class B extends A {
  [pick()]() {}
}

export class Other {
  load() {}
}

export function go(a: A, other: Other) {
  a.load();
  other.load();
}
