use crate::{rust_emit, Program, Type, Value};

/// The selected tick and failure message returned by a Cadlo test.
pub type TestVerdict = (Option<i64>, Option<String>);

impl Program {
    /// Evaluate the checked Cadlo test in the interpreter.
    pub fn evaluate_test(&self) -> Result<TestVerdict, String> {
        let (entry, _) = self.test_entrypoint()?;
        let Value::Variant(_, variant, payload) = self.evaluate(entry, vec![])? else {
            unreachable!("checked std.Test.Result");
        };
        Ok(match (variant, payload.as_slice()) {
            (0, []) => (None, None),
            (1, [Value::I64(tick)]) => (Some(*tick), None),
            (2, [Value::String(message)]) => (None, Some(message.clone())),
            (3, [Value::I64(tick), Value::String(message)]) => (Some(*tick), Some(message.clone())),
            _ => unreachable!("checked std.Test.Result payload"),
        })
    }

    /// Emit the checked program and an adapter that returns its test verdict.
    pub fn emit_test_rust(&self) -> Result<String, String> {
        let (entry, result) = self.test_entrypoint()?;
        Ok(rust_emit::emit_test(self, entry, result))
    }

    fn test_entrypoint(&self) -> Result<(usize, usize), String> {
        const SIGNATURE: &str = "expected test() -> std.Test.Result";
        let entry = self
            .entrypoint("test")
            .or_else(|| self.function_index("test"))
            .ok_or(SIGNATURE)?;
        let function = &self.functions[entry];
        let Type::Enum(result) = function.result else {
            return Err(SIGNATURE.into());
        };
        let definition = &self.enums[result];
        if !function.parameters.is_empty()
            || self.type_name(&function.result) != "Test.Result"
            || definition.variants != ["Pass", "PassAt", "Fail", "FailAt"]
            || definition.payloads
                != [
                    vec![],
                    vec![Type::I64],
                    vec![Type::String],
                    vec![Type::I64, Type::String],
                ]
        {
            return Err(SIGNATURE.into());
        }
        Ok((entry, result))
    }
}
