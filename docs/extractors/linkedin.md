# Extractor Spec: LinkedIn

Documento de especificação técnica formal do extrator nativo do LinkedIn para o Savor, em conformidade com o template soberano `31_TEMPLATE_DE_EXTRACTOR.md` e o roadmap `30_ROADMAP_100_SITES.md`.

---

## 1. Identidade

- **ID do Extrator**: `linkedin`
- **Plataforma**: `LinkedIn`
- **Domínios Oficiais Suportados**:
  - `linkedin.com`
  - `www.linkedin.com`
  - `dms.licdn.com`
  - `media.licdn.com`
- **Responsável**: Equipe Core Savor
- **Versão do Contrato**: `v1`
- **Estado de Maturidade**: `stable` (especificado, implementado, integrado e validado nas sessões S0358, S0359 e S0360)

---

## 2. URLs Suportadas e Normalização

| Tipo de Recurso | Padrão / Expressão Regular | Exemplo Sanitizado | Resultado Esperado |
|---|---|---|---|
| Post de Vídeo / Feed | `^https?://(?:www\.)?linkedin\.com/posts/([a-zA-Z0-9_-]+)(?:\?.*)?$` | `https://www.linkedin.com/posts/user_video-update-7200000000000000000` | `MediaKind::Video` / `MediaKind::Image` / `MediaKind::Gallery` (Vídeo MP4 HD/HLS ou imagem de post) |
| Post de Feed por URN | `^https?://(?:www\.)?linkedin\.com/feed/update/urn:li:(?:activity|ugcPost):([0-9]+)(?:/.*)?(?:\?.*)?$` | `https://www.linkedin.com/feed/update/urn:li:activity:7200000000000000000` | `MediaKind::Video` / `MediaKind::Gallery` |
| Vídeo Direto ou Documento Carrossel | `^https?://(?:www\.)?linkedin\.com/video/live/urn:li:liveBroadcast:([0-9]+)(?:/.*)?$` | `https://www.linkedin.com/video/live/urn:li:liveBroadcast:7200000000000000000` | `MediaKind::Live` (Transmissão ao vivo via HLS) |

### Regras de Normalização Canônica
1. **Extração de URN**: URNs de atividade (`urn:li:activity:<id>` ou `urn:li:ugcPost:<id>`) são isoladas e normalizadas.
2. **Descarte de Parâmetros de Tracking**: Parâmetros como `utm_source`, `rcm`, `trackingId` são descartados.

---

## 3. Tipos de Recurso

- **`MediaKind::Video`**: Vídeos de publicações com streams progressivos MP4 diretos (720p, 1080p) e manifestos HLS adaptativos.
- **`MediaKind::Image`**: Fotos e imagens de posts em alta definição.
- **`MediaKind::Gallery`**: Carrosséis de imagens ou documentos de apresentação multi-página desdobrados em jobs filhos.
- **`MediaKind::Live`**: Transmissões ao vivo do LinkedIn Live.

---

## 4. Autenticação e Gestão de Sessão

### 4.1 Modo AnonymousAuth (Padrão)
- Utiliza endpoints de syndication e tags OpenGraph / Schema.org para posts públicos.
- Não envia credenciais para links acessíveis anonimamente.

### 4.2 Modo Netscape CookieJar (Autenticado)
- Utilizado para posts restritos a membros da rede, conexões de 1º grau ou conteúdos corporativos internos.
- **Cookies Gerenciados**: `li_at`, `JSESSIONID`, `bcookie`, `bscookie`.
- **Escopo Estrito**: `.linkedin.com`.

---

## 5. Fluxo de Resolução e Sandbox

```mermaid
flowchart TD
    A[URL LinkedIn] --> B{Match & Extração de URN/Slug}
    B -->|Post de Feed /posts/slug| C[Consultar API Voyager ou SSR Embed]
    B -->|Post por URN /feed/update| D[Consultar Endpoint de UGC/Activity]
    
    C --> E{Classificar Mídia}
    E -->|Vídeo MP4 / HLS| F[Montar ResolvedResource Video]
    E -->|Carrossel de Imagens| G[Montar ResolvedResource Gallery]
    E -->|Imagem Única| H[Montar ResolvedResource Image]
    E -->|Post Privado / Não Autorizado| I[Emitir ExtractError::AuthenticationRequired]
    E -->|DRM Protegido| J[Emitir ExtractError::UnsupportedDrm]
    
    F --> K[ResolvedResource]
    G --> K
    H --> K
```

### Execução de JavaScript Sandbox (QuickJS / JsSandbox)
- Utilizado para decodificar metadados de vídeo embutidos em payloads JSON-LD e scripts da página.

---

## 6. Formatos, Qualidades e DRM

### 6.1 Mapeamento de Formatos
- **MP4 HD**: `format_id`: `mp4-hd`, Extensão: `mp4`, Resolução: `1280x720` / `1920x1080`.
- **HLS Adaptive**: `format_id`: `hls-manifest`, Protocolo: `Protocol::Hls`.
- **Image HighRes**: `format_id`: `image-orig`, Extensão: `jpg`/`png`.

### 6.2 Política de DRM
- Streams protegidos emitem `ExtractError::UnsupportedDrm`.

---

## 7. Identidade Canônica

- **Plataforma**: `PlatformId::parse("linkedin")`
- **Extrator**: `ExtractorId::parse("linkedin")`
- **ContentId**: `post_<urn_id>`, `video_<id>`
- **CanonicalUrl**: `https://www.linkedin.com/feed/update/urn:li:activity:<urn_id>`

---

## 8. Erros Conhecidos e Mapeamento

| Condição Remota | Resposta / Código | Erro Savor | Ação |
|---|---|---|---|
| Post excluído | 404 Not Found | `ExtractError::NotFound` | Falha definitiva |
| Post restrito a login | 401 / 403 / Redirecionamento | `ExtractError::AuthenticationRequired` | Importar cookies Netscape |
| Rate Limit | 429 Too Many Requests | `ExtractError::RateLimited` | Aplicar backoff |

---

## 9. Fixtures e Testes

- `fixtures/extractors/linkedin/`:
  - `feed_video_post.json`: Post de vídeo público com stream MP4 e manifesto HLS.
  - `feed_gallery_document.json`: Carrossel de imagens multi-slide.
  - `error_auth_required.json`: Erro de conteúdo restrito.

---

## 10. Critérios de Aceite

1. `docs/extractors/linkedin.md` existe e passa nos testes de `extractor_specs_test.rs`.
2. Matching de posts por slug, URN e vídeos ao vivo.
3. Resolução offline de fixtures para golden resource.
4. Download de vídeos MP4/HLS e carrosséis.
5. Scoping estrito de cookies e maturidade stable.
