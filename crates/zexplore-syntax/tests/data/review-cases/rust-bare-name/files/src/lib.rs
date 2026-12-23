fn load() {}
struct A;
impl A {
    fn load(&self) {}
    fn run(&self) { load(); }
}
trait T {
    fn load(&self) {}
    fn go(&self) { load(); }
}
