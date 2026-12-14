# Especificação da CLI

## Princípios

Saída humana em TTY; JSON para automação com `--json` (global). Códigos de saída documentados. Nenhum segredo impresso. O binário compilado pelo workspace é `savor-cli` (ou `savor-cli.exe` no Windows).

## Formato do `--json` (v1, congelado em 02/12/2026, S0195)

Primeiro congelamento: nada foi publicado antes.

- **Objetos:** toda saída `--json` que é um objeto traz `"schema_version": 1` no topo. O número vem só de `savor_api_types::CLI_JSON_SCHEMA_VERSION`.
- Em `queue show` e `extractor health`, o objeto já tinha um `schema_version` próprio (o do job e o do `health.json`). No topo, vale o da CLI. Hoje os dois valem `1`.
- **Listas cruas, sem versão em v1:** `queue list`, `extractor list`, `formats` e `auth list` imprimem uma lista no topo. Elas **não têm versão em v1**. Envolvê-las em `{"schema_version": ..., "data": [...]}` seria a **v2**, porque quebra quem lê a lista hoje.
- `download` imprime uma linha JSON por job (e uma por plano em `--dry-run`).
- A forma de todas as 27 saídas (chaves e tipos) está em `crates/savor-cli/tests/golden/cli-json-v1.json`. O teste `cli_json_golden_test` quebra se a forma mudar. Não se edita o golden de uma versão: muda o formato, sobe a versão.

## Comandos reais implementados hoje (`savor-cli`)

```text
savor-cli download [OPTIONS] <URLS>...
savor-cli inspect <URL>
savor-cli formats <URL>
savor-cli queue list|show <ID>|pause <ID>|resume <ID>|cancel <ID>|retry <ID>
savor-cli auth validate|import <FILE>|list|test|remove <PROFILE>
savor-cli config show|validate|paths
savor-cli extractor list|show <ID>|health|test <URL>
savor-cli db status|backup <PATH>|check|vacuum
savor-cli doctor
savor-cli daemon start|stop|status
savor-cli completion bash|zsh|fish|powershell
```

Observações sobre o estado atual dos subcomandos:

- `savor-cli daemon start|stop|status` sai hoje com código `2` e instrui executar o binário separado `savor-daemon` (ou o gerenciador de serviços do SO).
- `savor-cli auth import <FILE>` valida a sintaxe Netscape e imprime a contagem de cookies; não grava perfil persistido. `savor-cli auth test` é um stub local (não faz requisição de rede).

## Opções

### Implementadas hoje

- **Globais:** `--json`, `--dry-run` (em `download`, resolve e planeja sem gravar fila/arquivos), `-h`/`--help`, `-V`/`--version`.
- **Em `download`:** `-o`/`--output <OUTPUT>`, `--format <FORMAT>` (`best`, `worst`, `audio`), `--cookies <COOKIES>` (arquivo Netscape), `--live-duration <SEGUNDOS>`, `--concurrency <N>`.

### Planejadas (ainda não existem como flags da CLI)

`--template`, `--auth-profile`, `--proxy`, `--fragment-concurrency`, `--rate-limit`, `--retries`, `--metadata`, `--subtitles`, `--thumbnail`, `--state` (em `queue list`), `--bundle` (em `doctor`). Parte dessas opções existe hoje apenas via arquivo de configuração TOML ou variáveis de ambiente `SAVOR_*`.

## Códigos de saída reais (`crates/savor-cli/src/exit_codes.rs`)

- `0` sucesso.
- `2` uso inválido, argumentos inválidos (`clap`), configuração inválida, URL/rota não suportada por extrator (`ExtractError::UnsupportedUrl`, `ErrorCategory::Input | Unsupported | Config`) ou `savor daemon`.
- `3` URL sintaticamente inválida em `inspect` e `formats` (`UNSUPPORTED_URL`).
- `4` autenticação necessária, cookies ausentes/ilegíveis/malformados, login obrigatório, verificação de idade, senha, Go+ ou só para inscritos (`ErrorCategory::Auth`).
- `5` conteúdo bloqueado: DRM (`ErrorCategory::Drm`, nunca contornado), desafio anti-robô (`TIKTOK_ANTIBOT_CHALLENGE`), IP bloqueado (`TIKTOK_IP_BLOCKED`), verificação de conexão (`VIMEO_CONNECTION_CHECK`) ou bloqueio por país (`SOUNDCLOUD_GEO_BLOCKED`).
- `6` falha de rede, rate limit (HTTP 429), extração, formato ou transferência (`Network | RateLimit | Extract | Format | Download`, além de job com estado `Failed` em `download`).
- `7` falha de integridade (`ErrorCategory::Integrity`, `db check` ou `db status` reprovado).
- `8` falha de pós-processamento (`ErrorCategory::Media`).
- `9` falha de storage / SQLite / escrita (`ErrorCategory::Storage`).
- `10` cancelado (`CANCELLED`).
- `70` erro interno ou de plugin (`ErrorCategory::Internal | Plugin`, incluindo falha ao inicializar banco em `doctor`/`queue`).

## Compatibilidade

Flags documentadas como implementadas não devem mudar de significado sem aviso. O congelamento definitivo dos contratos v1 de banco/configuração está previsto para a sessão `S0195`.
