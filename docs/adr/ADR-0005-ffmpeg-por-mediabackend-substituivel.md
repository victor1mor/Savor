# ADR-0005: FFmpeg por MediaBackend substituível

Status: Aceita
Data: 2026-07-21

## Contexto

O pós-processamento de mídia envolve operações como remuxing de fragmentos HLS/DASH (ex: juntar `.ts` ou `.m4s` em `.mp4`/`.mkv`), junção de faixas separadas de áudio e vídeo, transcodificação opcional e incorporação de metadados/legendas.

## Opções

- **Vincular diretamente via C-FFmpeg FFI / libav\***: Alto risco de vazamento de memória e travamentos de processo (crashes), além de licenças complexas (GPL vs LGPL).
- **Depender exclusivamente do binário `ffmpeg` via CLI**: Funcional, mas acopla o core a um utilitário externo específico e impede ambientes restritos onde o FFmpeg não possa ser instalado.
- **Abstração `MediaBackend` no core com adapter FFmpeg CLI padrão**: Definir uma interface genérica de manipulação de mídia em `savor-core` e implementar o FFmpeg CLI como uma extensão substituível em `savor-media`.

## Decisão

Criar o trait **`MediaBackend`** no `savor-core` para abstrair todas as operações de pós-processamento de mídia. O adaptador inicial utilizará chamadas de subprocesso para o utilitário **FFmpeg**, mantendo o sistema aberto para futuros backends nativos ou alternativos.

## Consequências positivas

- Isolamento do núcleo contra bugs ou comportamentos instáveis do pós-processador de mídia.
- Facilidade de substituição ou inclusão de novos backends (ex: GStreamer, libmp4v2 ou muxers 100% Rust).
- Limpeza de responsabilidades e compliance de licenciamento.

## Consequências negativas

- Requer a presença do binário executável do `ffmpeg` no sistema hospedeiro para executar remuxing e pós-processamento padrão.

## Plano de migração

A crate `savor-media` implementando `MediaBackend` via FFmpeg será desenvolvida na Fase 3 (S0024/S0025).
