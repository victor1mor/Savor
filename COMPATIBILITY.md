# Política de Compatibilidade do Savor (Beta)

Bem-vindo à versão Beta da API pública do Savor Engine (`savor` crate).

## Escopo da API Pública

A API pública é estritamente definida pelos itens exportados pelo crate `savor`.
Qualquer tipo, struct ou enum interno aos crates (`savor-core`, `savor-domain`, etc) que não esteja diretamente re-exportado ou retornável pelos métodos de `Savor` e `SavorBuilder` **não** tem garantia de estabilidade.

A fachada oculta propositalmente o uso de `sqlx`, `reqwest`, `ffmpeg`, e `axum`. Atualizações nestas dependências internas não irão quebrar a interface pública.

## Garantias Beta

Durante a fase Beta (versões `0.x`):
- **Adições** de métodos e campos não quebrarão a compatibilidade.
- **Mudanças que quebram a compatibilidade** (Breaking Changes) serão comunicadas nos Release Notes e resultarão em uma mudança da versão menor (`0.1.x` para `0.2.0`).
- Modelos de banco de dados e arquivos de configuração serão migrados automaticamente, a menos que explicitamente declarado o contrário.

## Event Stream

O contrato do método `events()` do `JobHandle` garante a entrega do evento de conclusão (`JobCompleted` ou `JobFailed`) independentemente de interrupções de conexão, desde que o Job esteja monitorado. Novos tipos de eventos `SavorEvent` podem ser adicionados no futuro, portanto, clientes devem ignorar enum variants desconhecidos (ex: via wildcard `_ => {}`).
