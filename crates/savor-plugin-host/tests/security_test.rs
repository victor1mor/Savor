use savor_plugin_host::host::WasmHost;
use std::fs;
use std::path::PathBuf;

#[test]
fn test_plugin_security_trapping() {
    // 1. Build the wasm32 module (assumes it was built)
    let wasm_path =
        PathBuf::from("../../target/wasm32-unknown-unknown/debug/savor_plugin_example.wasm");
    if !wasm_path.exists() {
        println!("Skipping test because wasm plugin is not built. Run `cargo build -p savor-plugin-example --target wasm32-unknown-unknown` first.");
        return;
    }
    let wasm_bytes = fs::read(&wasm_path).unwrap();

    // 2. Convert core wasm to component wasm using wit-component
    let mut encoder = wit_component::ComponentEncoder::default();
    encoder.validate(true);
    encoder.module(&wasm_bytes).unwrap();
    let component_bytes = encoder.encode().unwrap();

    // 3. Run the plugin in the host
    let host = WasmHost::new().unwrap();

    // 4. Execute resolve, which attempts to call `fetch` internally.
    // The host's deny-by-default policy will trap (return Err across the FFI)
    // and the plugin will fail, returning an error to the host.
    // The host process MUST NOT crash!
    let result = host.execute_resolve(&component_bytes, "https://example.com");

    assert!(
        result.is_err(),
        "Expected the plugin to fail due to unauthorized network access"
    );

    let err_msg = format!("{:?}", result.unwrap_err());
    assert!(
        err_msg.contains("Capability HTTP denied by host"),
        "Error message did not contain the security trap message: {err_msg}"
    );
}
