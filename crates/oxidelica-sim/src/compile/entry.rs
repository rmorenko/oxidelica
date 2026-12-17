//! The two ways into a compile, and what each asks of the stage that
//! does the work.
//!
//! Moved out of `compile.rs` unchanged.

use crate::compile::compile_at;
use crate::*;

/// Compile a parsed flat model into an executable form.
pub fn compile(model: &Model) -> Result<CompiledModel, SimError> {
    compile_at(model, None, false)
}

/// Compile with the state swap on: a variable the model prefers as a
/// state and whose derivative no equation names is made a candidate by
/// an equation `x$sw = der(x)` of its own. Asked for only as a second
/// attempt at a model whose run refused, so a model that runs as it is
/// never meets it.
pub fn compile_with_state_swap(model: &Model) -> Result<CompiledModel, SimError> {
    compile_at(model, None, true)
}
