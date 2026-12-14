# Media Backend e Pós-processamento

## Trait

O core descreve operações; o backend executa. Nenhum comando FFmpeg aparece fora do adapter.

## Operações

- `Probe`.
- `Remux`.
- `MergeAudioVideo`.
- `ExtractAudio`.
- `EmbedSubtitles`.
- `EmbedThumbnail`.
- `WriteMetadata`.
- `ConvertAnimation`.
- `Concat`.
- `Transcode` explícito.

## Defaults ativos

- probe/verificação quando necessário.
- merge de vídeo e áudio selecionados.
- remux sem perda quando necessário.
- preservação de metadados.
- hash e limpeza segura de temporários.

## Defaults inativos

- transcode.
- extração de áudio.
- incorporação de legenda/thumbnail.
- ZIP/CBZ.
- conversão de GIF/WebP/Ugoira.

## FFmpegBackend

Descoberta por path configurado ou PATH. Validação de `ffmpeg` e `ffprobe` no startup. Argumentos passados como array, nunca shell string. stdout/stderr limitados e redigidos. Cancelamento encerra processo filho e descendentes por adapter de plataforma.

## Substituição futura

Novo backend deve passar a mesma suite de contract tests e declarar matriz de operações suportadas.
