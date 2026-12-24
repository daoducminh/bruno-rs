//! `assert { … }` blocks.

use std::path::Path;

use bruno_lang::js;
use serde_json::{json, Value};

use crate::cookies::SharedJar;
use crate::interpolate::{interpolate, Vars};
use crate::script::{Checker, Evaluator, Tagged};
use crate::watch::Watch;

const OPERATORS: [&str; 27] = [
    "eq",
    "neq",
    "gt",
    "gte",
    "lt",
    "lte",
    "in",
    "notIn",
    "contains",
    "notContains",
    "length",
    "matches",
    "notMatches",
    "startsWith",
    "endsWith",
    "between",
    "isEmpty",
    "isNotEmpty",
    "isNull",
    "isUndefined",
    "isDefined",
    "isTruthy",
    "isFalsy",
    "isJson",
    "isNumber",
    "isString",
    "isBoolean",
];

/// Splits `eq 200` into its operator and operand.
pub fn parse_operator(text: &str) -> (&str, &str) {
    let trimmed = js::trim(text);
    let (first, rest) = trimmed.split_once(' ').unwrap_or((trimmed, ""));
    if !OPERATORS.contains(&first) && first != "isArray" {
        ("eq", text)
    } else if first.starts_with("is") {
        (first, "")
    } else {
        (first, rest)
    }
}

/// `names` are the variables that expressions can use directly.
pub fn run(
    rows: &[Value],
    state: &mut Value,
    names: Vars,
    vars: &Vars,
    cwd: &Path,
    cookies: &SharedJar,
    watch: &Watch,
) -> Result<Vec<Value>, String> {
    let rows: Vec<&Value> = rows.iter().filter(|r| r.get("enabled").is_some_and(js::truthy)).collect();
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    state["names"] = names.into();
    let evaluator = Evaluator::new(cwd, cookies.clone(), watch.clone())?;
    let checker = Checker::new(cwd, cookies, watch)?;
    let mut out = Vec::new();
    for row in rows {
        let left = js::get_str(row, "name").unwrap_or_default();
        let right = js::get_str(row, "value").unwrap_or_default();
        let (operator, operand) = parse_operator(right);
        let fill = |s: &str| interpolate(s, vars, false);
        let literal = |s: &str| evaluator.literal(&fill(js::trim(s)), state);
        let expected = match operator {
            o if o.starts_with("is") => vec![Tagged::undefined()],
            "in" | "notIn" => {
                let inner = operand.strip_prefix('[').and_then(|o| o.strip_suffix(']')).unwrap_or(operand);
                inner.split(',').map(literal).collect::<Result<_, _>>()?
            }
            "between" => {
                let mut ends = operand.split(',').map(literal).collect::<Result<Vec<_>, _>>()?;
                ends.resize(2, Tagged::undefined());
                ends
            }
            "matches" | "notMatches" => {
                let inner = operand.strip_prefix('/').and_then(|o| o.strip_suffix('/')).unwrap_or(operand);
                vec![Tagged::json(fill(inner))]
            }
            _ => vec![evaluator.literal(&fill(operand), state)?],
        };
        let actual = evaluator.expression(left, state)?;
        let mut result = json!({
            "uid": crate::mock::nanoid(21), "lhsExpr": left, "rhsExpr": right,
            "rhsOperand": operand, "operator": operator, "status": "pass",
        });
        if let Some(message) = checker.check(operator, &actual, &expected)? {
            result["status"] = "fail".into();
            result["error"] = message.into();
        }
        out.push(result);
    }
    Ok(out)
}
