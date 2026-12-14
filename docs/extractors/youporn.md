# Extractor Spec: YouPorn

Documento de especificação técnica formal do extrator nativo do YouPorn para o Savor, em conformidade com o template soberano `31_TEMPLATE_DE_EXTRACTOR.md` e o roadmap `30_ROADMAP_100_SITES.md`.

---

## 1. Identidade

- **ID do Extrator**: `youporn`
- **Plataforma**: `YouPorn`
- **Domínios Oficiais Suportados**:
  - `youporn.com`
  - `www.youporn.com`
  - `embed.youporn.com`
- **Responsável**: Equipe Core Savor
- **Versão do Contrato**: `v1`
- **Estado de Maturidade**: `stable` (especificado, implementado, integrado e validado nas sessões S0451, S0452 e S0453)

---

## 2. URLs Suportadas e Normalização

| Tipo de Recurso | Padrão / Expressão Regular | Exemplo Sanitizado | Resultado Esperado |
|---|---|---|---|
| Vídeo por ID / Slug | `^https?://(?:www\.)?youporn\.com/watch/([0-9]+)(?:/[^/?#]+)?(?:\?.*)?$` | `https://www.youporn.com/watch/12345678/example-title/` | `MediaKind::Video` (Vídeo com manifestos HLS adaptativos e streams progressivos MP4) |
| Vídeo por Embed | `^https?://(?:embed\.)?youporn\.com/embed/([0-9]+)(?:\?.*)?$` | `https://embed.youporn.com/embed/12345678` | `MediaKind::Video` |

### Regras de Normalização Canônica
1. **Normalização Canônica**: A URL canônica segue o formato `https://www.youporn.com/watch/<id>/`.
2. **Descarte de Parâmetros**: Parâmetros de contexto e tracking são removidos.

---

## 3. Tipos de Recurso

- **`MediaKind::Video`**: Vídeos com manifestos HLS adaptativos e streams progressivos MP4 (1080p, 720p, 480p).

---

## 4. Autenticação e Gestão de Sessão

### 4.1 Modo AnonymousAuth (Padrão)
- Utiliza dados do player SSR (`mediaDefinitions`, `page_params`).
- Envia cookie de consentimento de idade (`age_verified=1`).

### 4.2 Modo Netscape CookieJar (Autenticado)
- Utilizado para vídeos Premium ou conteúdo sob restrição de conta.
- **Cookies Gerenciados**: `session_token`, `age_verified`.
- **Escopo Estrito**: `.youporn.com`.

---

## 5. Fluxo de Resolução e Sandbox

```mermaid
flowchart TD
    A[URL YouPorn watch/id] --> B{Match & Obter HTML}
    B --> C[Executar Sandbox JS para decodificar mediaDefinitions]
    C --> D{Classificar Formatos}
    D -->|HLS / MP4 Streams| E[Montar ResolvedResource Video]
    D -->|Vídeo Removido / 404| F[Emitir ExtractError::NotFound]
    
    E --> G[ResolvedResource]
```

### Execução de JavaScript Sandbox (QuickJS / JsSandbox)
- Utilizado para processar configurações do player de vídeo.

---

## 6. Formatos, Qualidades e DRM

### 6.1 Mapeamento de Formatos
- **HLS Adaptive**: `format_id`: `hls-manifest`, Protocolo: `Protocol::Hls`.
- **Direct MP4 HD**: `format_id`: `mp4-1080p`, Extensão: `mp4`, Protocolo: `Protocol::Direct`.

### 6.2 Política de DRM
- Streams protegidos emitem `ExtractError::UnsupportedDrm`.

---

## 7. Identidade Canônica

- **Plataforma**: `PlatformId::parse("youporn")`
- **Extrator**: `ExtractorId::parse("youporn")`
- **ContentId**: `video_<id>`
- **CanonicalUrl**: `https://www.youporn.com/watch/<id>/`

---

## 8. Erros Conhecidos e Mapeamento

| Condição Remota | Resposta / Código | Erro Savor | Ação |
|---|---|---|---|
| Vídeo inexistente | 404 Not Found | `ExtractError::NotFound` | Falha definitiva |
| Vídeo Premium exclusivo | 403 Forbidden | `ExtractError::AuthenticationRequired` | Importar cookies Netscape |
| Rate Limit | 429 Too Many Requests | `ExtractError::RateLimited` | Aplicar backoff |

---

## 9. Fixtures e Testes

- `fixtures/extractors/youporn/`:
  - `video_media_definitions.json`: Vídeo com mediaDefinitions, streams MP4 1080p e manifesto HLS.
  - `error_not_found.json`: Erro 404.

---

## 10. Critérios de Aceite

1. `docs/extractors/youporn.md` existe e passa nos testes de `extractor_specs_test.rs`.
2. Matching de links diretos e embed.
3. Resolução offline de fixtures para golden resource.
4. Download direto de MP4 e HLS.
5. Scoping estrito de cookies e maturidade stable.
