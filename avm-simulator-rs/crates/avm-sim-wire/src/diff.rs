//! Field-by-field comparison of values through their msgpack form.

use crate::codec::Encode;
use crate::msgpack::Value;

fn describe(value: &Value) -> String {
    match value {
        Value::Binary(bytes) if bytes.len() == 32 => {
            let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            format!("0x{hex}")
        }
        Value::UInt(v) => v.to_string(),
        Value::String(s) => format!("{s:?}"),
        other => other.to_string(),
    }
}

fn walk(
    path: &mut Vec<String>,
    expected: &Value,
    actual: &Value,
    out: &mut Vec<String>,
    max: usize,
) {
    if out.len() >= max || expected == actual {
        return;
    }
    match (expected, actual) {
        (Value::Map(e), Value::Map(a)) => {
            for (key, ev) in e {
                let av = a.iter().find(|(k, _)| k == key).map(|(_, v)| v).unwrap_or(&Value::Nil);
                path.push(key.as_str().map_or_else(|| key.to_string(), str::to_string));
                walk(path, ev, av, out, max);
                path.pop();
            }
        }
        (Value::Array(e), Value::Array(a)) if e.len() == a.len() => {
            for (i, (ev, av)) in e.iter().zip(a).enumerate() {
                path.push(format!("[{i}]"));
                walk(path, ev, av, out, max);
                path.pop();
            }
        }
        (Value::Array(e), Value::Array(a)) => {
            out.push(format!(
                "{}: expected {} elements, found {}",
                path.join("."),
                e.len(),
                a.len()
            ));
        }
        _ => out.push(format!(
            "{}: expected {}, found {}",
            path.join("."),
            describe(expected),
            describe(actual)
        )),
    }
}

/// The paths at which `actual` differs from `expected`, with both values; at most `max`.
pub fn diff<T: Encode>(expected: &T, actual: &T, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    walk(&mut Vec::new(), &expected.encode(), &actual.encode(), &mut out, max);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use avm_sim_core::Fr;
    use avm_sim_core::types::{Gas, GasUsed};

    #[test]
    fn reports_the_differing_paths() {
        let a = GasUsed { total_gas: Gas { l2_gas: 1, da_gas: 2 }, ..Default::default() };
        let mut b = a;
        b.total_gas.da_gas = 3;
        b.billed_gas.l2_gas = 9;
        assert_eq!(
            diff(&a, &b, 10),
            vec!["totalGas.daGas: expected 2, found 3", "billedGas.l2Gas: expected 0, found 9"]
        );
        assert_eq!(diff(&a, &a, 10), Vec::<String>::new());
        assert_eq!(diff(&a, &b, 1).len(), 1);
        assert!(diff(&vec![Fr::ONE], &vec![Fr::ZERO], 1)[0].starts_with("[0]: expected 0x00"));
    }
}
