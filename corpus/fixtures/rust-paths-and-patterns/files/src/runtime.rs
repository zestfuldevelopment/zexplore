use crate::state::State;

pub struct Builder;

impl Builder {
    pub const LIMIT: u32 = 4;

    pub fn new() -> Builder {
        Builder
    }

    pub fn limit(&self) -> u32 {
        Self::LIMIT + Builder::LIMIT
    }

    pub fn first(&self) -> State {
        State::On
    }
}
