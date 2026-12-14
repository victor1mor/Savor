# Blueprint Mestre do Savor

## 1. Definição

Savor é um motor independente e extensível para descoberta, resolução, download, verificação, organização e pós-processamento de mídia obtida de URLs legitimamente acessíveis pelo usuário.

- Nome: **Savor**.
- Natureza: motor soberano e independente de download de mídia.
- Linguagem principal: **Rust**.
- Sem interface gráfica.
- Interfaces: CLI, biblioteca Rust, daemon e API HTTP.
- Plataformas: Linux, Windows, macOS e arquiteturas ARM suportadas pelo toolchain.
- Sem integração, fallback, subprocesso ou dependência de `yt-dlp` e `gallery-dl`; ambos foram apenas referências de estudo.
- Autenticação inicial: modo anônimo e arquivo de cookies no formato Netscape.
- Conteúdo: vídeo, áudio, imagens, galerias, playlists, canais, perfis, stories, lives e URLs diretas.
- Protocolos iniciais: HTTP/HTTPS, HLS/M3U8 e DASH/MPD.
- Concorrência, fila, prioridade, retomada, rate limit, retries e proxies são requisitos centrais.
- Imagens devem ser preservadas sem recompressão e, por padrão, na maior resolução disponível.
- FFmpeg/FFprobe serão usados por um backend isolado e substituível.
- JavaScript poderá ser executado em sandbox; TypeScript é aceito apenas como fonte de desenvolvimento compilada para JavaScript.
- Extractors começam internos em Rust; depois haverá SDK e plugins WebAssembly Component Model/WIT.
- Persistência padrão: SQLite; deduplicação por identidade da plataforma e BLAKE3.
- DRM: detectar, informar e utilizar apenas variantes legitimamente acessíveis sem contornar proteção.
- Sites adultos seguem o mesmo modelo técnico dos demais, sem bloqueio artificial no núcleo.
- Telemetria: desativada/inexistente por padrão.

## 2. Resultado esperado

Uma URL de entrada deve produzir um plano determinístico contendo itens, formatos, arquivos auxiliares e política de saída. O plano é persistido antes da transferência. Cada arquivo passa por download retomável, validação, hashing, pós-processamento opcional e commit atômico.

## 3. Arquitetura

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

## 4. Entregas do produto

- `savor`: CLI humana e automatizável.
- `savor-core`: biblioteca Rust sem dependência de interface.
- `savor-daemon`: serviço opcional com API HTTP.
- extractors oficiais em Rust.
- runtime JavaScript isolado.
- backend FFmpeg substituível.
- plugins WASM após estabilização do SDK.

## 5. Invariantes

1. Nenhum arquivo final é considerado concluído antes de verificação e commit atômico.
2. Um extractor nunca grava arquivos diretamente.
3. Um downloader nunca decide nome final ou política de qualidade.
4. Segredos nunca entram em logs, eventos, crash reports ou metadados.
5. Estado de retomada é persistido antes de confirmar progresso ao cliente.
6. Cancelamento é cooperativo e deixa estado retomável.
7. O core não conhece CLI, HTTP ou detalhes de terminal.
8. O backend FFmpeg é acessado apenas pelo trait `MediaBackend`.
9. DRM é detectado e relatado, nunca contornado.
10. Toda funcionalidade pública possui testes de contrato.

## 6. Caminho para 1.0

- Fundação e domínio.
- Rede, persistência e arquivo direto.
- HLS/DASH e retomada.
- autenticação Netscape.
- seleção de formatos e media backend.
- extractor SDK e os 10 sites iniciais.
- CLI, biblioteca, daemon/API.
- segurança, observabilidade e multiplataforma.
- documentação e release candidate.

O [README](../../README.md) descreve os recursos disponíveis.
