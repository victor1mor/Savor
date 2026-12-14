use wasmtime::component::{Component, HasSelf, Linker};
use wasmtime::{Config, Engine, Store};

wasmtime::component::bindgen!({
    path: "wit/savor.wit",
    world: "savor-extractor",
    imports: { default: trappable },
});

pub struct WasmHost {
    engine: Engine,
    linker: Linker<HostState>,
}

pub struct HostState {
    // state for capabilities like HTTP and JS (implemented with deny-by-default logic for S0136)
}

impl self::host_env::Host for HostState {
    fn log(&mut self, level: self::host_env::LogLevel, msg: String) -> wasmtime::Result<()> {
        match level {
            self::host_env::LogLevel::Trace => tracing::trace!("Plugin: {}", msg),
            self::host_env::LogLevel::Debug => tracing::debug!("Plugin: {}", msg),
            self::host_env::LogLevel::Info => tracing::info!("Plugin: {}", msg),
            self::host_env::LogLevel::Warn => tracing::warn!("Plugin: {}", msg),
            self::host_env::LogLevel::Error => tracing::error!("Plugin: {}", msg),
        }
        Ok(())
    }

    fn fetch(
        &mut self,
        _req: self::host_env::HttpRequest,
    ) -> wasmtime::Result<Result<self::host_env::HttpResponse, String>> {
        // Por padrão negamos HTTP a menos que especificado nas permissões (S0136)
        Err(wasmtime::format_err!("Capability HTTP denied by host"))
    }

    fn eval_js(&mut self, _script: String) -> wasmtime::Result<Result<String, String>> {
        // Por padrão negamos execução de JS (S0136)
        Err(wasmtime::format_err!("Capability JS denied by host"))
    }
}

impl WasmHost {
    pub fn new() -> wasmtime::Result<Self> {
        let mut config = Config::new();
        config.wasm_component_model(true);
        // Desativamos async por enquanto, o host mínimo (S0135) pode ser síncrono.
        let engine = Engine::new(&config)?;
        let mut linker = Linker::new(&engine);

        SavorExtractor::add_to_linker::<_, HasSelf<_>>(&mut linker, |state| state)?;
        Ok(Self { engine, linker })
    }

    pub fn execute_resolve(&self, wasm_bytes: &[u8], url: &str) -> wasmtime::Result<String> {
        let component = Component::new(&self.engine, wasm_bytes)?;
        let mut store = Store::new(&self.engine, HostState {});
        let bindings = SavorExtractor::instantiate(&mut store, &component, &self.linker)?;

        let result = bindings.call_resolve(&mut store, url)?;
        result.map_err(|e| wasmtime::format_err!("Plugin returned error: {e}"))
    }

    pub fn get_name(&self, wasm_bytes: &[u8]) -> wasmtime::Result<String> {
        let component = Component::new(&self.engine, wasm_bytes)?;
        let mut store = Store::new(&self.engine, HostState {});
        let bindings = SavorExtractor::instantiate(&mut store, &component, &self.linker)?;

        let name = bindings.call_name(&mut store)?;
        Ok(name)
    }
}
