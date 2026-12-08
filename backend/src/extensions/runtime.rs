use std::{cell::RefCell, collections::HashMap, path::Path, rc::Rc};

use oxc::{
    allocator::Allocator,
    codegen::Codegen,
    parser::Parser,
    semantic::SemanticBuilder,
    span::SourceType,
    transformer::{TransformOptions, Transformer},
};
use rquickjs::{CatchResultExt, Context, Function, Runtime};
use serde::de::DeserializeOwned;

use super::{
    host_api::{HostState, install_host_globals},
    types::ExtensionLanguage,
};

/// Transpile TypeScript extension code into JavaScript using `oxc`.
pub fn transpile_typescript(source: &str) -> Result<String, String> {
    let allocator = Allocator::default();
    let source_type = SourceType::ts();
    let parsed = Parser::new(&allocator, source, source_type).parse();
    if !parsed.diagnostics.is_empty() {
        let msgs = parsed
            .diagnostics
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ");
        return Err(format!("TypeScript parse error: {msgs}"));
    }

    let mut program = parsed.program;
    let semantic = SemanticBuilder::new().build(&program);
    if !semantic.diagnostics.is_empty() {
        let msgs = semantic
            .diagnostics
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ");
        return Err(format!("TypeScript semantic error: {msgs}"));
    }

    let scoping = semantic.semantic.into_scoping();
    let ret = Transformer::new(&allocator, Path::new("code.ts"), &TransformOptions::default())
        .build_with_scoping(scoping, &mut program);
    if !ret.diagnostics.is_empty() {
        let msgs = ret
            .diagnostics
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ");
        return Err(format!("TypeScript transform error: {msgs}"));
    }

    Ok(Codegen::new().build(&program).code)
}

pub fn prepare_javascript(language: ExtensionLanguage, payload: &str) -> Result<String, String> {
    match language {
        ExtensionLanguage::Javascript => Ok(payload.to_owned()),
        ExtensionLanguage::Typescript => transpile_typescript(payload),
    }
}

/// Execute `new Provider()[method](...args)` inside an isolated QuickJS VM and deserialize its result.
pub fn call_provider_method<T: DeserializeOwned>(
    language: ExtensionLanguage,
    payload: &str,
    preferences: HashMap<String, String>,
    method: &str,
    args_json: Vec<String>,
) -> Result<(T, Vec<String>), String> {
    let js_code = prepare_javascript(language, payload)?;

    let rt = Runtime::new().map_err(|e| format!("Failed to initialize QuickJS runtime: {e}"))?;
    rt.set_memory_limit(128 * 1024 * 1024);
    rt.set_max_stack_size(8 * 1024 * 1024);

    let ctx = Context::full(&rt).map_err(|e| format!("Failed to create QuickJS context: {e}"))?;
    let host_state = Rc::new(RefCell::new(HostState::new(preferences)));

    let exec_result: Result<String, String> = ctx.with(|ctx| {
        install_host_globals(&ctx, Rc::clone(&host_state))
            .catch(&ctx)
            .map_err(|e| format!("Failed to install host globals: {e}"))?;

        ctx.eval::<(), _>(js_code.as_str())
            .catch(&ctx)
            .map_err(|e| format!("Extension evaluation failed: {e}"))?;

        let result_slot: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let error_slot: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));

        {
            let globals = ctx.globals();
            let res_ref = Rc::clone(&result_slot);
            globals
                .set(
                    "__nt_resolve",
                    Function::new(ctx.clone(), move |json: String| {
                        *res_ref.borrow_mut() = Some(json);
                    })
                    .catch(&ctx)
                    .map_err(|e| e.to_string())?,
                )
                .catch(&ctx)
                .map_err(|e| e.to_string())?;

            let err_ref = Rc::clone(&error_slot);
            globals
                .set(
                    "__nt_reject",
                    Function::new(ctx.clone(), move |err: String| {
                        *err_ref.borrow_mut() = Some(err);
                    })
                    .catch(&ctx)
                    .map_err(|e| e.to_string())?,
                )
                .catch(&ctx)
                .map_err(|e| e.to_string())?;

            globals
                .set("__nt_method", method)
                .catch(&ctx)
                .map_err(|e| e.to_string())?;
            let packed_args = format!("[{}]", args_json.join(","));
            globals
                .set("__nt_args_json", packed_args)
                .catch(&ctx)
                .map_err(|e| e.to_string())?;
        }

        let invoker = r#"
            (function() {
                try {
                    if (typeof Provider !== "function") {
                        __nt_reject("Extension does not define a Provider class");
                        return;
                    }
                    var instance = new Provider();
                    var fn = instance[__nt_method];
                    if (typeof fn !== "function") {
                        __nt_reject("Provider method '" + __nt_method + "' is not defined");
                        return;
                    }
                    var args = JSON.parse(__nt_args_json);
                    Promise.resolve(fn.apply(instance, args))
                        .then(function(val) {
                            __nt_resolve(JSON.stringify(val === undefined ? null : val));
                        })
                        .catch(function(err) {
                            __nt_reject(err && err.stack ? String(err.stack) : String(err));
                        });
                } catch (err) {
                    __nt_reject(err && err.stack ? String(err.stack) : String(err));
                }
            })();
        "#;

        ctx.eval::<(), _>(invoker)
            .catch(&ctx)
            .map_err(|e| format!("Failed to invoke {method}: {e}"))?;

        ctx.drain_jobs()
            .map_err(|err| format!("Async job error in {method}: {err:?}"))?;

        if let Some(err) = error_slot.borrow().as_ref() {
            return Err(format!("Provider.{method} failed: {err}"));
        }

        result_slot
            .borrow()
            .clone()
            .ok_or_else(|| format!("Provider.{method} returned a pending unresolved Promise"))
    });

    let logs = host_state.borrow().logs.clone();
    let json = exec_result?;
    let parsed: T = serde_json::from_str(&json)
        .map_err(|e| format!("Failed to parse Provider.{method} return value: {e}\nRaw JSON: {json}"))?;
    Ok((parsed, logs))
}
