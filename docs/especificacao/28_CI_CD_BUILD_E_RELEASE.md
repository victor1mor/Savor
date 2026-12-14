# CI/CD, Build e Release

## Pipeline de CI (Pull Requests e Branches Principais)

O workflow `.github/workflows/ci.yml` executa validações rigorosas a cada push e pull request:
- **Políticas e Dependências**: Verificação de ausência de `unsafe` e conformidade da arquitetura de portas e adaptadores (`check-rust-policy`, `check-crate-dependencies`).
- **Qualidade de Código**: `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo doc`.
- **Suíte de Testes**: `cargo test --workspace --all-targets --all-features`.
- **Matriz Multiplataforma**:
  - `e2e-linux-x86_64`: Execução em Ubuntu x86_64.
  - `e2e-linux-aarch64`: Validação de compilação cruzada e testes para Linux ARM64.
  - `e2e-windows-x86_64`: Execução e testes em Windows Server / Windows 11 x86_64.
  - `e2e-windows-arm64`: Validação do target `aarch64-pc-windows-msvc`.
  - `e2e-macos-x86_64`: Execução em macOS 13 (Intel).
  - `e2e-macos-aarch64`: Execução em macOS 14 (Apple Silicon).

## Pacotes da versão candidata

O [workflow de release](../../.github/workflows/release.yml) compara a versão solicitada
com a da CLI, executa os testes e compila a CLI e o daemon em cada sistema.

| Sistema | Arquitetura | Formato |
| --- | --- | --- |
| Windows | x86_64 | ZIP |
| Linux | x86_64 | tar.gz |
| macOS | Apple Silicon | tar.gz |

Cada pacote inclui os dois executáveis, o README e as duas licenças.
O workflow reúne os hashes dos três pacotes em SHA256SUMS.txt.
A execução manual gera artefatos. O envio de uma tag de versão com prefixo v
também prepara um rascunho no GitHub.

O projeto fixa a versão do Rust em [rust-toolchain.toml](../../rust-toolchain.toml)
e as dependências em [Cargo.lock](../../Cargo.lock).
