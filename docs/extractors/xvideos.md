# Extractor Spec: XVideos

Documento de especificação técnica formal do extrator nativo do XVideos para o Savor, em conformidade com o template soberano `31_TEMPLATE_DE_EXTRACTOR.md` e o roadmap `30_ROADMAP_100_SITES.md`.

---

## 1. Identidade

- **ID do Extrator**: `xvideos`
- **Plataforma**: `XVideos`
- **Domínios Oficiais Suportados**:
  - `xvideos.com`
  - `www.xvideos.com`
  - `xvideos.red`
- **Responsável**: Equipe Core Savor
- **Versão do Contrato**: `v1`
- **Estado de Maturidade**: `stable` (especificado, implementado, integrado e validado nas sessões S0442, S0443 e S0444)

---

## 2. URLs Suportadas e Normalização

| Tipo de Recurso | Padrão / Expressão Regular | Exemplo Sanitizado | Resultado Esperado |
|---|---|---|---|
| Vídeo por ID / Slug | `^https?://(?:www\.)?xvideos\.(?:com|red)/video([0-9]+)(?:/[^/?#]+)?(?:\?.*)?$` | `https://www.xvideos.com/video12345678/example_title` | `MediaKind::Video` (Vídeo com streams progressivos MP4 HD/Low e manifesto HLS) |
| Vídeo por Embed | `^https?://(?:www\.)?xvideos\.(?:com|red)/embedframe/([0-9]+)(?:\?.*)?$` | `https://www.xvideos.com/embedframe/12345678` | `MediaKind::Video` |

### Regras de Normalização Canônica
1. **Normalização Canônica**: A URL canônica segue o formato `https://www.xvideos.com/video<id>/<slug>`.
2. **Descarte de Parâmetros**: Parâmetros de busca e tracking são removidos.

---

## 3. Tipos de Recurso

- **`MediaKind::Video`**: Vídeos com streams progressivos MP4 (High 1080p/720p, Low 360p) e manifestos HLS adaptativos.

---

## 4. Autenticação e Gestão de Sessão

### 4.1 Modo AnonymousAuth (Padrão)
- Utiliza scripts de player inline na página HTML (`html5player.setVideoUrlHigh`, `setVideoHLS`).
- Opera sem login para vídeos públicos.

### 4.2 Modo Netscape CookieJar (Autenticado)
- Utilizado para vídeos privados ou marcados como favoritos.
- **Cookies Gerenciados**: `session_token`, `user_id`.
- **Escopo Estrito**: `.xvideos.com`.

---

## 5. Fluxo de Resolução e Sandbox

```mermaid
flowchart TD
    A[URL XVideos video/id] --> B{Match & Obter HTML}
    B --> C[Executar Sandbox JS para decodificar html5player URLs]
    C --> D{Classificar Formatos}
    D -->|Streams MP4 High / Low & HLS| E[Montar ResolvedResource Video]
    D -->|Vídeo Excluído / 404| F[Emitir ExtractError::NotFound]
    
    E --> G[ResolvedResource]
```

### Execução de JavaScript Sandbox (QuickJS / JsSandbox)
- Utilizado para processar scripts dinâmicos de inicialização do player `html5player`.

---

## 6. Formatos, Qualidades e DRM

### 6.1 Mapeamento de Formatos
- **Direct MP4 High**: `format_id`: `mp4-high`, Extensão: `mp4`, Protocolo: `Protocol::Direct`.
- **Direct MP4 Low**: `format_id`: `mp4-low`, Extensão: `mp4`, Protocolo: `Protocol::Direct`.
- **HLS Adaptive**: `format_id`: `hls-manifest`, Protocolo: `Protocol::Hls`.

### 6.2 Política de DRM
- Streams protegidos emitem `ExtractError::UnsupportedDrm`.

---

## 7. Identidade Canônica

- **Plataforma**: `PlatformId::parse("xvideos")`
- **Extrator**: `ExtractorId::parse("xvideos")`
- **ContentId**: `video_<id>`
- **CanonicalUrl**: `https://www.xvideos.com/video<id>/`

---

## 8. Erros Conhecidos e Mapeamento

| Condição Remota | Resposta / Código | Erro Savor | Ação |
|---|---|---|---|
| Vídeo inexistente | 404 Not Found | `ExtractError::NotFound` | Falha definitiva |
| Vídeo privado | 403 Forbidden | `ExtractError::AuthenticationRequired` | Importar cookies Netscape |
| Rate Limit | 429 Too Many Requests | `ExtractError::RateLimited` | Aplicar backoff |

---

## 9. Fixtures e Testes

- `fixtures/extractors/xvideos/`:
  - `video_html5player_urls.json`: Vídeo com URLs High, Low e HLS extraídas do player.
  - `error_not_found.json`: Erro 404.

---

## 10. Critérios de Aceite

1. `docs/extractors/xvideos.md` existe e passa nos testes de `extractor_specs_test.rs`.
2. Matching de URLs de vídeo e embed.
3. Resolução offline de fixtures para golden resource.
4. Download direto de MP4 e HLS.
5. Scoping estrito de cookies e maturidade stable.
