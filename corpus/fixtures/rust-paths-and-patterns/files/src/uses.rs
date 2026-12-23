use crate::runtime;
use crate::state::{Mode, Stamped, State, StateLog};

pub fn code(state: &State) -> u32 {
    match state {
        State::On => 1,
        State::Off(count) => *count,
        State::Held { by } => *by,
    }
}

pub fn first(log: &StateLog) -> u32 {
    let StateLog { at } = log;
    *at
}

pub fn unwrap_stamp(stamp: Stamped) -> u32 {
    let Stamped(value) = stamp;
    value
}

pub fn build() -> runtime::Builder {
    runtime::Builder::new()
}

pub fn empty() -> Vec<State> {
    Vec::<State>::new()
}

pub fn level<T: Mode>(item: &T) -> u32 {
    item.level()
}

pub fn level_where<T>(item: &T) -> u32
where
    T: Mode,
{
    level(item)
}

pub fn run(reader: fn(&State) -> u32, state: &State) -> u32 {
    reader(state)
}

pub fn run_code(state: &State) -> u32 {
    run(code, state)
}
