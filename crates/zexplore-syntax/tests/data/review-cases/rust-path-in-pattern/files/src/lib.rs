pub enum State { On, Off(u8), Held { by: u8 } }
pub enum Other { On, Off(u8) }
pub struct Point { x: u8 }
pub const LOW: u8 = 1;
pub fn f(s: State, o: Other, p: Point, n: u8) {
    match s {
        State::On => {}
        State::Off(_) => {}
        State::Held { .. } => {}
    }
    if let Other::Off(_) | Other::On = o {}
    let Point { x } = p;
    match n { LOW..=9 => {} _ => {} }
}
