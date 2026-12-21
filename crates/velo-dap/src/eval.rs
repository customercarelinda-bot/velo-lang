//! Read-only Velo expressions for conditions and watches. Use the language
//! parser for precedence and literals. Never execute calls in the debuggee.
use crate::inspect::Var;
use serde_json::{Value, json};
use std::cmp::Ordering;
use velo_ast::{BinaryOp as B, Expr, ExprKind as E, Literal as L, UnaryOp as U};

pub fn parse(s: &str) -> Result<Expr, String> {
    if s.len() > 4096 {
        return Err("Debugger expression too long".into());
    }
    let expr = velo_parser::parse_expression(s.trim()).map_err(|d| d[0].message.to_string())?;
    fn allowed(e: &Expr) -> bool {
        match &e.kind {
            E::Literal(L::Integer(_) | L::Float(_) | L::Bool(_) | L::String(_) | L::Char(_))
            | E::Name(_) => true,
            E::Group(v)
            | E::Unary {
                op: U::Minus | U::Plus | U::Not,
                operand: v,
            }
            | E::Member { object: v, .. } => allowed(v),
            E::Binary { left, right, .. }
            | E::Index {
                object: left,
                index: right,
            } => allowed(left) && allowed(right),
            E::Call {
                callee,
                args,
                type_args,
            } if args.is_empty() && type_args.is_empty() => {
                matches!(&callee.kind, E::Member { object, field } if field.text == "len" && allowed(object))
            }
            _ => false,
        }
    }
    if !allowed(&expr) {
        return Err("Only read-only expressions and .len() are supported".into());
    }
    Ok(expr)
}

pub enum Operand<'a> {
    Ref(&'a Var),
    Int(i128),
    Float(f64),
    Bool(bool),
    Text(String),
}

use Operand::*;
impl Operand<'_> {
    pub fn result(&self) -> Value {
        let (value, ty, reference) = match self {
            Ref(v) => (v.value.clone(), v.ty.as_str(), v.reference),
            Int(i) => (i.to_string(), "i64", 0),
            Float(x) => (x.to_string(), "f64", 0),
            Bool(b) => (b.to_string(), "bool", 0),
            Text(s) => (json!(s).to_string(), "str", 0),
        };
        json!({"result":value,"type":ty,"variablesReference":reference})
    }
    fn scalar(self) -> Result<Self, String> {
        let Ref(v) = self else { return Ok(self) };
        let error = || format!("Cannot use {} as a scalar", v.name);
        Ok(match v.ty.as_str() {
            "Int" | "i64" | "UInt" | "u64" | "usize" | "i32" | "u32" => {
                Int(v.value.parse().map_err(|_| error())?)
            }
            "Float" | "f64" | "f32" => Float(v.value.parse().map_err(|_| error())?),
            "Bool" | "bool" => Bool(v.value.parse().map_err(|_| error())?),
            "String" | "str" => {
                Text(serde_json::from_str(&v.value).unwrap_or_else(|_| v.value.clone()))
            }
            "Char" | "char" => Text(v.value.trim_matches('\'').to_owned()),
            _ => return Err(error()),
        })
    }
    pub fn condition(self) -> Result<bool, String> {
        match self.scalar()? {
            Bool(b) => Ok(b),
            _ => Err("Breakpoint condition must evaluate to Bool".into()),
        }
    }
}

