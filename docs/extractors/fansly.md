# Extractor Spec: Fansly

Documento de especificação técnica formal do extrator nativo do Fansly para o Savor, em conformidade com o template soberano `31_TEMPLATE_DE_EXTRACTOR.md` e o roadmap `30_ROADMAP_100_SITES.md`.

---

## 1. Identidade

- **ID do Extrator**: `fansly`
- **Plataforma**: `Fansly`
- **Domínios Oficiais Suportados**:
  - `fansly.com`
  - `www.fansly.com`
- **Responsável**: Equipe Core Savor
- **Versão do Contrato**: `v1`
- **Estado de Maturidade**: `stable` (especificado, implementado, integrado e validado nas sessões S0436, S0437 e S0438)

---

## 2. URLs Suportadas e Normalização

| Tipo de Recurso | Padrão / Expressão Regular | Exemplo Sanitizado | Resultado Esperado |
|---|---|---|---|
| Post de Mídia (Vídeo/Foto/Áudio) | `^https?://(?:www\.)?fansly\.com/post/([0-9]+)(?:\?.*)?$` | `https://fansly.com/post/123456789012345678` | `MediaKind::Video` / `MediaKind::Image` / `MediaKind::Gallery` / `MediaKind::Audio` (Mídias livres em alta resolução ou rejeição de DRM) |
| Perfil de Criador | `^https?://(?:www\.)?fansly\.com/([a-zA-Z0-9_.-]+)/?(?:media|posts)?/?(?:\?.*)?$` | `https://fansly.com/creatorname` | `MediaKind::Channel` (Feed paginado de posts do criador) |

### Regras de Normalização Canônica
1. **Normalização de URL Canônica**: URLs `fansly.com/post/<id>` são canônicas.
2. **Descarte de Parâmetros de Tracking**: Parâmetros de contexto e tracking são removidos.

---

## 3. Tipos de Recurso

- **`MediaKind::Video`**: Vídeos MP4 diretos e manifestos HLS adaptativos sem criptografia DRM.
- **`MediaKind::Image`**: Fotos em alta resolução original.
- **`MediaKind::Gallery`**: Posts multi-imagem/vídeo desdobrados em jobs filhos.
- **`MediaKind::Audio`**: Mídias de áudio.

---

## 4. Autenticação e Gestão de Sessão

### 4.1 Modo AnonymousAuth (Padrão)
- Utiliza a API pública do Fansly (`/api/v1/post?ids=<id>`).
- Opera sem credenciais para posts públicos.

### 4.2 Modo Netscape CookieJar (Autenticado)
- Utilizado para posts bloqueados por assinatura ativa ou mensagens pagas (PPV).
- **Cookies Gerenciados**: `session_token`, `auth_token`.
- **Escopo Estrito**: `.fansly.com`.

---

## 5. Fluxo de Resolução e Sandbox

```mermaid
flowchart TD
    A[URL Fansly] --> B{Match & Consulta API /api/v1/post}
    B --> C{Verificar Acesso e DRM}
    C -->|Mídia Livre MP4/Foto| D[Montar ResolvedResource Video / Image / Gallery]
    C -->|Protegido por DRM| E[Emitir ExtractError::UnsupportedDrm]
    C -->|Exige Assinatura / Sem Cookies| F[Emitir ExtractError::AuthenticationRequired]
    C -->|Não Encontrado / 404| G[Emitir ExtractError::NotFound]
    
    D --> H[ResolvedResource]
```

### Execução de JavaScript Sandbox (QuickJS / JsSandbox)
- Utilizado para processamento auxiliar de metadados quando necessário.

---

## 6. Formatos, Qualidades e DRM

### 6.1 Mapeamento de Formatos
- **Direct Video MP4 / HLS**: `format_id`: `video-mp4`, Extensão: `mp4`, Protocolo: `Protocol::Direct` / `Protocol::Hls`.
- **Direct Image HighRes**: `format_id`: `image-orig`, Extensão: `jpg`/`png`.
- **Direct Audio MP3**: `format_id`: `audio-mp3`, Extensão: `mp3`.

### 6.2 Política Soberana de DRM
- Conteúdos protegidos por DRM emitem imediatamente `ExtractError::UnsupportedDrm`.

---

## 7. Identidade Canônica

- **Plataforma**: `PlatformId::parse("fansly")`
- **Extrator**: `ExtractorId::parse("fansly")`
- **ContentId**: `post_<id>`, `user_<username>`
- **CanonicalUrl**: `https://fansly.com/post/<id>`

---

## 8. Erros Conhecidos e Mapeamento

| Condição Remota | Resposta / Código | Erro Savor | Ação |
|---|---|---|---|
| Post inexistente | 404 Not Found | `ExtractError::NotFound` | Falha definitiva |
| Post restrito sem assinatura | 403 Forbidden | `ExtractError::AuthenticationRequired` | Importar cookies Netscape |
| DRM Ativo | DRM detectado | `ExtractError::UnsupportedDrm` | Rejeição soberana |
| Rate Limit | 429 Too Many Requests | `ExtractError::RateLimited` | Aplicar backoff |

---

## 9. Fixtures e Testes

- `fixtures/extractors/fansly/`:
  - `post_video_open.json`: Post de vídeo público MP4 HD com thumbnail.
  - `post_gallery_images.json`: Post com galeria de fotos.
  - `error_tier_locked.json`: Erro de post restrito exigindo assinatura.

---

## 10. Critérios de Aceite

1. `docs/extractors/fansly.md` existe e passa nos testes de `extractor_specs_test.rs`.
2. Matching de posts e perfis em `fansly.com`.
3. Resolução offline de fixtures para golden resource.
4. Download direto de mídias livres e rejeição de DRM.
5. Scoping estrito de cookies e maturidade stable.
