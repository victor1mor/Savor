# Persistência SQLite

## Requisitos

- migrations versionadas e irreversíveis apenas com ADR.
- WAL quando suportado.
- foreign keys ativas.
- busy timeout configurado.
- timestamps UTC.
- transações curtas.

## Versão do banco (S0195, 02/12/2026)

- A versão gravada é a tabela `schema_migrations`. O schema v1 congelado = migrations 1 a 3 (`CURRENT_DB_SCHEMA_VERSION = 3`).
- Migration só para frente e nunca se edita: mudança entra como migration nova no fim de `crates/savor-storage/src/migrations.rs`. O teste `schema_freeze_test` compara as migrations 1 a 3 com `tests/golden/migrations-v1.sql`.
- Banco gravado por um Savor mais novo (migration desconhecida) é recusado sem alteração, com mensagem.
- Upgrade testado a partir de um banco real gravado pelo código do commit `7678457` (`fixtures/storage/banco-7678457.sql`).

## Tabelas conceituais

```text
schema_migrations
requests
plans
resources
formats
jobs
job_dependencies
artifacts
transfer_checkpoints
fragment_checkpoints
archives
content_hashes
extractor_cache
extractor_health
outbox_events
```

## Campos centrais de jobs

`id`, `plan_id`, `kind`, `state`, `priority`, `attempt`, `not_before`, `lease_owner`, `lease_expires_at`, `last_error_code`, `created_at`, `updated_at`.

## Outbox

Eventos são gravados na mesma transação da mudança de estado. Publicador do daemon consome `outbox_events`, garantindo que clientes não vejam estado sem evento correspondente.

## Dados sensíveis

Cookies não são armazenados nas tabelas comuns. URLs temporárias são criptografáveis ou redigidas conforme política; diagnósticos nunca exportam valores integrais.

## Backup

CLI oferece checkpoint WAL e backup consistente. Restore valida schema e integridade antes de iniciar workers.
