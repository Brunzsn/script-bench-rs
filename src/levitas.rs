use std::cell::RefCell;
use std::rc::Rc;

use anyhow::{anyhow, bail, Result};
use levitas::{
    Arity, HostContext, HostDescriptor, HostError, HostType, Interpreter, NativeModule,
    NativeResult, Number, Value,
};

use crate::harness::{read_script, Case, Engine, ResultKind, Value as BenchValue};
use crate::rng;

mod interop;
pub use interop::LevitasInterop;

struct Doc(i64);

struct RustData(String);

thread_local! {
    static DOC_DESCRIPTOR: RefCell<Option<Rc<HostDescriptor>>> = const { RefCell::new(None) };
    static RUST_DATA_DESCRIPTOR: RefCell<Option<Rc<HostDescriptor>>> = const { RefCell::new(None) };
}

fn doc_descriptor() -> Rc<HostDescriptor> {
    DOC_DESCRIPTOR.with(|slot| {
        let mut slot = slot.borrow_mut();
        slot.get_or_insert_with(|| {
            HostType::<Doc>::new("Doc")
                .module_name("bench.data")
                .display(|doc| format!("<Doc {}>", doc.0))
                .read_only_method("get", Arity::exact(0), |_ctx, doc, _args| {
                    Ok(Value::int(doc.0))
                })
                .property("value", |_ctx, doc| Ok(Value::int(doc.0)))
                .build()
                .expect("Doc host descriptor must be valid")
        })
        .clone()
    })
}

fn rust_data_descriptor() -> Rc<HostDescriptor> {
    RUST_DATA_DESCRIPTOR.with(|slot| {
        let mut slot = slot.borrow_mut();
        slot.get_or_insert_with(|| {
            HostType::<RustData>::new("RustData")
                .module_name("bench.data")
                .display(|data| data.0.clone())
                .build()
                .expect("RustData host descriptor must be valid")
        })
        .clone()
    })
}

fn rust_data_of(value: &Value) -> Result<&RustData, HostError> {
    let Value::Host(handle) = value else {
        return Err(HostError::type_error(format!(
            "expected RustData, got {}",
            value.type_name()
        )));
    };
    handle
        .downcast_ref::<RustData>()
        .ok_or_else(|| HostError::type_error("expected RustData host value"))
}

fn host_rand(_ctx: &mut dyn HostContext, args: &[Value]) -> NativeResult {
    let bound = args[0].as_i64()?;
    if bound <= 0 || bound > i64::from(u32::MAX) {
        return Err(HostError::value(format!("rand bound out of range: {bound}")));
    }
    Ok(Value::int(i64::from(rng::rand_below(bound as u32))))
}

fn host_rust_data_new(_ctx: &mut dyn HostContext, args: &[Value]) -> NativeResult {
    let key = args[0].as_str()?;
    rust_data_descriptor().wrap(RustData(key.to_string()))
}

fn host_rust_data_lt(_ctx: &mut dyn HostContext, args: &[Value]) -> NativeResult {
    let left = rust_data_of(&args[0])?;
    let right = rust_data_of(&args[1])?;
    Ok(Value::Bool(left.0.as_str() < right.0.as_str()))
}

fn host_interop_ping(_ctx: &mut dyn HostContext, _args: &[Value]) -> NativeResult {
    Ok(Value::int(crate::interop::host::ping()))
}

fn host_interop_id_i64(_ctx: &mut dyn HostContext, args: &[Value]) -> NativeResult {
    let value = args[0].as_i64()?;
    Ok(Value::int(crate::interop::host::id_i64(value)))
}

fn host_interop_sum_i64_3(_ctx: &mut dyn HostContext, args: &[Value]) -> NativeResult {
    Ok(Value::int(crate::interop::host::sum_i64_3(
        args[0].as_i64()?,
        args[1].as_i64()?,
        args[2].as_i64()?,
    )))
}

fn host_interop_sum_i64_5(_ctx: &mut dyn HostContext, args: &[Value]) -> NativeResult {
    Ok(Value::int(crate::interop::host::sum_i64_5(
        args[0].as_i64()?,
        args[1].as_i64()?,
        args[2].as_i64()?,
        args[3].as_i64()?,
        args[4].as_i64()?,
    )))
}

fn host_interop_id_f64(_ctx: &mut dyn HostContext, args: &[Value]) -> NativeResult {
    let value = args[0].as_f64()?;
    Ok(Value::float(crate::interop::host::id_f64(value)))
}

fn host_interop_strlen(_ctx: &mut dyn HostContext, args: &[Value]) -> NativeResult {
    let value = args[0].as_str()?;
    Ok(Value::int(crate::interop::host::strlen(value)))
}

fn host_interop_string_out(_ctx: &mut dyn HostContext, _args: &[Value]) -> NativeResult {
    Ok(Value::str_owned(crate::interop::host::string_out()))
}

fn host_interop_callback(_ctx: &mut dyn HostContext, args: &[Value]) -> NativeResult {
    let value = args[0].as_i64()?;
    Ok(Value::int(crate::interop::host::callback_value(value)))
}

