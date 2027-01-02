//! ClipboardFilter filtering engine.
//!
//! It gives the same output as the JavaScript engine of the 1.x versions for
//! the same filters: `tests/reference.rs` checks it.

mod defaults;
mod engine;
mod literal;
mod presets;
mod replacement;
mod runner;
mod syntax;
pub mod worker;

pub use defaults::{DefaultFilter, default_filters, in_match_order};
pub use engine::{
    FilterDetail, FilterResult, PATTERN_LENGTH_LIMIT, REPLACEMENT_LENGTH_LIMIT, Rule, RuleError,
    RuleSet, escape_regex, explain_invalid_regex, validate_pattern,
};
pub use literal::required_literal;
pub use presets::{OwnFilter, Preset, PresetFilter, countries, jobs};
pub use runner::{FilterError, FilterRunner};
