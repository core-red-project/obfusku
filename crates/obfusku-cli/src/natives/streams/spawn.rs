//! Running another program to its end (`ADR-043`).

use super::super::Natives;
use super::super::marshal::{array_of, bytes_arg, bytes_type, failure, func, invalid, str_arg};
use super::super::registry::Registry;
use obfusku_core::tuple::tuple_tag;
use obfusku_runtime::Value;
use obfusku_runtime::eval::Raised;
use obfusku_typecheck::Type;
use std::io::{self, Write};
use std::process::{Command, Output, Stdio};
use std::rc::Rc;
use std::sync::Arc;

/// Feeds `input` from a second thread, so a program that answers before it has
/// read everything cannot stall both sides.
fn finish(program: &str, args: &[String], input: &[u8]) -> io::Result<Output> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let pipe = child.stdin.take();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            // A program may end without reading its input.
            if let Some(mut pipe) = pipe {
                let _ = pipe.write_all(input);
            }
        });
        child.wait_with_output()
    })
}

/// Runs a program, if `allowed` permits it.
fn run(allowed: Option<&[String]>, a: &[Value]) -> Result<Value, Raised> {
    let program = str_arg("⌁⇅⏵", &a[0])?;
    if allowed.is_some_and(|names| !names.iter().any(|n| n == program)) {
        let message = format!("'{program}' is not in the 'run' list of [capabilities]");
        return Err(Raised(failure("⌁⊘", &message)));
    }
    let Value::Array(items) = &a[1] else {
        return Err(invalid("'⌁⇅⏵' expects an Array of arguments"));
    };
    let args = items
        .iter()
        .map(|item| str_arg("⌁⇅⏵", item).map(str::to_string))
        .collect::<Result<Vec<_>, _>>()?;
    let fail = |why: String| Raised(failure("⌁⏵", &format!("{program}: {why}")));
    let done = finish(program, &args, bytes_arg("⌁⇅⏵", &a[2])?).map_err(|e| fail(e.to_string()))?;
    let code = done
        .status
        .code()
        .ok_or_else(|| fail(done.status.to_string()))?;
    Ok(Value::adt(
        Rc::from(tuple_tag(3).as_str()),
        vec![
            Value::Int(code.into()),
            Value::Bytes(Rc::new(done.stdout)),
            Value::Bytes(Rc::new(done.stderr)),
        ],
    ))
}

/// The native that starts programs: those in `allowed`, or any when `None`.
#[must_use]
pub fn load(allowed: Option<Arc<[String]>>) -> Natives {
    let mut r = Registry::default();
    let answer = Type::Adt(tuple_tag(3), vec![Type::Int, bytes_type(), bytes_type()]);
    r.add_mono(
        "⌁⇅⏵",
        func(
            Type::Str,
            func(array_of(Type::Str), func(bytes_type(), answer)),
        ),
        3,
        Rc::new(move |a| run(allowed.as_deref(), a)),
    );
    r.finish()
}
