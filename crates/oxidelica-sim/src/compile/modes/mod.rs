//! The modes a model stands in: which branch each undecided `if`
//! takes, and what settles that before a solve reads the branches.

pub(super) mod settle;
pub(super) mod trail;
