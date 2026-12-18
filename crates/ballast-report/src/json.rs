//! JSON output: the documents themselves, pretty-printed.

use ballast_core::Result;
use ballast_core::compare::Comparison;
use ballast_core::finding::CheckResult;
use ballast_core::io::to_json_pretty;

pub(crate) fn check(result: &CheckResult) -> Result<String> {
    to_json_pretty(result)
}

pub(crate) fn comparison(comparison: &Comparison) -> Result<String> {
    to_json_pretty(comparison)
}
