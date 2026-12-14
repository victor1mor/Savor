# ADR Register

## Processo

Cada decisão arquitetural relevante recebe arquivo `docs/adr/ADR-NNNN-titulo.md` com contexto, opções, decisão, consequências e status.

## Decisões iniciais

| ADR | Decisão | Status | Arquivo |
|---|---|---|---|
| 0001 | Rust como linguagem principal | Aceita | [`ADR-0001-rust-como-linguagem-principal.md`](../adr/ADR-0001-rust-como-linguagem-principal.md) |
| 0002 | Arquitetura ports-and-adapters por crates | Aceita | [`ADR-0002-arquitetura-ports-and-adapters-por-crates.md`](../adr/ADR-0002-arquitetura-ports-and-adapters-por-crates.md) |
| 0003 | SQLite como persistência inicial | Aceita | [`ADR-0003-sqlite-como-persistencia-inicial.md`](../adr/ADR-0003-sqlite-como-persistencia-inicial.md) |
| 0004 | BLAKE3 para hash de conteúdo | Aceita | [`ADR-0004-blake3-para-hash-de-conteudo.md`](../adr/ADR-0004-blake3-para-hash-de-conteudo.md) |
| 0005 | FFmpeg por MediaBackend substituível | Aceita | [`ADR-0005-ffmpeg-por-mediabackend-substituivel.md`](../adr/ADR-0005-ffmpeg-por-mediabackend-substituivel.md) |
| 0006 | Autenticação anônima e Netscape | Aceita | [`ADR-0006-autenticacao-anonima-e-netscape.md`](../adr/ADR-0006-autenticacao-anonima-e-netscape.md) |
| 0007 | JS sandbox sem headless na primeira versão | Aceita | [`ADR-0007-js-sandbox-sem-headless-na-primeira-versao.md`](../adr/ADR-0007-js-sandbox-sem-headless-na-primeira-versao.md) |
| 0008 | Extractors internos → SDK → WASM | Aceita | [`ADR-0008-extractors-internos-sdk-wasm.md`](../adr/ADR-0008-extractors-internos-sdk-wasm.md) |
| 0009 | DRM detectado, não contornado | Aceita | [`ADR-0009-drm-detectado-nao-contornado.md`](../adr/ADR-0009-drm-detectado-nao-contornado.md) |
| 0010 | CLI/core antes de daemon/API | Aceita | [`ADR-0010-cli-core-antes-de-daemon-api.md`](../adr/ADR-0010-cli-core-antes-de-daemon-api.md) |
| 0011 | Sem integração com ferramentas de referência | Aceita | [`ADR-0011-sem-integracao-com-ferramentas-de-referencia.md`](../adr/ADR-0011-sem-integracao-com-ferramentas-de-referencia.md) |
| 0012 | Telemetria externa inexistente por padrão | Aceita | [`ADR-0012-telemetria-externa-inexistente-por-padrao.md`](../adr/ADR-0012-telemetria-externa-inexistente-por-padrao.md) |
| 0013 | Rquickjs como backend JS Sandbox | Aceita | [`ADR-0013-rquickjs-como-backend-js-sandbox.md`](../adr/ADR-0013-rquickjs-como-backend-js-sandbox.md) |
| 0014 | Rust 1.88 e licença LLVM no grafo Wasmtime | Aceita | [`ADR-0014-msrv-188-e-licenca-llvm.md`](../adr/ADR-0014-msrv-188-e-licenca-llvm.md) |
| 0015 | CDLA-Permissive-2.0 somente para webpki-roots | Aceita | [`ADR-0015-cdla-webpki-roots.md`](../adr/ADR-0015-cdla-webpki-roots.md) |

## Template

```text
# ADR-NNNN: Título
Status:
Data:
Contexto:
Opções:
Decisão:
Consequências positivas:
Consequências negativas:
Plano de migração:
```
