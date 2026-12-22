use std::panic::{AssertUnwindSafe, catch_unwind};

#[derive(Debug, thiserror::Error)]
#[error("the work stopped unexpectedly")]
pub(crate) struct StoppedUnexpectedly;

// The crash log has the panic by now. The caller fails this one unit of work and carries on.
pub(crate) fn contain_a_panic<Value>(
    unit_of_work: impl FnOnce() -> Value,
) -> Result<Value, StoppedUnexpectedly> {
    catch_unwind(AssertUnwindSafe(unit_of_work)).map_err(|_| StoppedUnexpectedly)
}
