# Configuração

## Formato

TOML principal. CLI pode sobrescrever valores. Variáveis de ambiente somente para campos documentados e nunca para cookies completos.

## Precedência

1. defaults compilados.
2. config do sistema.
3. config do usuário.
4. config do projeto/portable quando explicitamente habilitada.
5. arquivo indicado por `--config`.
6. variáveis de ambiente suportadas.
7. CLI.
8. opções da requisição/API.

## Exemplo

```toml
[download]
concurrency = 4
fragment_concurrency = 4
retries = 8
rate_limit = "0"

[paths]
base = "~/Downloads/Savor"
template = "{platform}/{creator}/{date}-{title}-{id}.{ext}"

[network]
timeout_seconds = 30
proxy = ""

[media]
backend = "ffmpeg"

[storage]
url = "sqlite://~/.local/share/savor/savor.db"
```

Desde 03/12/2026 (S0246b), duas chaves de `[download]` que existiam sem efeito passaram a valer:

- `retries` (padrão `8`, variável `SAVOR_DOWNLOAD_RETRIES`): quantas vezes os baixadores HLS, DASH e direto repetem um pedido com status transitório ou erro de rede transitório; `0` desliga. Regra completa em `12_REDE_PROXY_RETRY_RATE_LIMIT.md`.
- `fragment_concurrency` (padrão `4`, variável `SAVOR_DOWNLOAD_FRAGMENT_CONCURRENCY`): quantos pedaços HLS ou DASH de um mesmo download vão ao mesmo tempo. Antes, o HLS usava `4` fixo e o DASH baixava um por vez.

## Validação

Erros apontam chave, origem e valor redigido. Chaves desconhecidas são erro por padrão, com modo de compatibilidade explícito.

## Migração

Config possui `config_version`. Migrações geram diff e backup antes de escrever.

**Estado em 02/12/2026 (S0195), primeiro congelamento:** só existe a v1. Arquivo sem `config_version` é lido como `1`. Qualquer outro valor é recusado com a mensagem "config_version = N; este Savor lê só config_version = 1". A config mais antiga que o código já gravou (commit `7678457`, `fixtures/config/config-7678457.toml`) é lida sem mudança (teste `config_version_test`). O `ConfigMigrator` (v0 → v1) trata uma "v0" que nunca existiu e não é chamado pela CLI nem pelo daemon.
