# Observabilidade e Erros

## Tracing

Spans por request, plan, job, extractor, host e artifact. IDs correlacionáveis, sem URLs sensíveis completas.

## Eventos de progresso

`queued`, `resolving`, `planned`, `downloading`, `verifying`, `post_processing`, `completed`, `failed`, `blocked`.

Campos: bytes, total, velocidade, ETA, fragmento, tentativa e fase. Frequência limitada para não sobrecarregar banco/API.

## Taxonomia

- INPUT.
- CONFIG.
- UNSUPPORTED.
- AUTH.
- NETWORK.
- RATE_LIMIT.
- EXTRACT.
- FORMAT.
- DRM.
- STORAGE.
- DOWNLOAD.
- INTEGRITY.
- MEDIA.
- PLUGIN.
- INTERNAL.

Cada erro possui `code`, `category`, `retryable`, `user_message`, `technical_context` e `source`.

## Diagnóstico

`savor doctor --bundle` cria pacote local sanitizado com versões, config redigida, schema, logs selecionados e health dos extractors. Envio é sempre manual.

## Métricas

No daemon: contadores e histogramas opcionais em endpoint local autenticado. Nenhuma telemetria externa.
