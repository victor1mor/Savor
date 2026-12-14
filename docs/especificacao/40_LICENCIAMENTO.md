# Licenciamento

## Proposta adotada no blueprint

Dual license `MIT OR Apache-2.0`, prática padrão no ecossistema Rust (como a biblioteca padrão Rust, Tokio, Serde, etc.), garantindo que os usuários e distribuidores possam escolher os termos da licença MIT ou Apache 2.0.

## Arquivos de Licença Oficiais

O repositório inclui os arquivos texto oficiais na raiz:
- [`LICENSE-MIT`](../../LICENSE-MIT): Texto oficial da Licença MIT.
- [`LICENSE-APACHE`](../../LICENSE-APACHE): Texto oficial da Licença Apache, Versão 2.0.

## Especificação de Metadados nos Crates Cargo

Quando o workspace Rust for materializado em `S0006`, todos os crates publicáveis e o `Cargo.toml` do workspace deverão conter a declaração de licença padronizada no bloco `[package]` ou `[workspace.package]`:

```toml
[workspace.package]
license = "MIT OR Apache-2.0"
repository = "https://github.com/usuario/savor"
readme = "README.md"
edition = "2021"
rust-version = "1.88.0"
```

Em subcrates individuais:
```toml
[package]
name = "savor-core"
version.workspace = true
edition.workspace = true
license.workspace = true
repository.workspace = true
```

## Diretrizes de Auditoria de Compatibilidade de Licenças

Para garantir que o projeto permaneça em conformidade jurídica e possa ser distribuído livremente:

1. **Licenças Permitidas de Dependências (Permissivas):**
   - `MIT`
   - `Apache-2.0`
   - `Apache-2.0 WITH LLVM-exception` (ADR-0014, aprovada em 2026-09-17)
   - `BSD-2-Clause` / `BSD-3-Clause`
   - `Unicode-3.0`
   - `Zlib`
   - `CC0-1.0` / `Unlicense`
   - `ISC`
   - `MPL-2.0` (em módulos isolados sem alteração de núcleo)

2. **Licenças Proibidas sem ADR:**
   - Licenças Copyleft forte (GPLv2, GPLv3, AGPLv3) em dependências diretas de código compartilhado/biblioteca (`savor-core`).
   - Licenças com cláusulas de restrição comercial ou de soberania de uso incompatíveis.

3. **Verificação Automatizada via CI:**
   - Auditoria automatizada via `cargo-deny` (`cargo deny check licenses`) ou `cargo-license`.
   - Garantir que fixtures, testes e documentação não redistribuam mídias ou artefatos protegidos por direitos autorais terceiros.

Mudança destas diretrizes de licenciamento exige formalização via ADR (Architecture Decision Record) aprovada antes de qualquer release estável v1.0.

## Exceção restrita aprovada

A ADR-0015 permite `CDLA-Permissive-2.0` exclusivamente para `webpki-roots 1.0.9`,
via `licenses.exceptions` em `deny.toml`. Não integra a lista geral de permissões.
Preservar o texto da licença e os avisos dessa dependência ao distribuir artefatos.
