# Extractor Spec: Ko-fi

Documento de especificação técnica formal do extrator nativo do Ko-fi para o Savor, em conformidade com o template soberano `31_TEMPLATE_DE_EXTRACTOR.md` e o roadmap `30_ROADMAP_100_SITES.md`.

---

## 1. Identidade

- **ID do Extrator**: `ko_fi`
- **Plataforma**: `Ko-fi`
- **Domínios Oficiais Suportados**:
  - `ko-fi.com`
  - `www.ko-fi.com`
  - `storage.ko-fi.com`
- **Responsável**: Equipe Core Savor
- **Versão do Contrato**: `v1`
- **Estado de Maturidade**: `stable` (especificado, implementado, integrado e validado nas sessões S0418, S0419 e S0420)

---

## 2. URLs Suportadas e Normalização

| Tipo de Recurso | Padrão / Expressão Regular | Exemplo Sanitizado | Resultado Esperado |
|---|---|---|---|
| Post de Galeria / Imagem / Blog | `^https?://(?:www\.)?ko-fi\.com/(?:post|i)/([a-zA-Z0-9_-]+)(?:\?.*)?$` | `https://ko-fi.com/post/Exclusive-Artwork-A1234567` | `MediaKind::Image` / `MediaKind::Gallery` / `MediaKind::Video` (Foto original de alta resolução ou galeria) |
| Perfil de Criador / Galeria Completa | `^https?://(?:www\.)?ko-fi\.com/([a-zA-Z0-9_-]+)/?(?:gallery|posts)?/?(?:\?.*)?$` | `https://ko-fi.com/creatorname` | `MediaKind::Channel` (Feed paginado de itens de galeria e posts) |

### Regras de Normalização Canônica
1. **Normalização de URL Canônica**: URLs `ko-fi.com/post/<id>` e `ko-fi.com/i/<id>` são canônicas.
2. **Descarte de Parâmetros de Tracking**: Parâmetros como `viewcode`, `src` são descartados.

---

## 3. Tipos de Recurso

- **`MediaKind::Image`**: Fotos e ilustrações em resolução máxima original na CDN `storage.ko-fi.com`.
- **`MediaKind::Gallery`**: Posts com múltiplas imagens.
- **`MediaKind::Video`**: Vídeos incorporados ou diretos em posts.
- **`MediaKind::Channel`**: Galeria completa do criador.

---

## 4. Autenticação e Gestão de Sessão

### 4.1 Modo AnonymousAuth (Padrão)
- Utiliza a API web pública do Ko-fi (`/api/gallery`, SSR HTML).
- Permite extração de todo conteúdo e galeria públicos.

### 4.2 Modo Netscape CookieJar (Autenticado)
- Utilizado para posts exclusivos de membros de tiers pagos ou apoiadores (supporters-only).
- **Cookies Gerenciados**: `kofi_session`, `auth_token`.
- **Escopo Estrito**: `.ko-fi.com`.

---

## 5. Fluxo de Resolução e Sandbox

```mermaid
flowchart TD
    A[URL Ko-fi] --> B{Match & Classificação}
    B -->|Post /post/id| C[Consultar Endpoint de Post / SSR]
    B -->|Perfil de Criador| D[Consultar Galeria do Criador]
    
    C --> E{Classificar Mídia}
    E -->|Imagem Original| F[Montar ResolvedResource Image]
    E -->|Galeria Multi-foto| G[Montar ResolvedResource Gallery]
    E -->|Post Bloqueado Supporters Only| H[Emitir ExtractError::AuthenticationRequired]
    E -->|Não Encontrado / 404| I[Emitir ExtractError::NotFound]
    
    F --> J[ResolvedResource]
    G --> J
```

### Execução de JavaScript Sandbox (QuickJS / JsSandbox)
- Utilizado para decodificar metadados de posts embutidos em tags de script da página.

---

## 6. Formatos, Qualidades e DRM

### 6.1 Mapeamento de Formatos
- **Direct Image Original**: `format_id`: `image-orig`, Extensão: `jpg`/`png`/`webp`, Protocolo: `Protocol::Direct`.
- **Direct Video MP4**: `format_id`: `video-mp4`, Extensão: `mp4`, Protocolo: `Protocol::Direct`.

### 6.2 Política de DRM
- Streams protegidos emitem `ExtractError::UnsupportedDrm`.

---

## 7. Identidade Canônica

- **Plataforma**: `PlatformId::parse("ko_fi")`
- **Extrator**: `ExtractorId::parse("ko_fi")`
- **ContentId**: `post_<id>`, `creator_<name>`
- **CanonicalUrl**: `https://ko-fi.com/post/<id>`

---

## 8. Erros Conhecidos e Mapeamento

| Condição Remota | Resposta / Código | Erro Savor | Ação |
|---|---|---|---|
| Post inexistente | 404 Not Found | `ExtractError::NotFound` | Falha definitiva |
| Post exclusivo para apoiadores | 403 Forbidden | `ExtractError::AuthenticationRequired` | Importar cookies Netscape |
| Rate Limit | 429 Too Many Requests | `ExtractError::RateLimited` | Aplicar backoff |

---

## 9. Fixtures e Testes

- `fixtures/extractors/ko_fi/`:
  - `gallery_image_highres.json`: Item de galeria com imagem original em alta resolução.
  - `creator_gallery_feed.json`: Listagem de fotos da galeria de um criador.
  - `error_supporters_only.json`: Post bloqueado exigindo apoio/login.

---

## 10. Critérios de Aceite

1. `docs/extractors/ko-fi.md` existe e passa nos testes de `extractor_specs_test.rs`.
2. Matching de posts e perfis em `ko-fi.com`.
3. Resolução offline de fixtures para golden resource.
4. Download direto de imagens originais e galerias.
5. Scoping estrito de cookies e maturidade stable.
