# Fila, Estado e Retomada

## Scheduler

Fila persistente com prioridades numéricas e aging para evitar starvation. Workers obtêm lease com TTL e renovação.

## Ordem

`priority DESC`, depois `not_before ASC`, depois `created_at ASC`.

## Dependências

Um job pode depender de outros: merge depende de áudio e vídeo; commit depende de verificação. Grafo deve ser acíclico e validado ao persistir.

## Retomada

- HTTP: bytes + identidade remota.
- HLS/DASH: conjunto compacto de fragmentos concluídos e manifest hash.
- galerias: cursor/página e IDs emitidos.
- pós-processamento: operações são idempotentes ou usam marcador transacional.

## Reprocessamento

`retry` mantém plano; `re-resolve` cria nova revisão de plano; `restart` elimina staging após confirmação explícita.

## Limpeza

Temporários órfãos só são removidos após reconciliação com banco e período de segurança.
