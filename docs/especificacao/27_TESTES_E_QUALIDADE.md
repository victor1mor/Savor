# Testes e Qualidade

## Pirâmide

- unitários: parsers, seleção, paths, estados.
- contract tests: traits e adapters.
- integração offline: servidor HTTP local e SQLite real.
- golden tests: extractors com fixtures sanitizadas.
- end-to-end: CLI/daemon em ambiente isolado.
- online canary: agendado, não bloqueia PR comum.

## Matriz de protocolos

HTTP range, redirect, chunked, timeout, 429, ETag alterado; HLS VOD/live/AES-128/byterange/discontinuity; DASH timeline/múltiplos períodos/live/content protection.

## Propriedades

- state machine não aceita transição inválida.
- template nunca escapa da raiz.
- parser Netscape não vaza valores em erro.
- seleção de formatos é determinística.
- retries respeitam teto.

## Ferramentas

`cargo fmt`, `clippy -D warnings`, `cargo test`, `cargo nextest`, `cargo deny`, `cargo audit`, coverage e fuzzing para parsers.

## Definition of Done

Código, testes, docs, migrations, changelog, critérios do STATUS e evidência de execução.
