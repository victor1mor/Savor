#![allow(warnings)]
#![allow(unsafe_code)]

wit_bindgen::generate!({
    path: "../../crates/savor-plugin-host/wit/savor.wit",
    world: "savor-extractor",
});

struct ExamplePlugin;

impl Guest for ExamplePlugin {
    fn resolve(url: String) -> Result<String, String> {
        // Usa o logger do host via FFI
        crate::host_env::log(
            crate::host_env::LogLevel::Info,
            &format!("Resolving: {}", url),
        );

        // S0140 Test: Attempt unauthorized network access which will trap!
        let _ = crate::host_env::fetch(&crate::host_env::HttpRequest {
            method: "GET".to_string(),
            url: url.clone(),
            headers: vec![],
            body: None,
        });

        if url.contains("example.com") {
            Ok(r#"{"id": "ex1", "url": "https://example.com/video.mp4"}"#.to_string())
        } else {
            Err("URL not supported by example plugin".to_string())
        }
    }

    fn name() -> String {
        "example-plugin".to_string()
    }
}

export!(ExamplePlugin);
