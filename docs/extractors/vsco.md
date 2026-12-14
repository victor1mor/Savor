# Extractor Spec: VSCO

Documento de especificação técnica formal do extrator nativo do VSCO para o Savor, em conformidade com o template soberano `31_TEMPLATE_DE_EXTRACTOR.md` e o roadmap `30_ROADMAP_100_SITES.md`.

---

## 1. Identidade

- **ID do Extrator**: `vsco`
- **Plataforma**: `VSCO`
- **Domínios Oficiais Suportados**:
  - `vsco.co`
  - `www.vsco.co`
  - `image.vsco.co`
  - `video.vsco.co`
- **Responsável**: Equipe Core Savor
- **Versão do Contrato**: `v1`
- **Estado de Maturidade**: `stable` (especificado, implementado, integrado e validado nas sessões S0370, S0371 e S0372)

---

## 2. URLs Suportadas e Normalização

| Tipo de Recurso | Padrão / Expressão Regular | Exemplo Sanitizado | Resultado Esperado |
|---|---|---|---|
| Imagem / Vídeo / Post | `^https?://(?:www\.)?vsco\.co/([^/]+)/media/([a-zA-Z0-9]+)(?:\?.*)?$` | `https://vsco.co/username/media/660000000000000000000000` | `MediaKind::Image` / `MediaKind::Video` (Foto original sem compressão destrutiva ou vídeo MP4) |
| Perfil / Galeria de Criador | `^https?://(?:www\.)?vsco\.co/([^/]+)/?(?:gallery|images)?/?(?:\?.*)?$` | `https://vsco.co/username` | `MediaKind::Channel` (Feed paginado de fotos do fotógrafo) |
| Journal / Coleção | `^https?://(?:www\.)?vsco\.co/([^/]+)/journal/([a-zA-Z0-9_-]+)(?:\?.*)?$` | `https://vsco.co/username/journal/trip-to-japan` | `MediaKind::Gallery` (Galeria de fotos do journal) |

### Regras de Normalização Canônica
1. **Normalização de URL Canônica**: URLs no formato `vsco.co/<user>/media/<id>` são canônicas.
2. **Descarte de Parâmetros de Compartilhamento**: Parâmetros como `share=xxx`, `utm_source` são descartados.

---

## 3. Tipos de Recurso

- **`MediaKind::Image`**: Fotos em qualidade máxima original (JPEG, DNG) com metadados de preset e câmera preservados.
- **`MediaKind::Video`**: Vídeos do VSCO com streams progressivos diretos MP4 ou manifestos HLS adaptativos.
- **`MediaKind::Gallery`**: Coleções e journals temáticos.
- **`MediaKind::Channel`**: Grade de fotos do perfil.

---

## 4. Autenticação e Gestão de Sessão

### 4.1 Modo AnonymousAuth (Padrão)
- Utiliza a API pública do VSCO (`/api/3.0/medias/<id>`, `__PRELOADED_STATE__` SSR).
- Suporta client tokens anônimos públicos.

### 4.2 Modo Netscape CookieJar (Autenticado)
- Utilizado para conteúdos de membros VSCO Pro/Plus ou coleções fechadas.
- **Cookies Gerenciados**: `vs`, `vsco_session`, `auth_token`.
- **Escopo Estrito**: `.vsco.co`.

---

## 5. Fluxo de Resolução e Sandbox

```mermaid
flowchart TD
    A[URL VSCO] --> B{Match & Classificação}
    B -->|Mídia /media/id| C[Consultar API v3 ou SSR __PRELOADED_STATE__]
    B -->|Perfil de Usuário| D[Consultar Feed de Imagens da Galeria]
    B -->|Journal| E[Consultar Itens do Journal]
    
    C --> F{Classificar Mídia}
    F -->|Imagem| G[Montar ResolvedResource Image com URL Original]
    F -->|Vídeo| H[Montar ResolvedResource Video MP4]
    F -->|Não Encontrado / 404| I[Emitir ExtractError::NotFound]
    
    G --> J[ResolvedResource]
    H --> J
```

### Execução de JavaScript Sandbox (QuickJS / JsSandbox)
- Utilizado para avaliar objetos `__PRELOADED_STATE__` na página HTML.

---

## 6. Formatos, Qualidades e DRM

### 6.1 Mapeamento de Formatos
- **Direct Image Full Quality**: `format_id`: `image-full`, Extensão: `jpg`, Protocolo: `Protocol::Direct`.
- **Direct Video MP4**: `format_id`: `video-mp4`, Extensão: `mp4`, Protocolo: `Protocol::Direct`.

### 6.2 Política de DRM
- Streams protegidos emitem `ExtractError::UnsupportedDrm`.

---

## 7. Identidade Canônica

- **Plataforma**: `PlatformId::parse("vsco")`
- **Extrator**: `ExtractorId::parse("vsco")`
- **ContentId**: `media_<id>`, `user_<username>`, `journal_<id>`
- **CanonicalUrl**: `https://vsco.co/<user>/media/<id>`

---

## 8. Erros Conhecidos e Mapeamento

| Condição Remota | Resposta / Código | Erro Savor | Ação |
|---|---|---|---|
| Mídia excluída | 404 Not Found | `ExtractError::NotFound` | Falha definitiva |
| Perfil privado | 403 Forbidden | `ExtractError::AuthenticationRequired` | Importar cookies Netscape |
| Rate Limit | 429 Too Many Requests | `ExtractError::RateLimited` | Aplicar backoff |

---

## 9. Fixtures e Testes

- `fixtures/extractors/vsco/`:
  - `media_photo_full_quality.json`: Foto individual com metadados EXIF e preset.
  - `media_video_mp4.json`: Post com vídeo nativo.
  - `user_gallery_feed.json`: Galeria de fotos de perfil.
  - `error_not_found.json`: Erro 404.

---

## 10. Critérios de Aceite

1. `docs/extractors/vsco.md` existe e passa nos testes de `extractor_specs_test.rs`.
2. Matching de mídias, perfis e journals.
3. Resolução offline de fixtures para golden resource.
4. Download de fotos originais e vídeos.
5. Scoping estrito de cookies e maturidade stable.
