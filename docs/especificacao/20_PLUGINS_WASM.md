# Plugins WebAssembly

## Evolução

1. extractors internos em Rust.
2. SDK público estabilizado.
3. contratos WIT equivalentes.
4. host Wasmtime com capacidades.
5. catálogo e assinatura.

## Component Model

Plugins usam interfaces WIT versionadas. O host concede capacidades como HTTP filtrado, cookies do perfil, relógio, cache namespaced e JS runtime. Sem acesso direto ao host filesystem.

## Pacote

```text
plugin.toml
component.wasm
SIGNATURE
README.md
fixtures/
```

## Confiança

- oficial assinado.
- comunidade verificado.
- local não assinado, exigindo opção explícita.

## Compatibilidade

Manifest declara versão do SDK, domínios, capacidades, limites e formatos. O host rejeita permissões não concedidas.

## Atualização

Download para staging, verificação criptográfica, testes smoke e troca atômica. Rollback preserva versão anterior.
