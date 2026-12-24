//! The JavaScript that comes with the program. Every script runs in a context of its own, so each
//! piece is compiled at its first use and then started from its compiled form.

use std::ffi::CStr;
use std::sync::OnceLock;

use rquickjs::{qjs, Ctx, Error, Result, Value};

pub struct BuiltIn {
    code: &'static CStr,
    file: &'static CStr,
    compiled: OnceLock<Vec<u8>>,
}

impl BuiltIn {
    pub const fn new(code: &'static CStr, file: &'static CStr) -> Self {
        BuiltIn { code, file, compiled: OnceLock::new() }
    }

    /// Runs it in a context, and returns the value of its last statement.
    pub fn run<'js>(&self, ctx: &Ctx<'js>) -> Result<Value<'js>> {
        let raw = ctx.as_raw().as_ptr();
        // SAFETY: `raw` is the live context of `ctx`. `JS_ReadObject` only gets what `JS_WriteObject`
        // of this same engine wrote. `JS_EvalFunction` takes over `function`, and `Value::from_raw`
        // the only reference to `value`.
        unsafe {
            let function = match self.compiled.get() {
                Some(form) => qjs::JS_ReadObject(raw, form.as_ptr(), form.len() as _, qjs::JS_READ_OBJ_BYTECODE as i32),
                None => {
                    let flags = qjs::JS_EVAL_TYPE_GLOBAL | qjs::JS_EVAL_FLAG_COMPILE_ONLY;
                    let length = self.code.to_bytes().len();
                    qjs::JS_Eval(raw, self.code.as_ptr(), length as _, self.file.as_ptr(), flags as i32)
                }
            };
            if qjs::JS_IsException(function) {
                return Err(Error::Exception);
            }
            if self.compiled.get().is_none() {
                self.keep(raw, function);
            }
            let value = qjs::JS_EvalFunction(raw, function);
            if qjs::JS_IsException(value) {
                return Err(Error::Exception);
            }
            Ok(Value::from_raw(ctx.clone(), value))
        }
    }

    /// Without room for the compiled form, the next use compiles it again.
    ///
    /// # Safety
    /// `raw` is a live context, and `function` is a compiled script of it.
    unsafe fn keep(&self, raw: *mut qjs::JSContext, function: qjs::JSValue) {
        let mut length = 0;
        let form = qjs::JS_WriteObject(raw, &mut length, function, qjs::JS_WRITE_OBJ_BYTECODE as i32);
        if form.is_null() {
            qjs::JS_FreeValue(raw, qjs::JS_GetException(raw));
            return;
        }
        let _ = self.compiled.set(std::slice::from_raw_parts(form, length as usize).to_vec());
        qjs::js_free(raw, form.cast());
    }
}
