//! Versioned `schema` identifiers for machine-readable (`--json`) output.
//!
//! Every JSON document a subcommand prints (for line-oriented output such as
//! `list --json`, every line; for `replay --json`, every array element)
//! carries a top-level `"schema": "bop.<command>.v<N>"`. Adding fields keeps
//! the version; renaming or removing a field, or changing its type, bumps it.

use anyhow::bail;
use serde::Serialize;
use serde_json::Value;

pub const LIST: &str = "bop.list.v1";
pub const REPLAY: &str = "bop.replay.v1";
pub const EVENTS: &str = "bop.events.v1";
pub const PROVIDERS: &str = "bop.providers.v1";
pub const STATS: &str = "bop.stats.v1";
pub const COSTS: &str = "bop.costs.v1";
pub const BENCHMARK: &str = "bop.benchmark.v1";
pub const DECISION_BENCHMARK: &str = "bop.decision_benchmark.v1";
pub const POLICY_CHECK: &str = "bop.policy.check.v1";

/// Serialize `value` and label it with `schema`. Objects get a top-level
/// `schema` key; arrays have each object element labelled.
pub fn tag<T: Serialize + ?Sized>(schema: &str, value: &T) -> anyhow::Result<Value> {
    let mut v = serde_json::to_value(value)?;
    match &mut v {
        Value::Object(map) => {
            map.insert("schema".into(), schema.into());
        }
        Value::Array(items) => {
            for item in items {
                match item {
                    Value::Object(map) => {
                        map.insert("schema".into(), schema.into());
                    }
                    _ => bail!("cannot label a non-object array element with {schema}"),
                }
            }
        }
        _ => bail!("cannot label a non-object JSON value with {schema}"),
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn labels_objects_and_array_elements() {
        let o = tag(LIST, &json!({"a": 1})).unwrap();
        assert_eq!(o["schema"], LIST);
        let a = tag(REPLAY, &json!([{"a": 1}, {"b": 2}])).unwrap();
        assert!(a.as_array().unwrap().iter().all(|e| e["schema"] == REPLAY));
        assert!(tag(LIST, &json!(3)).is_err());
    }
}