fn host_interop_sum_f64_list(_ctx: &mut dyn HostContext, args: &[Value]) -> NativeResult {
    let mut sum = 0.0f64;
    for value in args[0].as_list_slice()? {
        sum += value.as_f64()?;
    }
    Ok(Value::float(sum))
}

fn host_interop_sum_int_list(_ctx: &mut dyn HostContext, args: &[Value]) -> NativeResult {
    let mut sum = 0i64;
    for value in args[0].as_list_slice()? {
        sum += value.as_i64()?;
    }
    Ok(Value::int(sum))
}

fn host_interop_new_doc(_ctx: &mut dyn HostContext, args: &[Value]) -> NativeResult {
    let value = args[0].as_i64()?;
    doc_descriptor().wrap(Doc(value))
}

fn host_interop_fail(_ctx: &mut dyn HostContext, _args: &[Value]) -> NativeResult {
    Err(HostError::host(crate::interop::host::HOST_ERROR))
}

fn bench_data_module() -> NativeModule {
    NativeModule::new("bench.data")
        .function("rand", Arity::exact(1), host_rand)
        .function("rust_data_new", Arity::exact(1), host_rust_data_new)
        .function("rust_data_lt", Arity::exact(2), host_rust_data_lt)
        .function("interop_ping", Arity::exact(0), host_interop_ping)
        .function("interop_id_i64", Arity::exact(1), host_interop_id_i64)
        .function("interop_sum_i64_3", Arity::exact(3), host_interop_sum_i64_3)
        .function("interop_sum_i64_5", Arity::exact(5), host_interop_sum_i64_5)
        .function("interop_id_f64", Arity::exact(1), host_interop_id_f64)
        .function("interop_strlen", Arity::exact(1), host_interop_strlen)
        .function("interop_string_out", Arity::exact(0), host_interop_string_out)
        .function("interop_callback", Arity::exact(1), host_interop_callback)
        .function(
            "interop_sum_f64_list",
            Arity::exact(1),
            host_interop_sum_f64_list,
        )
        .function(
            "interop_sum_int_list",
            Arity::exact(1),
            host_interop_sum_int_list,
        )
        .function("interop_new_doc", Arity::exact(1), host_interop_new_doc)
        .function("interop_fail", Arity::exact(0), host_interop_fail)
        .host_type(doc_descriptor())
        .host_type(rust_data_descriptor())
}

pub(super) fn load_interpreter(path: &str) -> Result<Interpreter> {
    let source = read_script(path)?;
    let mut interpreter = Interpreter::builder()
        .native_module(bench_data_module())
        .build()
        .map_err(|error| anyhow!("Levitas build failed: {error}"))?;
    interpreter
        .run_source_named(path, &source)
        .map_err(|error| anyhow!("Levitas load failed:\n{}", error.render()))?;
    Ok(interpreter)
}

pub struct LevitasEngine {
    interpreter: Interpreter,
    function: Value,
    result: ResultKind,
}

impl Engine for LevitasEngine {
    fn setup(case: &Case) -> Result<Option<Self>> {
        let Some(script_path) = case.scripts.levitas else {
            return Ok(None);
        };
        let interpreter = load_interpreter(script_path)?;
        let function = interpreter
            .get_global("run")
            .ok_or_else(|| anyhow!("Levitas script `{script_path}` has no `run` function"))?;
        Ok(Some(Self {
            interpreter,
            function,
            result: case.result,
        }))
    }

    fn run(&mut self) -> Result<()> {
        self.interpreter
            .call_function(&self.function, &[])
            .map_err(|error| {
                anyhow!(
                    "Levitas run failed: {}: {}",
                    error.kind(),
                    error.message()
                )
            })?;
        Ok(())
    }

    fn run_checked(&mut self) -> Result<BenchValue> {
        let outcome = self
            .interpreter
            .call_function(&self.function, &[])
            .map_err(|error| {
                anyhow!(
                    "Levitas run failed: {}: {}",
                    error.kind(),
                    error.message()
                )
            })?;

        match (self.result, outcome) {
            (ResultKind::UserDataList, Value::List(items)) => {
                let mut values = Vec::with_capacity(items.len());
                for item in items.iter() {
                    let Value::Host(handle) = item else {
                        bail!("expected a RustData handle");
                    };
                    let data = handle
                        .downcast_ref::<RustData>()
                        .ok_or_else(|| anyhow!("expected a RustData handle"))?;
                    values.push(BenchValue::Object(data.0.clone()));
                }
                Ok(BenchValue::List(values))
            }
            (ResultKind::Int, Value::Number(Number::Int(value))) => {
                Ok(BenchValue::Int(value))
            }
            (ResultKind::Float, Value::Number(Number::Float(value))) => {
                Ok(BenchValue::Float(value))
            }
            (ResultKind::UserDataList, _) => {
                bail!("expected `run` to return a list of RustData handles")
            }
            (ResultKind::Int, _) => bail!("expected `run` to return an int"),
            (ResultKind::Float, _) => bail!("expected `run` to return a float"),
        }
    }
}