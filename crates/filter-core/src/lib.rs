//! ClipboardFilter filtering engine (2.0).
//!
//! Port of the 1.x TypeScript engine (`src/filterEngine.ts`,
//! `src/filterRunner.ts`). Both give the same output for the same filters:
//! `npm run parity` compares them.

mod defaults;
mod engine;
mod literal;
mod replacement;
mod runner;
mod syntax;
pub mod worker;

pub use defaults::{DefaultFilter, default_filters, in_match_order};
pub use engine::{
    FilterDetail, FilterResult, PATTERN_LENGTH_LIMIT, REPLACEMENT_LENGTH_LIMIT, Rule, RuleError,
    RuleSet, escape_regex, validate_pattern,
};
pub use literal::required_literal;
pub use runner::{FilterError, FilterRunner};
