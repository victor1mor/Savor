# ADR-0012: Telemetria externa inexistente por padrão

Status: Aceita
Data: 2026-07-21

## Contexto

A coleta não autorizada de dados de uso, estatísticas de download, endereços IP e relatórios de erro remotos compromete a privacidade dos usuários e viola leis de proteção de dados (como LGPD e GDPR).

## Opções

- **Telemetria Opt-Out**: Ativada por padrão, exigindo que o usuário desative manualmente a transmissão de estatísticas.
- **Telemetria Opt-In**: Desativada por padrão, permitindo envio caso o usuário autorize explicitamente.
- **Telemetria externa completamente inexistente no motor**: O código do Savor não inclui qualquer SDK, biblioteca ou chamada de rede para servidores remotos de telemetria, rastreamento ou relatórios de erro (ex: Sentry, Google Analytics, PostHog).

## Decisão

Garantir que **não exista nenhum código ou chamada de telemetria externa por padrão no Savor**. Toda observabilidade, diagnósticos e logs são estritamente locais e sob controle total do usuário através de eventos estruturados e arquivos de log locais (`tracing`/`log`).

## Consequências positivas

- Garantia absoluta de privacidade e soberania dos dados do usuário.
- Isenção de vazamentos acidentais de URLs, metadados ou IPs para servidores remotos.
- Código mais enxuto e sem dependências de serviços de monitoramento de terceiros.

## Consequências negativas

- Mantenedores do projeto não recebem relatórios automáticos de bugs/crashes em ambiente de produção, dependendo de reportes voluntários dos usuários acompanhados de logs locais.

## Plano de migração

Diretriz de observabilidade e segurança documentada no `25_OBSERVABILIDADE_E_ERROS.md` e `26_SEGURANCA_PRIVACIDADE_E_DRM.md`.
