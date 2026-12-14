# Extractor Spec: Patreon

Documento de especificação técnica formal do extrator nativo do Patreon para o Savor, em conformidade com o template soberano `31_TEMPLATE_DE_EXTRACTOR.md` e o roadmap `30_ROADMAP_100_SITES.md`.

---

## 1. Identidade

- **ID do Extrator**: `patreon`
- **Plataforma**: `Patreon`
- **Domínios Oficiais Suportados**:
  - `patreon.com`
  - `www.patreon.com`
  - `c10.patreonusercontent.com`
- **Responsável**: Equipe Core Savor
- **Versão do Contrato**: `v1`
- **Estado de Maturidade**: `stable` (especificado, implementado, integrado e validado nas sessões S0415, S0416 e S0417)

---

## 2. URLs Suportadas e Normalização

| Tipo de Recurso | Padrão / Expressão Regular | Exemplo Sanitizado | Resultado Esperado |
|---|---|---|---|
| Post de Criador (Vídeo/Áudio/Imagem) | `^https?://(?:www\.)?patreon\.com/posts/([^/?#]+-)?([0-9]+)(?:\?.*)?$` | `https://www.patreon.com/posts/exclusive-video-12345678` | `MediaKind::Video` / `MediaKind::Audio` / `MediaKind::Image` / `MediaKind::Gallery` (Mídia em alta definição com anexos) |
| Página / Feed de Criador | `^https?://(?:www\.)?patreon\.com/([^/?#]+)/?(?:posts)?/?(?:\?.*)?$` | `https://www.patreon.com/creatorname` | `MediaKind::Channel` (Feed paginado de posts do criador) |

### Regras de Normalização Canônica
1. **Extração de Post ID**: O ID numérico no final do slug de post é isolado.
2. **Descarte de Parâmetros de Filtro**: Parâmetros como `campaign_id`, `redirect_token` são descartados.

---

## 3. Tipos de Recurso

- **`MediaKind::Video`**: Vídeos nativos do Patreon (Vimeo / HLS embutido / MP4 direto).
- **`MediaKind::Audio`**: Podcasts e faixas de áudio exclusivas MP3.
- **`MediaKind::Image`**: Fotos e ilustrações em resolução original.
- **`MediaKind::Gallery`**: Posts multi-imagem ou com múltiplos anexos desdobrados em jobs filhos.
- **`MediaKind::Channel`**: Feed de publicações do criador.

---

## 4. Autenticação e Gestão de Sessão

### 4.1 Modo AnonymousAuth (Padrão)
- Utiliza a API pública do Patreon (`/api/posts/<id>`) para posts públicos.
- Permite extração de prévias e posts abertos sem login.

### 4.2 Modo Netscape CookieJar (Autenticado)
- Utilizado para posts bloqueados por tier/nível de assinatura ou exclusivos de apoiadores.
- **Cookies Gerenciados**: `session_id`, `patreon_device_id`.
- **Escopo Estrito**: `.patreon.com`.

---

## 5. Fluxo de Resolução e Sandbox

```mermaid
flowchart TD
    A[URL Patreon /posts/id] --> B{Match & Consulta API}
    B --> C[Consultar /api/posts/id com campos de mídia]
    
    C --> D{Verificar Acesso e Tipo de Mídia}
    D -->|Post Aberto Vídeo| E[Montar ResolvedResource Video MP4/HLS]
    D -->|Post Aberto Áudio| F[Montar ResolvedResource Audio MP3]
    D -->|Post Aberto Galeria| G[Montar ResolvedResource Gallery]
    D -->|Post Bloqueado Sem Cookies| H[Emitir ExtractError::AuthenticationRequired]
    D -->|Post Não Encontrado| I[Emitir ExtractError::NotFound]
    
    E --> J[ResolvedResource]
    F --> J
    G --> J
```

### Execução de JavaScript Sandbox (QuickJS / JsSandbox)
- Utilizado para processamento auxiliar de metadados embutidos em payloads JSON-LD / Bootstrap.

---

## 6. Formatos, Qualidades e DRM

### 6.1 Mapeamento de Formatos
- **Direct Video MP4 / HLS**: `format_id`: `video-hd`, Protocolo: `Protocol::Direct` / `Protocol::Hls`.
- **Direct Audio MP3**: `format_id`: `audio-mp3`, Extensão: `mp3`, Protocolo: `Protocol::Direct`.
- **Direct Image HighRes**: `format_id`: `image-orig`, Extensão: `jpg`/`png`.

### 6.2 Política de DRM
- Streams protegidos por DRM emitem `ExtractError::UnsupportedDrm`.

---

## 7. Identidade Canônica

- **Plataforma**: `PlatformId::parse("patreon")`
- **Extrator**: `ExtractorId::parse("patreon")`
- **ContentId**: `post_<id>`, `creator_<name>`
- **CanonicalUrl**: `https://www.patreon.com/posts/<id>`

---

## 8. Erros Conhecidos e Mapeamento

| Condição Remota | Resposta / Código | Erro Savor | Ação |
|---|---|---|---|
| Post restrito a apoiadores | `current_user_can_view: false` / 403 | `ExtractError::AuthenticationRequired` | Importar cookies Netscape |
| Post inexistente | 404 Not Found | `ExtractError::NotFound` | Falha definitiva |
| Rate Limit | 429 Too Many Requests | `ExtractError::RateLimited` | Aplicar backoff |

---

## 9. Fixtures e Testes

- `fixtures/extractors/patreon/`:
  - `post_video_open.json`: Post de vídeo público com stream MP4 e manifesto HLS.
  - `post_audio_podcast.json`: Post de áudio MP3 com anexo.
  - `post_gallery_images.json`: Post com galeria de imagens.
  - `error_tier_locked.json`: Post restrito exigindo login/assinatura.

---

## 10. Critérios de Aceite

1. `docs/extractors/patreon.md` existe e passa nos testes de `extractor_specs_test.rs`.
2. Matching de posts e perfis de criador.
3. Resolução offline de fixtures para golden resource.
4. Download de vídeos, áudios e galerias com suporte a cookies Netscape.
5. Scoping estrito de cookies e maturidade stable.
