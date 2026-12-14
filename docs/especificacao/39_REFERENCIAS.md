# Referências

## Referências de estudo fornecidas pelo usuário

- Blueprint técnico do `yt-dlp`: arquitetura de extractors/downloaders/postprocessors, formatos, rede, retomada, cookies, plugins, testes e distribuição.
- Blueprint técnico do `gallery-dl`: jobs, extractors, paths/templates, archive SQLite/PostgreSQL, pós-processamento e distribuição.

Esses projetos são referências conceituais. O Savor não deve importar, invocar, incorporar ou depender deles.

## Tecnologias de base

- Rust — linguagem principal.
- Tokio — runtime assíncrono.
- Reqwest — cliente HTTP candidato.
- SQLx/SQLite — persistência candidata.
- Axum/Tower — daemon e API candidatos.
- Tracing — observabilidade estruturada.
- BLAKE3 — hashing.
- FFmpeg/ffprobe — backend inicial.
- Wasmtime + WebAssembly Component Model/WIT — plugins futuros.

## Rankings e roadmap de sites

O roadmap de 100 plataformas é uma curadoria de alcance e relevância de mídia, não um ranking fixo. Deve ser revisado periodicamente usando fontes públicas de tráfego e demanda real do projeto.
