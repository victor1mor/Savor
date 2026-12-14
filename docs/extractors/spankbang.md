# Extractor Spec: SpankBang

Documento de especificação técnica formal do extrator nativo do SpankBang para o Savor, em conformidade com o template soberano `31_TEMPLATE_DE_EXTRACTOR.md` e o roadmap `30_ROADMAP_100_SITES.md`.

---

## 1. Identidade

- **ID do Extrator**: `spankbang`
- **Plataforma**: `SpankBang`
- **Domínios Oficiais Suportados**:
  - `spankbang.com`
  - `www.spankbang.com`
  - `spankbang.party`
  - `la.spankbang.com`
- **Responsável**: Equipe Core Savor
- **Versão do Contrato**: `v1`
- **Estado de Maturidade**: `stable` (especificado, implementado, integrado e validado nas sessões S0454, S0455 e S0456)

---

## 2. URLs Suportadas e Normalização

| Tipo de Recurso | Padrão / Expressão Regular | Exemplo Sanitizado | Resultado Esperado |
|---|---|---|---|
| Vídeo por ID / Slug | `^https?://(?:[a-z]{2}\.)?spankbang\.(?:com|party)/([a-zA-Z0-9]+)/video/([^/?#]+)?(?:\?.*)?$` | `https://spankbang.com/abc12/video/example_title` | `MediaKind::Video` (Vídeo com streams progressivos MP4 diretos 240p–4K e manifestos HLS) |
| Vídeo por Embed | `^https?://(?:[a-z]{2}\.)?spankbang\.(?:com|party)/([a-zA-Z0-9]+)/embed/(?:\?.*)?$` | `https://spankbang.com/abc12/embed/` | `MediaKind::Video` |
| Playlist de Vídeos | `^https?://(?:[a-z]{2}\.)?spankbang\.(?:com|party)/playlist/([a-zA-Z0-9]+)(?:\?.*)?$` | `https://spankbang.com/playlist/abc12` | `MediaKind::Playlist` (Playlist desdobrada em jobs filhos) |

### Regras de Normalização Canônica
1. **Normalização Canônica**: A URL canônica padrão é `https://spankbang.com/<id>/video/<slug>`.
2. **Descarte de Parâmetros**: Parâmetros de busca e tracking são removidos.

---

## 3. Tipos de Recurso

- **`MediaKind::Video`**: Vídeos com streams progressivos diretos MP4 em múltiplas resoluções (`4k`, `1080p`, `720p`, `480p`, `320p`, `240p`) e manifestos HLS adaptativos.
- **`MediaKind::Playlist`**: Playlists de vídeos.

---

## 4. Autenticação e Gestão de Sessão

### 4.1 Modo AnonymousAuth (Padrão)
- Utiliza a API web e scripts do player (`stream_data`, `sb_video_setup`).
- Opera sem login para vídeos abertos.

### 4.2 Modo Netscape CookieJar (Autenticado)
- Utilizado para vídeos restritos ou playlists privadas.
- **Cookies Gerenciados**: `sb_session`, `sb_auth`.
- **Escopo Estrito**: `.spankbang.com`.

---

## 5. Fluxo de Resolução e Sandbox

```mermaid
flowchart TD
    A[URL SpankBang] --> B{Match & Obter HTML}
    B --> C[Executar Sandbox JS para decodificar stream_data]
    C --> D{Classificar Formatos}
    D -->|Streams MP4 4K / 1080p / 720p| E[Montar ResolvedResource Video]
    D -->|Vídeo Não Encontrado / 404| F[Emitir ExtractError::NotFound]
    
    E --> G[ResolvedResource]
```

### Execução de JavaScript Sandbox (QuickJS / JsSandbox)
- Utilizado para extrair e decodificar dados de stream do objeto `stream_data` na página.

---

## 6. Formatos, Qualidades e DRM

### 6.1 Mapeamento de Formatos
- **Direct MP4 4K**: `format_id`: `mp4-4k`, Resolução: `3840x2160`, Protocolo: `Protocol::Direct`.
- **Direct MP4 1080p**: `format_id`: `mp4-1080p`, Resolução: `1920x1080`, Protocolo: `Protocol::Direct`.
- **Direct MP4 720p**: `format_id`: `mp4-720p`, Resolução: `1280x720`, Protocolo: `Protocol::Direct`.

### 6.2 Política de DRM
- Streams protegidos emitem `ExtractError::UnsupportedDrm`.

---

## 7. Identidade Canônica

- **Plataforma**: `PlatformId::parse("spankbang")`
- **Extrator**: `ExtractorId::parse("spankbang")`
- **ContentId**: `video_<id>`, `playlist_<id>`
- **CanonicalUrl**: `https://spankbang.com/<id>/video/`

---

## 8. Erros Conhecidos e Mapeamento

| Condição Remota | Resposta / Código | Erro Savor | Ação |
|---|---|---|---|
| Vídeo inexistente | 404 Not Found | `ExtractError::NotFound` | Falha definitiva |
| Vídeo restrito | 403 Forbidden | `ExtractError::AuthenticationRequired` | Importar cookies Netscape |
| Rate Limit | 429 Too Many Requests | `ExtractError::RateLimited` | Aplicar backoff |

---

## 9. Fixtures e Testes

- `fixtures/extractors/spankbang/`:
  - `video_stream_data_4k_1080p.json`: Vídeo com stream_data contendo 4K, 1080p, 720p e thumbnail.
  - `playlist_videos.json`: Playlist de vídeos.
  - `error_not_found.json`: Erro 404.

---

## 10. Critérios de Aceite

1. `docs/extractors/spankbang.md` existe e passa nos testes de `extractor_specs_test.rs`.
2. Matching de links diretos, embeds e playlists.
3. Resolução offline de fixtures para golden resource.
4. Download direto de MP4 até 4K.
5. Scoping estrito de cookies e maturidade stable.
