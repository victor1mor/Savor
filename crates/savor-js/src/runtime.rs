use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use rquickjs::{AsyncContext, AsyncRuntime, Function, Object, String as JsString};
use serde_json::Value;

use savor_domain::errors::JsError;

use crate::{JavaScriptRuntime, JsRequest, JsValue};

const DEFAULT_MEMORY_LIMIT: usize = 10 * 1024 * 1024; // 10 MB
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);

/// Implementação do JavaScriptRuntime usando QuickJS (via rquickjs)
pub struct QuickJsRuntime {
    runtime: AsyncRuntime,
}

impl QuickJsRuntime {
    /// Cria uma nova instância do QuickJsRuntime.
    pub async fn new() -> Result<Self, JsError> {
        let runtime = AsyncRuntime::new().map_err(|e| JsError::RuntimeError(e.to_string()))?;

        // Aplica limite de memória estrito (S0097)
        runtime.set_memory_limit(DEFAULT_MEMORY_LIMIT).await;
        runtime.set_max_stack_size(256 * 1024).await;

        Ok(Self { runtime })
    }

    async fn setup_context(
        &self,
        request: &JsRequest,
    ) -> Result<(AsyncContext, Arc<AtomicBool>), JsError> {
        let ctx = AsyncContext::full(&self.runtime)
            .await
            .map_err(|e| JsError::RuntimeError(e.to_string()))?;

        // Configura polyfills mínimos (S0098)
        ctx.with(|ctx| {
            let globals = ctx.globals();

            let console = Object::new(ctx.clone())?;

            let log_fn = Function::new(ctx.clone(), |msg: String| {
                tracing::info!("JS Sandbox log: {}", msg);
            })?;
            console.set("log", log_fn.clone())?;
            console.set("warn", log_fn.clone())?;
            console.set("error", log_fn)?;

            globals.set("console", console)?;

            Ok::<_, rquickjs::Error>(())
        })
        .await
        .map_err(|e| JsError::RuntimeError(format!("Failed to setup globals: {e}")))?;

        // Configura InterruptHandler para timeout (S0097)
        let timeout = request.timeout.unwrap_or(DEFAULT_TIMEOUT);
        let start_time = Instant::now();
        let interrupted = Arc::new(AtomicBool::new(false));
        let interrupted_clone = interrupted.clone();

        self.runtime
            .set_interrupt_handler(Some(Box::new(move || {
                if start_time.elapsed() > timeout {
                    interrupted_clone.store(true, Ordering::SeqCst);
                    true // Interrompe a execução
                } else {
                    false
                }
            })))
            .await;

        Ok((ctx, interrupted))
    }
}

#[async_trait]
impl JavaScriptRuntime for QuickJsRuntime {
    async fn evaluate(&self, request: JsRequest) -> Result<JsValue, JsError> {
        let (ctx, interrupted) = self.setup_context(&request).await?;

        let result: Result<String, rquickjs::Error> = ctx.with(|ctx| {
            // Se houver script, nós o avaliamos primeiro
            if !request.script.is_empty() {
                let _ = ctx.eval::<(), _>(request.script.as_str())?;
            }

            // Se function_name foi passado, nós invocamos a função
            if let Some(ref func_name) = request.function_name {
                let globals = ctx.globals();
                let func: Function = globals.get(func_name.as_str())?;

                // Monta o JSON de argumentos para passar de forma segura
                let args_json = serde_json::to_string(&request.args)
                    .map_err(|_| rquickjs::Error::Exception)?;

                // Invocamos um wrapper helper para fazer parse do JSON dentro do JS
                let helper = ctx.eval::<Function, _>(
                    "(function(func, args_str) { return JSON.stringify(func.apply(null, JSON.parse(args_str))); })"
                )?;

                let res: JsString = helper.call((func, args_json))?;
                Ok(res.to_string()?)
            } else {
                // Se for só eval puro, avalia de forma que retorne o resultado como JSON
                let wrapper = format!(
                    "(function() {{ var __res = eval({}); return JSON.stringify(__res === undefined ? null : __res); }})()",
                    serde_json::to_string(&request.script).unwrap_or_else(|_| "\"\"".to_string())
                );

                let res: JsString = ctx.eval::<JsString, _>(wrapper)?;
                Ok(res.to_string()?)
            }
        }).await;

        // Limpa o interrupt_handler ao final
        self.runtime.set_interrupt_handler(None).await;

        if interrupted.load(Ordering::SeqCst) {
            return Err(JsError::ExecutionLimitExceeded("Timeout exceeded".into()));
        }

        match result {
            Ok(json_str) => {
                let val: Value = serde_json::from_str(&json_str).unwrap_or(Value::Null);
                Ok(JsValue(val))
            }
            Err(rquickjs::Error::Exception) => {
                // Tenta extrair a mensagem de exceção
                let err_msg = ctx
                    .with(|ctx| {
                        let err = ctx.catch();
                        if let Some(exc) = err.as_exception() {
                            exc.message()
                                .unwrap_or_else(|| "Unknown exception".to_string())
                        } else {
                            format!("{err:?}")
                        }
                    })
                    .await;
                if err_msg.contains("interrupted") || err_msg.contains("out of memory") {
                    Err(JsError::ExecutionLimitExceeded(err_msg))
                } else {
                    Err(JsError::RuntimeError(err_msg))
                }
            }
            Err(e) => {
                let msg = e.to_string();
                if msg.contains("memory limit") {
                    Err(JsError::ExecutionLimitExceeded(
                        "Memory limit exceeded".into(),
                    ))
                } else {
                    Err(JsError::RuntimeError(msg))
                }
            }
        }
    }
}
