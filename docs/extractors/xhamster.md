# Extractor Spec: xHamster

Documento de especificação técnica formal do extrator nativo do xHamster para o Savor, em conformidade com o template soberano `31_TEMPLATE_DE_EXTRACTOR.md` e o roadmap `30_ROADMAP_100_SITES.md`.

---

## 1. Identidade

- **ID do Extrator**: `xhamster`
- **Plataforma**: `xHamster`
- **Domínios Oficiais Suportados**:
  - `xhamster.com`
  - `www.xhamster.com`
  - `xhamster.desi`
  - `xhamster1.desi`
  - `xhwide.com`
- **Responsável**: Equipe Core Savor
- **Versão do Contrato**: `v1`
- **Estado de Maturidade**: `stable` (especificado, implementado, integrado e validado nas sessões S0445, S0446 e S0447)

---

## 2. URLs Suportadas e Normalização

| Tipo de Recurso | Padrão / Expressão Regular | Exemplo Sanitizado | Resultado Esperado |
|---|---|---|---|
| Vídeo por Slug / ID | `^https?://(?:www\.)?xhamster\.(?:com|desi)/videos/([^/?#]+)-([a-zA-Z0-9]+)(?:\?.*)?$` | `https://xhamster.com/videos/sample-title-xh12345` | `MediaKind::Video` (Vídeo com manifestos HLS adaptativos e MP4 progressivo) |
| Vídeo por Embed | `^https?://(?:www\.)?xhamster\.(?:com|desi)/xembed\.php\?video=([a-zA-Z0-9]+)(?:\?.*)?$` | `https://xhamster.com/xembed.php?video=xh12345` | `MediaKind::Video` |
| Galeria de Fotos | `^https?://(?:www\.)?xhamster\.(?:com|desi)/photos/gallery/([^/?#]+)-([0-9]+)(?:\?.*)?$` | `https://xhamster.com/photos/gallery/album-title-123456` | `MediaKind::Gallery` (Galeria de fotos) |

### Regras de Normalização Canônica
1. **Normalização de Domínio**: Espelhos regionais (`.desi`, etc.) são normalizados para `xhamster.com`.
2. **Descarte de Parâmetros**: Parâmetros de busca e tracking são removidos.

---

## 3. Tipos de Recurso

- **`MediaKind::Video`**: Vídeos em múltiplas resoluções (240p, 480p, 720p, 1080p, 4K) via manifestos HLS adaptativos e streams MP4.
- **`MediaKind::Gallery`**: Galerias de fotos.

---

## 4. Autenticação e Gestão de Sessão

### 4.1 Modo AnonymousAuth (Padrão)
- Utiliza dados de hidratação SSR (`window.initials`, `xplayer`).
- Opera sem login para conteúdo aberto.

### 4.2 Modo Netscape CookieJar (Autenticado)
- Utilizado para vídeos restritos a assinantes Premium ou conteúdos com idade confirmada.
- **Cookies Gerenciados**: `xh_session`, `user_id`.
- **Escopo Estrito**: `.xhamster.com`.

---

## 5. Fluxo de Resolução e Sandbox

```mermaid
flowchart TD
    A[URL xHamster] --> B{Match & Obter HTML}
    B --> C[Executar Sandbox JS para decodificar window.initials / xplayer]
    C --> D{Classificar Formatos}
    D -->|Manifesto HLS / MP4| E[Montar ResolvedResource Video]
    D -->|Galeria de Fotos| F[Montar ResolvedResource Gallery]
    D -->|Não Encontrado / 404| G[Emitir ExtractError::NotFound]
    
    E --> H[ResolvedResource]
    F --> H
```

### Execução de JavaScript Sandbox (QuickJS / JsSandbox)
- Utilizado para avaliar objetos `window.initials` e descompactar fontes de vídeo do `xplayer`.

---

## 6. Formatos, Qualidades e DRM

### 6.1 Mapeamento de Formatos
- **HLS Adaptive**: `format_id`: `hls-manifest`, Protocolo: `Protocol::Hls`.
- **Direct MP4 HD**: `format_id`: `mp4-720p`, Extensão: `mp4`, Protocolo: `Protocol::Direct`.

### 6.2 Política de DRM
- Streams protegidos emitem `ExtractError::UnsupportedDrm`.

---

## 7. Identidade Canônica

- **Plataforma**: `PlatformId::parse("xhamster")`
- **Extrator**: `ExtractorId::parse("xhamster")`
- **ContentId**: `video_<id>`, `gallery_<id>`
- **CanonicalUrl**: `https://xhamster.com/videos/<slug>-<id>`

---

## 8. Erros Conhecidos e Mapeamento

| Condição Remota | Resposta / Código | Erro Savor | Ação |
|---|---|---|---|
| Vídeo inexistente | 404 Not Found | `ExtractError::NotFound` | Falha definitiva |
| Vídeo Premium exclusivo | 403 Forbidden | `ExtractError::AuthenticationRequired` | Importar cookies Netscape |
| Rate Limit | 429 Too Many Requests | `ExtractError::RateLimited` | Aplicar backoff |

---

## 9. Fixtures e Testes

- `fixtures/extractors/xhamster/`:
  - `video_initials_hls_mp4.json`: Vídeo com dados do xplayer, manifesto HLS e MP4 1080p.
  - `gallery_photos.json`: Galeria com lista de fotos.
  - `error_not_found.json`: Erro 404.

---

## 10. Critérios de Aceite

1. `docs/extractors/xhamster.md` existe e passa nos testes de `extractor_specs_test.rs`.
2. Matching de links de vídeos, embeds e galerias.
3. Resolução offline de fixtures para golden resource.
4. Download direto de MP4 e HLS.
5. Scoping estrito de cookies e maturidade stable.
