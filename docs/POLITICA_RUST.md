# Política de Toolchain Rust, MSRV e Lints do Savor

Este documento estabelece as diretrizes soberanas para o ambiente Rust, versionamento de toolchain, MSRV (Minimum Supported Rust Version), diretrizes de segurança de código (`unsafe`) e políticas de análise estática (`clippy` e `rustfmt`) do projeto Savor.

---

## 1. Toolchain Rust e MSRV Provisória

- **Versão Fixa do Toolchain**: `1.100.1` (definida via [`rust-toolchain.toml`](../rust-toolchain.toml)).
- **Edição**: `2021` (com preparação para `2024` quando estabilizada no ecossistema).
- **MSRV**: `1.99`.
- **Atualização de Toolchain**: Qualquer atualização da toolchain ou bump na MSRV deve ser motivada por necessidade técnica clara, aprovada via ADR e acompanhada de testes em todas as plataformas alvo (Linux, Windows, macOS, x86_64, aarch64/ARM64).

---

## 2. Política Estrita de Segurança de Código (`unsafe`)

1. **Veto Padrão**: Uso de código `unsafe` é estritamente proibido por padrão em todas as crates do workspace Savor (`#![deny(unsafe_code)]`).
2. **Exceções**: Caso um componente exija `unsafe` por motivos performáticos inegociáveis ou integração FFI de baixíssimo nível:
   - A alteração **deve** ser formalmente registrada e aprovada em um **ADR** (Architecture Decision Record) em `docs/adr/`.
   - O bloco `unsafe` deve ser isolado no menor escopo possível.
   - Cada bloco `unsafe` exige obrigatoriamente um comentário `// SAFETY:` formal fundamentando detalhadamente por que as invariantes de segurança de memória são preservadas.
3. **Auditoria**: Execuções de CI e scripts locais auditam a inexistência de `unsafe` não documentado.

---

## 3. Gestão de Erros e Prevenção de Panics em Runtime

- **Sem Panics em Bibliotecas**: As bibliotecas do core (`savor-domain`, `savor-core`, `savor-config`, `savor-net`, `savor-storage`, `savor-download`, etc.) não devem invocar `unwrap()`, `expect()`, `panic!()` ou `unreachable!()` em rotinas de runtime.
- **Erros Tipados**: Todas as bibliotecas expõem erros fortemente tipados estruturados com a crate `thiserror`.
- **Uso de `anyhow`**: Permitido exclusivamente em binários (`savor-cli`, `savor-daemon`) ou nos pontos de entrada de testes.
- **Invariantes Demonstráveis**: Casos excepcionais onde `unwrap()` é provadamente impossível de falhar (ex: constante validada estaticamente) devem incluir justificativa ou ser substituídos por `expect("razão clara e segura")`.

---

## 4. Políticas de Formatação (`rustfmt`)

A formatação é padronizada via [`rustfmt.toml`](../rustfmt.toml).
Todo código Rust submetido deve passar limpo no comando:
```bash
cargo fmt --check
```

Parâmetros-chave:
- `max_width = 100`
- `newline_style = "Unix"`
- `reorder_imports = true`
- `format_code_in_doc_comments = true`
- `wrap_comments = true`

---

## 5. Políticas de Lints (`clippy`)

A análise estática do Clippy é configurada via [`clippy.toml`](../clippy.toml) e deve ser executada sem nenhum aviso (*zero warnings*):
```bash
cargo clippy --workspace --all-targets -- -D warnings
```

Níveis de lint aplicados no workspace:
- `#![deny(unsafe_code)]`
- `#![deny(clippy::unwrap_used)]` (em bibliotecas)
- `#![deny(clippy::expect_used)]` (em bibliotecas)
- `#![deny(clippy::panic)]` (em bibliotecas)
- `#![warn(missing_docs)]` (em APIs públicas)

---

## 6. Scripts de Verificação

Para garantir o cumprimento desta política antes da submissão de commits/PRs, executam-se os scripts de verificação:

- Windows (PowerShell): `.\scripts\check-rust-policy.ps1`
- POSIX (Bash): `./scripts/check-rust-policy.sh`
