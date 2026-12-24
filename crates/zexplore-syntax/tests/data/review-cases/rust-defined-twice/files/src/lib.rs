#[cfg(target_os = "linux")]
fn load() {}
#[cfg(not(target_os = "linux"))]
fn load() {}
fn loads() {}
pub fn run() {
    load();
    loads();
}
#[cfg(unix)]
pub fn on_unix() {
    load();
}
pub fn first() {
    fn step() {}
    step();
}
pub fn second() {
    fn step() {}
    step();
}
pub mod store {
    pub fn open() {}
}
pub fn store() {}
pub fn both() {
    store();
    store::open();
}
pub struct Wrapper<T>(T);
impl Wrapper<u32> {
    fn show(&self) {}
    fn all(&self) {
        self.show();
    }
}
impl Wrapper<String> {
    fn show(&self) {}
}
