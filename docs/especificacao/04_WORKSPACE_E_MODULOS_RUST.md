# Workspace e Módulos Rust

```text
savor/
├── Cargo.toml                       # workspace
├── crates/
│   ├── savor-domain/                # entidades, value objects e eventos
│   ├── savor-core/                  # casos de uso e fachada pública
│   ├── savor-config/                # carregamento, merge e validação
│   ├── savor-net/                   # HTTP, proxy, TLS, cookies, rate limit
│   ├── savor-auth/                  # anonymous + Netscape cookie auth
│   ├── savor-extractor-sdk/         # contratos estáveis de extractors
│   ├── savor-extractors/            # extractors oficiais internos
│   ├── savor-download/              # HTTP/HLS/DASH e retomada
│   ├── savor-storage/               # SQLite e migrations
│   ├── savor-media/                 # MediaBackend + FFmpegBackend
│   ├── savor-js/                    # JavaScriptRuntime sandbox
│   ├── savor-plugin-host/           # Wasmtime/WIT, fase posterior
│   ├── savor-api-types/             # DTOs estáveis CLI/HTTP
│   ├── savor-cli/                   # binário savor
│   ├── savor-daemon/                # serviço e HTTP API
│   └── savor-testkit/               # fixtures, mock server e golden tests
├── migrations/
├── docs/
├── tests/
├── fixtures/
└── .github/workflows/
```

## Dependências recomendadas

Sem fixar versões neste blueprint; usar versões estáveis compatíveis e lockfile commitado.

- async/runtime: `tokio`, `futures`, `tokio-util`.
- HTTP: `reqwest`, `http`, `url`, `bytes`.
- serialização: `serde`, `serde_json`, `toml`.
- banco: `sqlx` com SQLite.
- CLI/API: `clap`, `axum`, `tower`, `tower-http`.
- erros/logs: `thiserror`, `tracing`, `tracing-subscriber`.
- hashing: `blake3`.
- IDs/tempo: `uuid`, `time`.
- templates: implementação própria pequena ou engine isolada após avaliação.
- WASM: `wasmtime` e WIT apenas na fase correspondente.

## Regras e Políticas (ver [`docs/POLITICA_RUST.md`](../POLITICA_RUST.md))

- **Toolchain e MSRV**: Toolchain fixa em `1.100.1` via [`rust-toolchain.toml`](../../rust-toolchain.toml); MSRV `1.99`.
- **`unsafe`**: Proibido por padrão (`#![deny(unsafe_code)]`); exceções exigem ADR e bloco `// SAFETY:` formal.
- **Gestão de erros**: `unwrap/expect/panic` proibidos em runtime de bibliotecas; erros fortemente tipados com `thiserror`.
- **Binários**: `anyhow` permitido apenas em binários (`savor-cli`, `savor-daemon`) e testes.
- **Features Cargo**: Não podem alterar semântica de segurança silenciosamente.
- **Qualidade e Docs**: APIs públicas documentadas e cobertas por doctests/contract tests; lints verificados por `cargo fmt` e `cargo clippy`.

## Feature flags previstas

```toml
[features]
default = ["sqlite", "ffmpeg", "js-quickjs"]
sqlite = []
ffmpeg = []
js-quickjs = []
daemon = []
wasm-plugins = []
```

Features ainda não implementadas não devem ser anunciadas como disponíveis.
