# ADR-0014: Rust 1.88 e licença LLVM no grafo Wasmtime

Status: Aceita em 2026-09-17.

## Contexto

O gate cargo-deny reprovou Wasmtime 20.0.2 e time 0.3.36 por advisories.
A atualização proposta de Wasmtime 36.0.14 exige Rust >=1.86 e time >=0.3.47 exige >=1.88.
Wasmtime/Cranelift usam a expressão SPDX `Apache-2.0 WITH LLVM-exception`, ausente da allow-list local.

## Opções e decisão

- Manter o grafo vulnerável ou ignorar advisories: rejeitado.
- Remover completamente o host de plugins: mudaria o contrato do produto; não escolhido.
- Atualizar o grafo e Rust mínimo: aprovado. Fixar toolchain/MSRV em 1.88.0 e usar Wasmtime 36.0.14 ou patch compatível corrigido.
- Permitir explicitamente `Apache-2.0 WITH LLVM-exception` em cargo-deny. Não autoriza outras licenças, exceções genéricas ou supressão de advisories.

## Consequências

Rust 1.85 deixa de ser suportado. A licença do código Savor continua `MIT OR Apache-2.0`;
a licença da dependência não é substituída. Distribuições devem preservar os avisos das dependências.
Usar somente os recursos Wasmtime necessários ao host síncrono: component-model, cranelift, runtime e std.

## Migração e aceite

Atualizar manifest, lockfile, toolchain e CI; adaptar somente APIs afetadas; repetir testes,
Clippy, fmt, doc e cargo-deny. Validar Windows e Linux no Rust mínimo.
macOS/ARM64 continuam NÃO VERIFICADOS até execução nativa ou CI correspondente.

## Evidência de execução

Em 2026-09-17, Windows passou suíte completa, Clippy/fmt/doc no Rust 1.88.0.
Debian x86_64 passou 56 testes selecionados, Clippy e smoke dos executáveis no mesmo MSRV.
Wasmtime efetivo no lock: 36.0.15. Advisories passaram; a licença CDLA de webpki-roots,
não abrangida por esta ADR, foi posteriormente aprovada na ADR-0015.
