//! SemVer precedence only; caller supplies original Python normalization.
use semver::Version;
use serde::Deserialize;
use serde_json::{Value, json};
use std::cmp::Ordering;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    candidate: String,
    existing: String,
}
pub fn compare(input: Input) -> Value {
    let Ok(candidate) = Version::parse(&input.candidate) else {
        return json!({"kind":"invalid","operand":"candidate"});
    };
    let Ok(existing) = Version::parse(&input.existing) else {
        return json!({"kind":"invalid","operand":"existing"});
    };
    // SemVer build metadata is intentionally ignored for precedence.
    let order = match candidate.cmp_precedence(&existing) {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    };
    json!({"kind":"ok","order":order})
}
#[cfg(test)]
mod tests {
    use super::*;
    fn plan(candidate: &str, existing: &str) -> Value {
        compare(Input {
            candidate: candidate.into(),
            existing: existing.into(),
        })
    }
    #[test]
    fn exact_precedence_and_invalid_order() {
        assert_eq!(
            plan("1.0.0+abc", "1.0.0+xyz"),
            json!({"kind":"ok","order":0})
        );
        assert_eq!(
            plan("1.0.0-alpha.2", "1.0.0-alpha.10"),
            json!({"kind":"ok","order":-1})
        );
        assert_eq!(
            plan("1.0.0-99999999999999999999999999999999999999", "1.0.0-10"),
            json!({"kind":"ok","order":1})
        );
        assert_eq!(plan("1.0.0", "1.0.0-rc.1"), json!({"kind":"ok","order":1}));
        assert_eq!(
            plan("01.0.0", "bad"),
            json!({"kind":"invalid","operand":"candidate"})
        );
        assert_eq!(
            plan("1.0.0", "bad"),
            json!({"kind":"invalid","operand":"existing"})
        );
        assert_eq!(
            plan("18446744073709551616.0.0", "1.0.0"),
            json!({"kind":"invalid","operand":"candidate"})
        );
    }
}
