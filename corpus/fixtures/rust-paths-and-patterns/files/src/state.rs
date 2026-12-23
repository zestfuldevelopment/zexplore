pub enum State {
    On,
    Off(u32),
    Held { by: u32 },
}

pub struct StateLog {
    pub at: u32,
}

pub struct Stamped(pub u32);

pub trait Mode {
    fn level(&self) -> u32;
}

impl Mode for StateLog {
    fn level(&self) -> u32 {
        self.at
    }
}
