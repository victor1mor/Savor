# Arquitetura Geral

```text
┌──────────────────────────────────────────────────────────────────────┐
│ Interfaces: savor CLI | savor-core | daemon | HTTP API              │
└───────────────────────────────┬──────────────────────────────────────┘
                                │
┌───────────────────────────────▼──────────────────────────────────────┐
│ Application / Orchestrator                                           │
│ resolve → plan → enqueue → download → verify → post-process → commit │
└───────┬───────────────┬─────────────────┬───────────────────┬────────┘
        │               │                 │                   │
┌───────▼───────┐ ┌─────▼────────┐ ┌──────▼────────┐ ┌────────▼───────┐
│ Extractors    │ │ Downloaders  │ │ MediaBackend │ │ Persistence    │
│ Rust/WASM     │ │ HTTP/HLS/DASH│ │ FFmpeg v1    │ │ SQLite         │
└───────┬───────┘ └─────┬────────┘ └──────┬────────┘ └────────┬───────┘
        │               │                 │                   │
┌───────▼───────────────▼─────────────────▼───────────────────▼───────┐
│ Infraestrutura: rede, cookies, JS sandbox, filas, paths, logs, hash │
└──────────────────────────────────────────────────────────────────────┘
```

## Camadas

### Domain

Tipos puros, estados, invariantes, erros e eventos. Não depende de rede, banco, CLI ou FFmpeg.

### Application

Casos de uso: resolver URL, criar plano, enfileirar, cancelar, retomar, consultar, baixar e pós-processar.

### Ports

Traits para `Extractor`, `Downloader`, `JobRepository`, `MediaBackend`, `JavaScriptRuntime`, `CookieStore`, `Clock`, `FileSystem` e `EventSink`.

### Adapters

Reqwest/Tokio, SQLite/SQLx, FFmpeg/ffprobe, filesystem, QuickJS/alternativa, Axum e Clap.

## Regras de dependência

- domínio não depende de adapters.
- extractors dependem do SDK e de capacidades explicitamente entregues.
- CLI e daemon dependem do core, nunca do storage diretamente.
- o storage implementa traits do core/domain.
- eventos públicos usam tipos de `savor-api-types`.

## Pipeline

```text
Input URL
  → Normalize
  → Match extractor
  → Resolve metadata/formats/items
  → Apply policy
  → Persist DownloadPlan
  → Scheduler leases job
  → Downloader transfers to staging
  → Verify size/signature/hash
  → MediaBackend operations
  → Atomic move to destination
  → Archive identity and emit completion
```

## Concorrência

- Tokio para I/O assíncrono.
- semáforos globais, por host e por job.
- operações CPU/blocking em pool separado.
- leases persistentes evitam dois workers no mesmo item.
- eventos ordenados por `job_id` + `sequence`.

## Fronteiras substituíveis

- banco: SQLite agora; outro adapter depois.
- mídia: FFmpeg agora; backend alternativo depois.
- JS: runtime embutido inicial; outro backend sem mudar extractors.
- plugins: internos agora; WASM depois.
