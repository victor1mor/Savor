# Modelo de Domínio

## Entidades principais

### DownloadRequest

Entrada imutável: URLs, política, autenticação, destino e origem da solicitação.

### ResolvedResource

Resultado do extractor: identidade canônica, tipo, metadados, itens filhos e formatos.

### DownloadPlan

Snapshot persistível da decisão tomada. Mantém política efetiva, formatos selecionados e operações posteriores.

### Job

Unidade agendada. Um plano pode gerar vários jobs.

### Artifact

Arquivo esperado ou produzido: mídia principal, áudio, thumbnail, legenda, metadado ou temporário.

### ExtractorDescriptor

Identidade, versão, padrões de URL, capacidades e estado de compatibilidade.

## Estados do Job

```text
queued → resolving → planned → waiting → downloading
       → verifying → post_processing → committing → completed

Qualquer estado ativo pode ir para:
paused | retry_wait | cancelled | failed | blocked
```

`blocked` cobre autenticação ausente, DRM, região, conteúdo indisponível ou política.

## Value objects

- `JobId`, `PlanId`, `ArtifactId`.
- `CanonicalUrl`, `MediaUrl`, `HostKey`.
- `PlatformId`, `ExtractorId`, `ContentId`.
- `ByteCount`, `Bitrate`, `Resolution`, `FrameRate`.
- `FileTemplate`, `SafePath`, `Blake3Digest`.
- `RetryPolicy`, `ConcurrencyPolicy`, `FormatPolicy`.

## Eventos

- `RequestAccepted`.
- `ResourceResolved`.
- `PlanCreated`.
- `JobStateChanged`.
- `TransferProgressed`.
- `ArtifactVerified`.
- `PostProcessStarted/Finished`.
- `JobCompleted/Failed/Blocked`.

## Invariantes

- progresso nunca diminui, exceto quando um retry reinicia um fragmento explicitamente.
- `completed` exige ao menos um artefato final verificado.
- o mesmo `ArtifactId` não pode apontar para dois caminhos finais.
- identidade de archive só é registrada depois do commit.
- URLs temporárias podem expirar e não são identidade permanente.
