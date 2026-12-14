use crate::{JavaScriptRuntime, JsRequest, QuickJsRuntime};
use savor_domain::errors::JsError;
use serde_json::json;
use std::time::Duration;

async fn get_runtime() -> QuickJsRuntime {
    QuickJsRuntime::new()
        .await
        .expect("Falha ao criar o QuickJsRuntime")
}

#[tokio::test]
async fn test_simple_eval() {
    let rt = get_runtime().await;
    let req = JsRequest::eval("1 + 1");
    let res = rt.evaluate(req).await.expect("Falha ao avaliar");
    assert_eq!(res.as_value(), &json!(2));
}

#[tokio::test]
async fn test_call_function() {
    let rt = get_runtime().await;
    let script = "function sum(a, b) { return a + b; }";
    let req = JsRequest::call_function(script, "sum", vec![json!(10), json!(20)]);
    let res = rt.evaluate(req).await.expect("Falha no call_function");
    assert_eq!(res.as_value(), &json!(30));
}

#[tokio::test]
async fn test_timeout_limit() {
    let rt = get_runtime().await;
    let script = "while(true) {}";
    let req = JsRequest::eval(script).with_timeout(Duration::from_millis(100));
    let res = rt.evaluate(req).await;

    assert!(res.is_err(), "Deveria ter falhado por timeout");
    match res.unwrap_err() {
        JsError::ExecutionLimitExceeded(_) => {}
        err => panic!("Erro inesperado: {err:?}"),
    }
}

#[tokio::test]
async fn test_memory_limit() {
    let rt = get_runtime().await;
    let script = "
        let arr = [];
        while(true) {
            arr.push(new Array(1000000).fill('SavorMemory'));
        }
    ";
    let req = JsRequest::eval(script).with_timeout(Duration::from_secs(2));
    let res = rt.evaluate(req).await;

    assert!(res.is_err(), "Deveria ter falhado por memory limit");
    match res.unwrap_err() {
        JsError::ExecutionLimitExceeded(_) | JsError::RuntimeError(_) => {
            // Pode cair em runtime_error se o out-of-memory for pego pelo exception normal,
            // mas o importante é que falhe.
        }
        err => panic!("Erro inesperado: {err:?}"),
    }
}

#[tokio::test]
async fn test_no_filesystem_network_or_env() {
    let rt = get_runtime().await;

    // Testa se fs (Node.js) não existe
    let req_fs = JsRequest::eval("typeof require === 'undefined' && typeof fs === 'undefined'");
    let res_fs = rt.evaluate(req_fs).await.unwrap();
    assert_eq!(res_fs.as_value(), &json!(true));

    // Testa se fetch (Web) não existe
    let req_fetch = JsRequest::eval("typeof fetch === 'undefined'");
    let res_fetch = rt.evaluate(req_fetch).await.unwrap();
    assert_eq!(res_fetch.as_value(), &json!(true));

    // Testa se process.env não existe
    let req_env = JsRequest::eval("typeof process === 'undefined'");
    let res_env = rt.evaluate(req_env).await.unwrap();
    assert_eq!(res_env.as_value(), &json!(true));
}
