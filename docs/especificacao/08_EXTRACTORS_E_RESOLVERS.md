# Extractors e Resolvers

## Responsabilidade

Um extractor reconhece URLs, consulta páginas/APIs permitidas, resolve identidade e devolve dados declarativos. Ele não baixa o arquivo final, não escolhe paths e não chama FFmpeg.

## Seleção

- cada extractor retorna `MatchScore`.
- domínio exato supera extractor genérico.
- padrão específico supera padrão amplo.
- empate é erro de registro detectado em teste.
- redirecionamentos são reavaliados com limite de profundidade.

## Saída mínima

```rust
ResolvedResource {
    identity,
    canonical_url,
    kind,
    title,
    creator,
    collection,
    formats,
    thumbnails,
    subtitles,
    chapters,
    children,
    availability,
    drm,
    extra_metadata,
}
```

## Paginação

Usar `PageCursor` opaco e persistível. O extractor deve permitir continuar sem refazer páginas já confirmadas. Ordenação deve ser estável quando a plataforma permitir.

## Cache

Cache namespaced por extractor+versão. Nenhum cookie ou token pode ser cacheado como valor comum. Expiração obrigatória para assinaturas, scripts e respostas temporárias.

## Testes obrigatórios por extractor

- URL matching e negative matching.
- fixture offline de parsing.
- golden `ResolvedResource` sanitizado.
- autenticação ausente/expirada.
- paginação e deduplicação de itens.
- formato indisponível/DRM.
- contrato de refresh de URL.
- teste online opcional e não bloqueante, separado do CI principal.
