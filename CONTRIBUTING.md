# Guia de Contribuição do Savor (CONTRIBUTING.md)

Obrigado pelo seu interesse em contribuir com o **Savor**! O Savor é um motor soberano e independente de download de mídia construído em Rust.

---

## 1. Princípios Gerais e Regras de Ouro

Antes de submeter qualquer contribuição, observe as seguintes diretrizes soberanas:

1. **Independência Total:** Nenhuma contribuição pode introduzir chamadas, subprocessos ou fallbacks para `yt-dlp`, `gallery-dl` ou qualquer outro downloader externo. O Savor é 100% autônomo.
2. **Sem Bypass de DRM:** O Savor detecta e relata DRM (`ContentProtection`). Não aceitamos pull requests que tentem contornar, desaclopar ou violar sistemas de proteção de direitos digitais (ADR-0009).
3. **Ausência de Segredos em Fixtures:** **NUNCA** inclua cookies reais, tokens de sessão, credenciais privadas ou conteúdo explícito em commits ou fixtures. Use unicamente dados sintéticos ou minimamente redistribuíveis.
4. **Sem Chamadas de Shell Concatenadas:** Todas as invocações de subprocessos (como FFmpeg) devem ser realizadas com passagem direta de argumentos vetoriais.
5. **Rust Idiomático e Políticas de Lint:** Todo o código Rust deve cumprir rigorosamente a [`docs/POLITICA_RUST.md`](docs/POLITICA_RUST.md), passando por `cargo fmt --check` e `cargo clippy --workspace --all-targets -- -D warnings` sem qualquer aviso antes de ser aceito. O código `unsafe` é vedado por padrão. Utilize os scripts em `scripts/check-rust-policy` para pré-validação.

---

## 2. Fluxo de Trabalho para Contribuição

1. **Issue ou Proposta:** Para alterações significativas ou novos componentes, abra uma Issue para discutir a abordagem.
2. **Especificações e ADRs:** Se a mudança alterar um contrato central ou decisão de arquitetura, registre um ADR em `docs/adr/` e atualize `docs/especificacao/34_ADR_REGISTER.md`.
3. **Branches:** Crie uma branch curta com nome descritivo (ex: `feature/extractor-vimeo` ou `fix/sqlite-migration-wal`).
4. **Commits:** Recomendamos o uso de [Conventional Commits](https://www.conventionalcommits.org/) (ex: `feat(core): ...`, `fix(cli): ...`, `docs(security): ...`).
5. **Pull Request:** Submeta seu PR incluindo testes automatizados, evidências de execução e documentação atualizada.

---

## 3. Adicionando Novos Extractors de Plataformas

Para adicionar suporte a uma nova plataforma ou site de mídia:

1. **Especificação Obrigatória:** Crie a especificação do extractor em `docs/extractors/<nome-da-plataforma>.md` seguindo o modelo obrigatório [`31_TEMPLATE_DE_EXTRACTOR.md`](docs/especificacao/31_TEMPLATE_DE_EXTRACTOR.md).
2. **Fixtures Sanitizadas:** Adicione fixtures offline parseáveis sem depender de requisições de rede ao vivo nos testes unitários.
3. **Respeito aos Requisitos:** Extractors devem declarar suporte a autenticação Netscape quando necessário e implementar limitação de taxa e tratamento de erros tipados.

---

## 4. Política de Código de Conduta e Segurança

- Consulte nosso [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md) para diretrizes de convivência e tratamento profissional de extractors/conteúdo adulto.
- Para reportar vulnerabilidades de segurança de forma privada, siga as instruções em [`SECURITY.md`](SECURITY.md).
