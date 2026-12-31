pub mod bench;
pub mod checklist;
pub mod commands;
pub mod engine;
pub mod expr;
pub mod kb;
pub mod parse;
pub mod paths;
pub mod report;
pub mod rules;
pub mod selfcheck;
pub mod suite;
pub mod synth;
pub mod util;

pub const VERSION: &str = "0.1.1";
pub const DISCLAIMER: &str = "辅助验算工具，不替代正式设计文件与施工图审查";

pub use util::{Res, SdcError, EXIT_BAD_INPUT, EXIT_DEGRADED, EXIT_OK};
