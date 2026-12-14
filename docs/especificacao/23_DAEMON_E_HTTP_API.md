# Daemon e API HTTP

## Escopo

Componente opcional construído sobre `savor-core`. Por padrão escuta somente loopback. LAN exige configuração explícita e token.

## Endpoints v1

```text
POST   /v1/downloads
GET    /v1/downloads
GET    /v1/downloads/{id}
POST   /v1/downloads/{id}/pause
POST   /v1/downloads/{id}/resume
POST   /v1/downloads/{id}/cancel
POST   /v1/downloads/{id}/retry
GET    /v1/events                # SSE
GET    /v1/extractors
GET    /v1/health
GET    /v1/version
```

## Segurança

- bind loopback default.
- bearer token para qualquer bind não-loopback.
- com token configurado, toda rota exige `Authorization: Bearer <token>`, menos `/v1/health`. Sem token ou com token errado: HTTP `401`, cabeçalho `WWW-Authenticate: Bearer` e o corpo de erro padrão `{"error":{"code":"UNAUTHORIZED","message":"token bearer ausente ou incorreto"}}`.
- CORS desativado por padrão.
- limites de body e rate limit.
- paths de output restritos a raízes permitidas.
- cookies enviados apenas por referência de perfil local, nunca em resposta.

## Serviço

Adapters para systemd, Windows Service e launchd. Um único processo proprietário do banco por instalação padrão; múltiplos workers internos.

## Versionamento

Prefixo `/v1`. DTOs compartilham `savor-api-types` e OpenAPI gerado/verificado no CI.

**Congelado em 02/12/2026 (S0195), primeiro congelamento:** `API_VERSION = "1"`. O OpenAPI servido em `/v1/api-docs/openapi.json` e um exemplo de cada resposta e de cada evento do SSE estão em `crates/savor-daemon/tests/golden/*-v1.json`. O teste `api_v1_golden_test` quebra se o formato mudar; o golden de uma versão não se edita: mudança de formato sobe `API_VERSION` e ganha golden novo. Cada envelope de evento traz `schema_version`.

**Ajuste do v1 em 02/12/2026 (S0195b), antes de qualquer consumidor:** a resposta `401` do token saía como `{"code","message"}`, fora do corpo de erro padrão. Agora usa o corpo padrão `{"error":{...}}`, e o OpenAPI declara o `401` nas 7 rotas protegidas. O golden v1 foi regenerado uma vez, sem subir `API_VERSION`: no mesmo dia do congelamento, sem release e sem usuário real.
