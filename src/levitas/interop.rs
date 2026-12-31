use anyhow::{anyhow, bail, Result};
use levitas::{Interpreter, Number, Value};

use crate::harness::{ResultKind, Value as BenchValue};
use crate::interop::host;
use crate::interop::{
    BulkMode, BulkValue, Direction, InteropCase, InteropEngine, InteropOp,
};

use super::load_interpreter;

#[derive(Clone, Copy)]
enum LevitasMode {
    Call,
    CallIn { iterations: usize },
    Callback { iterations: usize },
    Userdata,
    BulkListIn { value: BulkValue, size: usize },
    BulkListOut,
    SerdeFromScript,
    Error { propagates: bool },
}

pub struct LevitasInterop {
    interpreter: Interpreter,
    entry: Value,
    entry_name: &'static str,
    mode: LevitasMode,
    result: ResultKind,
}

impl LevitasInterop {
    fn call(&mut self, args: &[Value]) -> Result<Value> {
        self.interpreter
            .call_function(&self.entry, args)
            .map_err(|error| {
                anyhow!(
                    "Levitas interop `{}` failed: {}: {}",
                    self.entry_name,
                    error.kind(),
                    error.message()
                )
            })
    }
}

impl InteropEngine for LevitasInterop {
    fn setup(case: &InteropCase) -> Result<Option<Self>> {
        let mode = match case.op {
            InteropOp::Call => LevitasMode::Call,
            InteropOp::CallIn { iterations } => LevitasMode::CallIn { iterations },
            InteropOp::Callback { iterations } => LevitasMode::Callback { iterations },
            InteropOp::Userdata(_) => LevitasMode::Userdata,
            InteropOp::Bulk(op) if op.mode == BulkMode::List => match op.direction {
                Direction::In => LevitasMode::BulkListIn {
                    value: op.value,
                    size: op.size,
                },
                Direction::Out => LevitasMode::BulkListOut,
            },
            InteropOp::Serde(crate::interop::SerdeOp::FromScript) => {
                LevitasMode::SerdeFromScript
            }
            InteropOp::Error(op) => LevitasMode::Error {
                propagates: matches!(op, crate::interop::ErrorOp::PropagatesToHost),
            },
            _ => return Ok(None),
        };
        let Some(script_path) = case.scripts.levitas else {
            return Ok(None);
        };

        let interpreter = load_interpreter(script_path)?;
        let entry = interpreter.get_global(case.entry).ok_or_else(|| {
            anyhow!(
                "Levitas script `{}` has no `{}` function",
                script_path,
                case.entry
            )
        })?;

        Ok(Some(Self {
            interpreter,
            entry,
            entry_name: case.entry,
            mode,
            result: case.result,
        }))
    }

    fn run(&mut self) -> Result<()> {
        match self.mode {
            LevitasMode::Call => {
                self.call(&[])?;
            }
            LevitasMode::CallIn { iterations } => {
                let mut sum = 0.0f64;
                for _ in 0..iterations {
                    let value = self.call(&[Value::float(host::UPDATE_DT)])?;
                    sum += expect_float_value(&value, self.entry_name)?;
                }
                std::hint::black_box(sum);
            }
            LevitasMode::Callback { iterations } => {
                let mut sum = 0i64;
                for index in 0..iterations {
                    let value = self.call(&[Value::int(index as i64)])?;
                    let value = expect_int_value(&value, self.entry_name)?;
                    sum = sum.wrapping_add(value);
                }
                std::hint::black_box(sum);
            }
            LevitasMode::Userdata => {
                let value = self.call(&[])?;
                let value = expect_int_value(&value, self.entry_name)?;
                std::hint::black_box(value);
            }
            LevitasMode::BulkListIn { value, size } => {
                let list = bulk_list(value, size);
                let outcome = self.call(&[list])?;
                std::hint::black_box(outcome);
            }
            LevitasMode::BulkListOut => {
                let outcome = self.call(&[])?;
                std::hint::black_box(outcome);
            }
            LevitasMode::SerdeFromScript => {
                let mut sum = 0i64;
                for _ in 0..host::SERDE_ITERATIONS {
                    let outcome = self.call(&[])?;
                    sum = sum.wrapping_add(serde_checksum(outcome)?);
                }
                std::hint::black_box(sum);
            }
            LevitasMode::Error { propagates } => {
                let result = self.call(&[]);
                if propagates {
                    if result.is_ok() {
                        bail!("expected `{}` to raise an error", self.entry_name);
                    }
                } else {
                    let value = result?;
                    let value = expect_int_value(&value, self.entry_name)?;
                    std::hint::black_box(value);
                }
            }
        }
        Ok(())
    }

