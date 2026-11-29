//! Operator cost conformance (#1524): the work an operator does on a large
//! operand is charged against `--max-steps`, whether the call succeeds or
//! fails, and a call a limit stops leaves its operands. The harness is in
//! `tests/cost_harness/mod.rs`, which says how it measures; the memory cap
//! is checked by `tests/operator_cost_memory.rs`. How to read and extend
//! `tests/data/operator_cost_classes.txt`: `docs/dev/OPERATOR_COSTS.md`.

mod common;
mod cost_harness;

macro_rules! shards {
    ($($name:ident = $n:expr),*) => {
        $(#[test] fn $name() { cost_harness::run_shard($n); })*
    };
}
shards!(
    shard_0 = 0,
    shard_1 = 1,
    shard_2 = 2,
    shard_3 = 3,
    shard_4 = 4,
    shard_5 = 5,
    shard_6 = 6,
    shard_7 = 7
);

/// Every operator has a row, and every row an operator.
#[test]
fn every_operator_is_classified() {
    cost_harness::every_operator_is_classified();
}
