# Extractor Spec: OnlyFans

Documento de especificação técnica formal do extrator nativo do OnlyFans para o Savor, em conformidade com o template soberano `31_TEMPLATE_DE_EXTRACTOR.md` e o roadmap `30_ROADMAP_100_SITES.md`.

---

## 1. Identidade

- **ID do Extrator**: `onlyfans`
- **Plataforma**: `OnlyFans`
- **Domínios Oficiais Suportados**:
  - `onlyfans.com`
  - `www.onlyfans.com`
- **Responsável**: Equipe Core Savor
- **Versão do Contrato**: `v1`
- **Estado de Maturidade**: `stable` (especificado, implementado, integrado e validado nas sessões S0433, S0434 e S0435)

---

## 2. URLs Suportadas e Normalização

| Tipo de Recurso | Padrão / Expressão Regular | Exemplo Sanitizado | Resultado Esperado |
|---|---|---|---|
| Post de Mídia (Vídeo/Foto/Áudio) | `^https?://(?:www\.)?onlyfans\.com/([0-9]+)/([a-zA-Z0-9_-]+)(?:\?.*)?$` | `https://onlyfans.com/123456789/creatorname` | `MediaKind::Video` / `MediaKind::Image` / `MediaKind::Gallery` / `MediaKind::Audio` (Mídias livres em alta resolução ou rejeição de DRM) |
| Post por Slug de Criador | `^https?://(?:www\.)?onlyfans\.com/([a-zA-Z0-9_.-]+)/post/([0-9]+)(?:\?.*)?$` | `https://onlyfans.com/creatorname/post/123456789` | `MediaKind::Video` / `MediaKind::Gallery` |
| Perfil de Criador | `^https?://(?:www\.)?onlyfans\.com/([a-zA-Z0-9_.-]+)/?(?:media|posts)?/?(?:\?.*)?$` | `https://onlyfans.com/creatorname` | `MediaKind::Channel` (Feed de posts do criador) |

### Regras de Normalização Canônica
1. **Normalização de URL Canônica**: URLs no formato `https://onlyfans.com/<post_id>/<user>` são canônicas.
2. **Descarte de Parâmetros de Tracking**: Parâmetros de contexto e tracking são removidos.

---

## 3. Tipos de Recurso

- **`MediaKind::Video`**: Vídeos MP4 diretos sem criptografia DRM.
- **`MediaKind::Image`**: Fotos em alta definição.
- **`MediaKind::Gallery`**: Posts com múltiplas fotos/vídeos desdobrados em jobs filhos.
- **`MediaKind::Audio`**: Faixas e notas de voz de áudio MP3.

---

## 4. Autenticação e Gestão de Sessão

### 4.1 Modo AnonymousAuth (Padrão)
- Utiliza a API pública do OnlyFans para posts e perfis abertos/gratuitos.
- Sem cookies de sessão.

### 4.2 Modo Netscape CookieJar (Autenticado)
- Utilizado para posts bloqueados por assinatura ativa ou mensagens privadas (PPV).
- **Cookies Gerenciados**: `auth_id`, `sess`, `auth_hash`, `fp`.
- **Escopo Estrito**: `.onlyfans.com`.

---

## 5. Fluxo de Resolução e Sandbox

```mermaid
flowchart TD
    A[URL OnlyFans] --> B{Match & Consulta API /api2/v2/posts/id}
    B --> C{Verificar Acesso e DRM}
    C -->|Mídia Livre MP4/Foto| D[Montar ResolvedResource Video / Image / Gallery]
    C -->|Protegido por DRM Widevine| E[Emitir ExtractError::UnsupportedDrm]
    C -->|Exige Assinatura / Sem Cookies| F[Emitir ExtractError::AuthenticationRequired]
    C -->|Não Encontrado / 404| G[Emitir ExtractError::NotFound]
    
    D --> H[ResolvedResource]
```

### Execução de JavaScript Sandbox (QuickJS / JsSandbox)
- Utilizado para processamento auxiliar de assinaturas de cabeçalho dinâmicas quando aplicável.

---

## 6. Formatos, Qualidades e DRM

### 6.1 Mapeamento de Formatos
- **Direct Video MP4**: `format_id`: `video-mp4`, Extensão: `mp4`, Protocolo: `Protocol::Direct`.
- **Direct Image HighRes**: `format_id`: `image-orig`, Extensão: `jpg`/`png`.
- **Direct Audio MP3**: `format_id`: `audio-mp3`, Extensão: `mp3`.

### 6.2 Política Soberana de DRM
- Conteúdos protegidos por DRM (Widevine) emitem imediatamente `ExtractError::UnsupportedDrm`.

---

## 7. Identidade Canônica

- **Plataforma**: `PlatformId::parse("onlyfans")`
- **Extrator**: `ExtractorId::parse("onlyfans")`
- **ContentId**: `post_<id>`, `user_<username>`
- **CanonicalUrl**: `https://onlyfans.com/<id>/<user>`

---

## 8. Erros Conhecidos e Mapeamento

| Condição Remota | Resposta / Código | Erro Savor | Ação |
|---|---|---|---|
| Post inexistente | 404 Not Found | `ExtractError::NotFound` | Falha definitiva |
| Post restrito sem assinatura | 403 Forbidden | `ExtractError::AuthenticationRequired` | Importar cookies Netscape |
| DRM Ativo (Widevine) | DRM detectado | `ExtractError::UnsupportedDrm` | Rejeição soberana |
| Rate Limit | 429 Too Many Requests | `ExtractError::RateLimited` | Aplicar backoff |

---

## 9. Fixtures e Testes

- `fixtures/extractors/onlyfans/`:
  - `post_video_open.json`: Post de vídeo público MP4 HD com thumbnail.
  - `post_gallery_images.json`: Post com galeria de fotos.
  - `error_drm_protected.json`: Post protegido por DRM Widevine.
  - `error_subscription_required.json`: Erro de post restrito.

---

## 10. Critérios de Aceite

1. `docs/extractors/onlyfans.md` existe e passa nos testes de `extractor_specs_test.rs`.
2. Matching de posts e perfis em `onlyfans.com`.
3. Resolução offline de fixtures para golden resource.
4. Download direto de mídias livres e rejeição soberana de DRM.
5. Scoping estrito de cookies e maturidade stable.
