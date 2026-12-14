# Metadados, Paths e Templates

## Estrutura padrão

```text
Downloads/{platform}/{creator}/{collection-or-title}/
├── {date}-{title}-{id}.{ext}
├── metadata.json
├── thumbnail.{ext}
└── subtitles/{language}.{ext}
```

## Variáveis

`platform`, `extractor`, `content_id`, `title`, `creator`, `collection`, `date`, `upload_date`, `index`, `width`, `height`, `codec`, `language`, `ext`.

## Segurança de path

- impedir `..`, paths absolutos e dispositivos reservados.
- normalizar separadores.
- limites de componente/path por plataforma.
- nomes reservados do Windows.
- colisões resolvidas deterministicamente.
- preservar Unicode quando suportado; oferecer modo ASCII.

## Metadados

- JSON por recurso.
- JSON por coleção.
- JSONL para grandes coleções.
- banco para consulta operacional.
- HTML bruto apenas em diagnóstico explícito e sanitizado.

## Atomicidade

Escrever metadados em temporário e renomear. A mídia não é marcada completa se o conjunto obrigatório de sidecars falhar, salvo política `best-effort`.
