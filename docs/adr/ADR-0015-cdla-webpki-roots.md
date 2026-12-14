# ADR-0015: CDLA-Permissive-2.0 somente para webpki-roots

Status: Aceita em 2026-09-17.

## Contexto

Após a atualização de dependências e aprovação da ADR-0014, o único erro de licenças
no cargo-deny era `webpki-roots 1.0.9`, declarado como `CDLA-Permissive-2.0`.
Essa dependência fornece os certificados raiz usados pelo cliente HTTPS.

## Opções e decisão

- Permitir CDLA globalmente: rejeitado, pois ampliaria a autorização.
- Trocar/remover certificados ou enfraquecer TLS para evitar o gate: rejeitado.
- Permitir a licença somente para o pacote aprovado: adotado.

Usar `licenses.exceptions` com `crate = "webpki-roots@1.0.9"` e
`allow = ["CDLA-Permissive-2.0"]`. A sintaxe de exceção por pacote foi conferida na
[documentação do cargo-deny](https://github.com/embarkstudios/cargo-deny/blob/main/docs/src/checks/licenses/cfg.md).
A lista geral permanece inalterada. Uma nova versão do pacote exige revisão da exceção.

## Consequências e verificação

Não há alteração de runtime, certificados, validação TLS ou Cargo.lock.
A licença do código Savor permanece `MIT OR Apache-2.0`.
Distribuições devem preservar o texto da licença e os avisos da dependência.
O teste de política verifica a lista global e a única exceção exata; repetir os quatro
gates cargo-deny para verificar a configuração efetiva. Isto não autoriza publicação
nem homologa sites, serviços nativos ou plataformas adicionais.

## Evidência

Em 2026-09-17, `cargo +1.88.0 deny check advisories licenses bans sources` terminou
com exit code 0 e todos os quatro gates aprovados; mantidos os avisos de versões duplicadas.
`license_and_audit_test` passou seus 3 testes e `cargo fmt --all -- --check` passou.
Log da auditoria: `target/deny-final-cdla-20260917.log`.