pub fn evaluate<'a>(expr: &Expr, vars: &'a [Var]) -> Result<Operand<'a>, String> {
    let eval = |e: &Expr| evaluate(e, vars);
    Ok(match &expr.kind {
        E::Literal(L::Integer(n)) => {
            let n = n.replace('_', "");
            let (base, s) = match n.get(..2) {
                Some("0b") => (2, &n[2..]),
                Some("0x") => (16, &n[2..]),
                Some("0o") => (8, &n[2..]),
                _ => (10, n.as_str()),
            };
            Int(i128::from_str_radix(s, base).map_err(|e| e.to_string())?)
        }
        E::Literal(L::Float(x)) => Float(
            x.replace('_', "")
                .parse()
                .map_err(|_| "Invalid floating point literal")?,
        ),
        E::Literal(L::Bool(b)) => Bool(*b),
        E::Literal(L::String(s)) => Text(s.clone()),
        E::Literal(L::Char(c)) => Text(c.to_string()),
        E::Group(e) => eval(e)?,
        E::Name(n) => Ref(vars
            .iter()
            .rev()
            .find(|v| v.name == n.text)
            .ok_or_else(|| format!("{} is not in scope", n.text))?),
        E::Member { object, field } => {
            let Ref(o) = eval(object)? else {
                return Err("Expected a record".into());
            };
            Ref(o
                .children
                .iter()
                .find(|v| v.name == field.text)
                .ok_or_else(|| format!("Unknown field {}", field.text))?)
        }
        E::Index { object, index } => {
            let Ref(o) = eval(object)? else {
                return Err("Expected a collection".into());
            };
            let key = match eval(index)?.scalar()? {
                Int(n) => n.to_string(),
                Text(s) => json!(s).to_string(),
                Bool(b) => b.to_string(),
                _ => return Err("Invalid index".into()),
            };
            let bracket = format!("[{key}]");
            Ref(o
                .children
                .iter()
                .find(|v| v.name == bracket || v.name == key)
                .ok_or_else(|| format!("{bracket} unavailable in snapshot"))?)
        }
        E::Call { callee, .. } => {
            let E::Member { object, .. } = &callee.kind else {
                return Err("Expected .len()".into());
            };
            let n = match eval(object)? {
                Ref(v) => v.len.ok_or("Length not available")?,
                Text(s) => s.chars().count(),
                _ => return Err("Expected a collection".into()),
            };
            Int(n as i128)
        }
        E::Unary { op, operand } => match (op, eval(operand)?.scalar()?) {
            (U::Plus, v @ (Int(_) | Float(_))) => v,
            (U::Minus, Int(i)) => Int(i.checked_neg().ok_or("Overflow")?),
            (U::Minus, Float(x)) => Float(-x),
            (U::Not, Bool(b)) => Bool(!b),
            _ => return Err("Invalid unary operator".into()),
        },
        E::Binary { op, left, right } => match op {
            B::And => Bool(eval(left)?.condition()? && eval(right)?.condition()?),
            B::Or => Bool(eval(left)?.condition()? || eval(right)?.condition()?),
            _ => binary(*op, eval(left)?.scalar()?, eval(right)?.scalar()?)?,
        },
        _ => return Err("Unsupported expression".into()),
    })
}

fn binary<'a>(op: B, a: Operand<'a>, b: Operand<'a>) -> Result<Operand<'a>, String> {
    let order = match (a, b) {
        (Int(a), Int(b)) => {
            let n = match op {
                B::Add => a.checked_add(b),
                B::Sub => a.checked_sub(b),
                B::Mul => a.checked_mul(b),
                B::Div => a.checked_div(b),
                B::Rem => a.checked_rem(b),
                _ => return compare(op, Some(a.cmp(&b))),
            };
            return Ok(Int(n.ok_or("Arithmetic overflow or division by zero")?));
        }
        (Float(a), Int(b)) => return binary(op, Float(a), Float(b as f64)),
        (Int(a), Float(b)) => return binary(op, Float(a as f64), Float(b)),
        (Float(a), Float(b)) => {
            let x = match op {
                B::Add => a + b,
                B::Sub => a - b,
                B::Mul => a * b,
                B::Div => a / b,
                B::Rem => a % b,
                _ => return compare(op, a.partial_cmp(&b)),
            };
            return Ok(Float(x));
        }
        (Bool(a), Bool(b)) => a.cmp(&b),
        (Text(a), Text(b)) => a.cmp(&b),
        _ => return Err("Incompatible types".into()),
    };
    compare(op, Some(order))
}

fn compare<'a>(op: B, order: Option<Ordering>) -> Result<Operand<'a>, String> {
    Ok(Bool(match op {
        B::Eq | B::Is => order == Some(Ordering::Equal),
        B::Ne => order != Some(Ordering::Equal),
        B::Lt => order == Some(Ordering::Less),
        B::Gt => order == Some(Ordering::Greater),
        B::Le => order.is_some_and(Ordering::is_le),
        B::Ge => order.is_some_and(Ordering::is_ge),
        _ => return Err("Invalid operator".into()),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn conditions_preserve_integer_precision_and_short_circuit() {
        let vars: Vec<Var> = serde_json::from_value(json!([
            {"name":"n","type":"i64","value":"9007199254740993"},
            {"name":"label","type":"str","value":"\"你好\""}
        ]))
        .unwrap();
        for src in [
            "n != 9007199254740992",
            "\"中文\".len() == 2",
            "n % 2 == 1 and label == \"你好\"",
            "true or 1 / 0 == 1",
            "not (2 * 3.5 > 7.0)",
        ] {
            assert!(
                evaluate(&parse(src).unwrap(), &vars)
                    .unwrap()
                    .condition()
                    .unwrap(),
                "{src}"
            );
        }
        assert!(parse("f(1)").is_err());
        assert!(evaluate(&parse("1 % 0").unwrap(), &vars).is_err());
    }
}
