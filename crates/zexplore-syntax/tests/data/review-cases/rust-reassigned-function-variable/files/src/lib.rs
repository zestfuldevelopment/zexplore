pub fn first(x: u8) -> u8 { x }
pub fn second(x: u8) -> u8 { x }
pub static mut PICK: fn(u8) -> u8 = first;
pub static PICK_ONCE: fn(u8) -> u8 = first;
pub fn swap() { unsafe { PICK = second } }
pub fn one() -> u8 { unsafe { PICK(1) } }
pub fn two() -> u8 { PICK_ONCE(1) }
pub fn three() -> u8 { let mut pick = first; pick = second; pick(1) }
