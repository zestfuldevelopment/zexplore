fn parse() {}
pub fn plain() {
    let mut f: fn() = || {};
    f = parse;
    f();
}
pub fn both() {
    let mut g: fn() = || {};
    let mut h: fn() = || {};
    (g, h) = (parse, parse);
    g();
    h();
}
fn set(x: &mut fn()) { *x = parse; }
pub fn lent() {
    let mut i: fn() = || {};
    set(&mut i);
    i();
}
pub fn still() {
    let k = || {};
    k();
}
