//! Index reduction: pairing the equations that constrain no state with
//! a state to demote, and deciding which state that is.

pub(super) mod matching;
pub(super) mod once;
pub(super) mod ties;
pub(super) mod victim;

pub(super) mod fx;
