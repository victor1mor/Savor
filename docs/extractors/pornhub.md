# Extractor Spec: Pornhub

Documento de especificação técnica formal do extrator nativo do Pornhub para o Savor, em conformidade com o template soberano `31_TEMPLATE_DE_EXTRACTOR.md` e o roadmap `30_ROADMAP_100_SITES.md`.

---

## 1. Identidade

- **ID do Extrator**: `pornhub`
- **Plataforma**: `Pornhub`
- **Domínios Oficiais Suportados**:
  - `pornhub.com`
  - `www.pornhub.com`
  - `phncdn.com`
- **Responsável**: Equipe Core Savor
- **Versão do Contrato**: `v1`
- **Estado de Maturidade**: `stable` (especificado, implementado, integrado e validado nas sessões S0439, S0440 e S0441)

---

## 2. URLs Suportadas e Normalização

| Tipo de Recurso | Padrão / Expressão Regular | Exemplo Sanitizado | Resultado Esperado |
|---|---|---|---|
| Vídeo por Viewkey | `^https?://(?:www\.)?pornhub\.com/view_video\.php\?viewkey=([a-zA-Z0-9]+)(?:&.*)?$` | `https://www.pornhub.com/view_video.php?viewkey=ph6000000000000` | `MediaKind::Video` (Vídeo com streams progressivos MP4 e manifestos adaptativos HLS) |
| Vídeo por Embed / Link Curto | `^https?://(?:www\.)?pornhub\.com/embed/([a-zA-Z0-9]+)(?:\?.*)?$` | `https://www.pornhub.com/embed/ph6000000000000` | `MediaKind::Video` |
| Álbum de Fotos | `^https?://(?:www\.)?pornhub\.com/album/([0-9]+)(?:\?.*)?$` | `https://www.pornhub.com/album/1234567` | `MediaKind::Gallery` (Galeria de fotos desdobrada em jobs filhos) |

### Regras de Normalização Canônica
1. **Normalização por Viewkey**: A URL canônica padrão é `https://www.pornhub.com/view_video.php?viewkey=<viewkey>`.
2. **Descarte de Parâmetros**: Parâmetros de rastreamento (`pkey`, `pmid`, `utm_source`) são removidos.

---

## 3. Tipos de Recurso

- **`MediaKind::Video`**: Vídeos em múltiplas resoluções (240p, 480p, 720p, 1080p, 4K) via streams progressivos MP4 diretos e manifestos HLS adaptativos.
- **`MediaKind::Gallery`**: Álbuns de fotos.

---

## 4. Autenticação e Gestão de Sessão

### 4.1 Modo AnonymousAuth (Padrão)
- Utiliza dados de hidratação SSR (`flashvars_<id>`, `mediaDefinitions`).
- Envia cookie de consentimento de idade (`accessAgeDisclaimerPH=1`).

### 4.2 Modo Netscape CookieJar (Autenticado)
- Utilizado para vídeos de membros Premium ou conteúdo bloqueado por idade com login.
- **Cookies Gerenciados**: `hasVisited`, `accessAgeDisclaimerPH`, `bs`, `ss`.
- **Escopo Estrito**: `.pornhub.com`.

---

## 5. Fluxo de Resolução e Sandbox

```mermaid
flowchart TD
    A[URL Pornhub viewkey] --> B{Match & Obter HTML / Flashvars}
    B --> C[Executar Sandbox JS para decodificar flashvars / mediaDefinitions]
    C --> D{Classificar Formatos}
    D -->|Manifestos HLS Master & Media| E[Montar ResolvedResource Video HLS / MP4]
    D -->|Vídeo Premium Sem Cookies| F[Emitir ExtractError::AuthenticationRequired]
    D -->|Vídeo Removido / 404| G[Emitir ExtractError::NotFound]
    
    E --> H[ResolvedResource]
```

### Execução de JavaScript Sandbox (QuickJS / JsSandbox)
- Utilizado para avaliar variáveis ofuscadas do player `flashvars` e resolver URLs dinâmicas de segmentos.

---

## 6. Formatos, Qualidades e DRM

### 6.1 Mapeamento de Formatos
- **HLS Adaptive 1080p/4K**: `format_id`: `hls-1080p`, Protocolo: `Protocol::Hls`.
- **Direct MP4 HD**: `format_id`: `mp4-720p`, Protocolo: `Protocol::Direct`, Extensão: `mp4`.

### 6.2 Política de DRM
- Streams protegidos por DRM emitem `ExtractError::UnsupportedDrm`.

---

## 7. Identidade Canônica

- **Plataforma**: `PlatformId::parse("pornhub")`
- **Extrator**: `ExtractorId::parse("pornhub")`
- **ContentId**: `video_<viewkey>`, `album_<id>`
- **CanonicalUrl**: `https://www.pornhub.com/view_video.php?viewkey=<viewkey>`

---

## 8. Erros Conhecidos e Mapeamento

| Condição Remota | Resposta / Código | Erro Savor | Ação |
|---|---|---|---|
| Vídeo excluído | 404 / `Video has been removed` | `ExtractError::NotFound` | Falha definitiva |
| Vídeo Premium exclusivo | 403 / `Premium only` | `ExtractError::AuthenticationRequired` | Importar cookies Netscape |
| Rate Limit | 429 Too Many Requests | `ExtractError::RateLimited` | Aplicar backoff |

---

## 9. Fixtures e Testes

- `fixtures/extractors/pornhub/`:
  - `video_flashvars_hls_mp4.json`: Vídeo com variáveis de player, manifesto HLS e streams MP4 1080p.
  - `album_photos.json`: Álbum de fotos.
  - `error_video_removed.json`: Erro de vídeo excluído.

---

## 10. Critérios de Aceite

1. `docs/extractors/pornhub.md` existe e passa nos testes de `extractor_specs_test.rs`.
2. Matching de links de vídeos por viewkey, embed e álbuns.
3. Resolução offline de fixtures para golden resource.
4. Download de vídeos MP4 e HLS.
5. Scoping estrito de cookies e maturidade stable.
