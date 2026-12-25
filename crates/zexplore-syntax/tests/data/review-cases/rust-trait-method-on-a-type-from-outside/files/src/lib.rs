use ext::Thing;

pub trait Loads {
    fn load(&self) {}
}

pub struct Own;

impl Own {
    pub fn load(&self) {}
    pub fn save(&self) {}
}

pub fn run(x: Thing) {
    x.load();
    x.save();
}
