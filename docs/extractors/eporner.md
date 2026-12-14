# Extractor Spec: Eporner

Documento de especificação técnica formal do extrator nativo do Eporner para o Savor, em conformidade com o template soberano `31_TEMPLATE_DE_EXTRACTOR.md` e o roadmap `30_ROADMAP_100_SITES.md`.

---

## 1. Identidade

- **ID do Extrator**: `eporner`
- **Plataforma**: `Eporner`
- **Domínios Oficiais Suportados**:
  - `eporner.com`
  - `www.eporner.com`
- **Responsável**: Equipe Core Savor
- **Versão do Contrato**: `v1`
- **Estado de Maturidade**: `stable` (especificado, implementado, integrado e validado nas sessões S0457, S0458 e S0459)

---

## 2. URLs Suportadas e Normalização

| Tipo de Recurso | Padrão / Expressão Regular | Exemplo Sanitizado | Resultado Esperado |
|---|---|---|---|
| Vídeo por ID / Slug | `^https?://(?:www\.)?eporner\.com/video-([a-zA-Z0-9]+)(?:/[^/?#]+)?(?:\?.*)?$` | `https://www.eporner.com/video-abc12345/example-title/` | `MediaKind::Video` (Vídeo com streams progressivos MP4 diretos 1080p, 1440p, 4K) |
| Vídeo por Embed | `^https?://(?:www\.)?eporner\.com/embed/([a-zA-Z0-9]+)(?:\?.*)?$` | `https://www.eporner.com/embed/abc12345/` | `MediaKind::Video` |

### Regras de Normalização Canônica
1. **Normalização Canônica**: A URL canônica segue o formato `https://www.eporner.com/video-<id>/`.
2. **Descarte de Parâmetros**: Parâmetros de tracking e busca são removidos.

---

## 3. Tipos de Recurso

- **`MediaKind::Video`**: Vídeos de alta definição com streams progressivos diretos MP4 em resoluções 4K, 1440p (2K), 1080p, 720p, 480p.

---

## 4. Autenticação e Gestão de Sessão

### 4.1 Modo AnonymousAuth (Padrão)
- Utiliza a API REST pública do Eporner (`/api/v2/video/id/`, JSON endpoints) e dados SSR.
- Opera sem login para vídeos abertos.

### 4.2 Modo Netscape CookieJar (Autenticado)
- Utilizado para vídeos privados ou favoritos.
- **Cookies Gerenciados**: `eporner_session`, `user_token`.
- **Escopo Estrito**: `.eporner.com`.

---

## 5. Fluxo de Resolução e Sandbox

```mermaid
flowchart TD
    A[URL Eporner video-id] --> B{Match & Consulta API / SSR}
    B --> C[Consultar /api/v2/video/id/ ou HTML de Player]
    C --> D{Classificar Formatos}
    D -->|Streams MP4 4K / 2K / 1080p| E[Montar ResolvedResource Video]
    D -->|Vídeo Não Encontrado / 404| F[Emitir ExtractError::NotFound]
    
    E --> G[ResolvedResource]
```

### Execução de JavaScript Sandbox (QuickJS / JsSandbox)
- Utilizado para decodificar URLs dinâmicas do player quando necessário.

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

- **Plataforma**: `PlatformId::parse("eporner")`
- **Extrator**: `ExtractorId::parse("eporner")`
- **ContentId**: `video_<id>`
- **CanonicalUrl**: `https://www.eporner.com/video-<id>/`

---

## 8. Erros Conhecidos e Mapeamento

| Condição Remota | Resposta / Código | Erro Savor | Ação |
|---|---|---|---|
| Vídeo inexistente | 404 Not Found | `ExtractError::NotFound` | Falha definitiva |
| Vídeo restrito | 403 Forbidden | `ExtractError::AuthenticationRequired` | Importar cookies Netscape |
| Rate Limit | 429 Too Many Requests | `ExtractError::RateLimited` | Aplicar backoff |

---

## 9. Fixtures e Testes

- `fixtures/extractors/eporner/`:
  - `video_api_4k_1080p.json`: Resposta da API com streams 4K, 1080p, 720p e metadados.
  - `error_not_found.json`: Erro 404.

---

## 10. Critérios de Aceite

1. `docs/extractors/eporner.md` existe e passa nos testes de `extractor_specs_test.rs`.
2. Matching de links diretos e embed.
3. Resolução offline de fixtures para golden resource.
4. Download direto de MP4 até 4K.
5. Scoping estrito de cookies e maturidade stable.