    fn run_checked(&mut self) -> Result<BenchValue> {
        match self.mode {
            LevitasMode::Call => {
                let outcome = self.call(&[])?;
                match (self.result, outcome) {
                    (ResultKind::Int, Value::Number(Number::Int(value))) => {
                        Ok(BenchValue::Int(value))
                    }
                    (ResultKind::Float, Value::Number(Number::Float(value))) => {
                        Ok(BenchValue::Float(value))
                    }
                    (ResultKind::Int, _) => {
                        bail!("expected `{}` to return an int", self.entry_name)
                    }
                    (ResultKind::Float, _) => {
                        bail!("expected `{}` to return a float", self.entry_name)
                    }
                    (ResultKind::UserDataList, _) => {
                        bail!("interop cases cannot return userdata lists")
                    }
                }
            }
            LevitasMode::CallIn { iterations } => {
                let mut sum = 0.0f64;
                for _ in 0..iterations {
                    let value = self.call(&[Value::float(host::UPDATE_DT)])?;
                    sum += expect_float_value(&value, self.entry_name)?;
                }
                Ok(BenchValue::Float(sum))
            }
            LevitasMode::Callback { iterations } => {
                let mut sum = 0i64;
                for index in 0..iterations {
                    let value = self.call(&[Value::int(index as i64)])?;
                    let value = expect_int_value(&value, self.entry_name)?;
                    sum = sum.wrapping_add(value);
                }
                Ok(BenchValue::Int(sum))
            }
            LevitasMode::Userdata => {
                let value = self.call(&[])?;
                Ok(BenchValue::Int(expect_int_value(&value, self.entry_name)?))
            }
            LevitasMode::BulkListIn { value, size } => {
                let list = bulk_list(value, size);
                let outcome = self.call(&[list])?;
                numeric_result(&outcome, self.entry_name)
            }
            LevitasMode::BulkListOut => {
                let outcome = self.call(&[])?;
                numeric_result(&outcome, self.entry_name)
            }
            LevitasMode::SerdeFromScript => {
                let mut sum = 0i64;
                for _ in 0..host::SERDE_ITERATIONS {
                    let outcome = self.call(&[])?;
                    sum = sum.wrapping_add(serde_checksum(outcome)?);
                }
                Ok(BenchValue::Int(sum))
            }
            LevitasMode::Error { propagates } => {
                let result = self.call(&[]);
                if propagates {
                    match result {
                        Err(_) => Ok(BenchValue::Int(1)),
                        Ok(_) => bail!("expected `{}` to raise an error", self.entry_name),
                    }
                } else {
                    let value = result?;
                    Ok(BenchValue::Int(expect_int_value(&value, self.entry_name)?))
                }
            }
        }
    }
}

fn expect_int_value(value: &Value, entry: &str) -> Result<i64> {
    match value {
        Value::Number(Number::Int(value)) => Ok(*value),
        _ => bail!("expected `{entry}` to return an int"),
    }
}

fn expect_float_value(value: &Value, entry: &str) -> Result<f64> {
    match value {
        Value::Number(Number::Float(value)) => Ok(*value),
        _ => bail!("expected `{entry}` to return a float"),
    }
}

fn numeric_result(value: &Value, entry: &str) -> Result<BenchValue> {
    match value {
        Value::Number(Number::Int(value)) => Ok(BenchValue::Int(*value)),
        Value::Number(Number::Float(value)) => Ok(BenchValue::Float(*value)),
        _ => bail!("expected `{entry}` to return a number"),
    }
}

fn bulk_list(value: BulkValue, size: usize) -> Value {
    match value {
        BulkValue::F64 => Value::list(
            host::bulk_f64_values(size)
                .into_iter()
                .map(Value::float)
                .collect(),
        ),
        BulkValue::U8 => Value::list(
            host::bulk_u8_values(size)
                .into_iter()
                .map(|value| Value::int(i64::from(value)))
                .collect(),
        ),
    }
}

fn serde_checksum(value: Value) -> Result<i64> {
    let Value::Record(nested) = value else {
        bail!("expected a nested record result");
    };
    let id = nested
        .typ
        .field_position("id")
        .and_then(|index| nested.fields.get(index))
        .and_then(|field| field.as_i64().ok())
        .unwrap_or_default();
    let name_len = nested
        .typ
        .field_position("name")
        .and_then(|index| nested.fields.get(index))
        .and_then(|field| field.as_str().ok())
        .map(|name| name.chars().count() as i64)
        .unwrap_or_default();
    let mut value_sum = 0.0f64;
    if let Some(index) = nested.typ.field_position("values") {
        if let Some(Value::List(values)) = nested.fields.get(index) {
            for value in values.iter() {
                if let Ok(value) = value.as_f64() {
                    value_sum += value;
                }
            }
        }
    }
    let child_id = nested
        .typ
        .field_position("child")
        .and_then(|index| nested.fields.get(index))
        .and_then(|field| match field {
            Value::Record(child) => Some(child),
            _ => None,
        })
        .and_then(|child| {
            child
                .typ
                .field_position("id")
                .and_then(|index| child.fields.get(index))
                .and_then(|field| field.as_i64().ok())
        })
        .unwrap_or_default();
    Ok(id + name_len + value_sum as i64 + child_id)
}