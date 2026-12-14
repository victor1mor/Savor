# API Rust

## Fachada

```rust
let savor = Savor::builder()
    .config(config)
    .storage(storage)
    .build()
    .await?;

let handle = savor.submit(DownloadRequest::from_url(url)).await?;
while let Some(event) = handle.events().next().await {
    // progresso e conclusão
}
```

## Operações

- `resolve` sem download.
- `plan`.
- `submit`.
- `pause`, `resume`, `cancel`, `retry`.
- `get_job`, `list_jobs`.
- `subscribe` a eventos.
- `list_extractors` e `health`.

## Estabilidade

A fachada é menor que os adapters. Tipos internos de SQLx, reqwest, Axum e FFmpeg não aparecem na API pública.

## Async

API assíncrona baseada em futures. Cancelamento por token. Callbacks síncronos não executam no runtime de I/O.

## Erros

Enums `#[non_exhaustive]` quando apropriado, com código estável, mensagem humana e fonte técnica redigida.
