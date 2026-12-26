const key = process.env.ZEXP_FIXTURE_KEY;

export class InstanceCase {
    load() { return "instance written"; }
    [key]() { return "instance computed"; }
    go() { return this.load(); }

    static loads() { return "control"; }
    static go() { return this.loads(); }
}

class Base {
    static load() { return "static written"; }
}

export class StaticCase extends Base {
    static [key]() { return "static computed"; }
    static go() { return this.load(); }
}

declare enum ExternalKeys { Runtime }

export class AmbientCase {
    load() { return "ambient written"; }
    loads() { return "ambient control"; }
    [ExternalKeys.Runtime]() { return "ambient computed"; }
    go() { return this.load(); }
}
