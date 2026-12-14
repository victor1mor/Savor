# Seleção de Formato

## Política padrão

### Imagem

Maior resolução original disponível, sem recompressão. Preferir arquivo original a thumbnail ou proxy. Empates: maior área, depois maior tamanho conhecido, depois formato original declarado.

### Vídeo

Melhor qualidade disponível compatível com a política. Pode selecionar vídeo e áudio separados para merge. Não transcodificar automaticamente.

### Áudio

Melhor bitrate/codec original disponível, considerando lossless quando solicitado.

## DSL inicial

```text
best
best[height<=1080]
bestvideo[codec^=av1]+bestaudio
bestimage
bestaudio[lossless=true]
```

A DSL deve ser parseada para AST, não executada por `eval`.

## Critérios

resolução, bitrate, codec, container, FPS, HDR, canais, idioma, tamanho, protocolo, DRM, preferência do extractor e custo de pós-processamento.

## Determinismo

Mesma lista e política produzem a mesma seleção. Toda decisão pode ser explicada por `savor inspect --explain-formats`.
