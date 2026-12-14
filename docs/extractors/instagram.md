# Extractor Spec: Instagram

Documento técnico do extrator nativo do Instagram para o Savor (`31_TEMPLATE_DE_EXTRACTOR.md`, `32_POLITICA_DE_COMPATIBILIDADE.md`).
Este documento reflete estritamente o comportamento implementado e provado em `docs/provas/instagram.md` e publicado em `docs/extractors/health.json`.

---

## 1. Identidade

- **ID do Extrator**: `instagram`
- **Plataforma**: `Instagram`
- **Domínios Oficiais Suportados**:
  - `instagram.com`
  - `www.instagram.com`
  - `m.instagram.com`
  - `instagr.am`
  - `ig.me`
- **Responsável**: Equipe Core Savor
- **Versão do Contrato**: `v1`
- **Estado de Maturidade**: `stable` — provado em **2026-11-26** nas sessões **S0160** e **S0161** contra o Instagram real **somente para posts públicos sem login** (foto, reel e carrossel).

---

## 2. URLs Suportadas e Normalização

| Tipo de Recurso | Padrão / Rota | Exemplo | Comportamento Atual Real |
|---|---|---|---|
| Post Público (`/p/<shortcode>`) | `https://(www.\|m.)?(instagram.com\|instagr.am)/p/<shortcode>/` | `https://www.instagram.com/p/mf0PAYtPrg/` | Resolve foto (`MediaKind::Image`), vídeo (`MediaKind::Video`) ou carrossel (`MediaKind::Gallery`) sem login |
| Instagram Reel (`/reel/<shortcode>` ou `/reels/<shortcode>` ou `/<user>/reel/<shortcode>`) | `https://www.instagram.com/reel/<shortcode>/` | `https://www.instagram.com/reel/DgLBIFYxY4O/` | Resolve vídeo HD (`video_dash_manifest` + `video_versions`) com áudio `m4a` separado e merge automático |
| Instagram TV (`/tv/<shortcode>`) | `https://www.instagram.com/tv/<shortcode>/` | `https://www.instagram.com/tv/BkfuX9UB-eK/` | Tenta resolução pública pelo `shortcode`; se o Instagram negar acesso anônimo, retorna erro honesto sem afirmar remoção sem 404 |
| Embed de Post (`/p/<shortcode>/embed`) | `https://www.instagram.com/p/<shortcode>/embed/` | `https://www.instagram.com/p/C1a2B3c4D5E/embed/` | Extrai o `shortcode` da rota e resolve pelo fluxo GraphQL/página do post |
| Link curto `ig.me` | `https://ig.me/<shortcode>` | `https://ig.me/C1a2B3c4D5E` | Classificado como post pelo `shortcode` |
| Story Individual / Feed de Stories | `/stories/<username>/[<media_id>]` | `https://www.instagram.com/stories/instagram/` | **Recusa imediata tipada**: `ExtractError::AuthenticationRequired` (código CLI `4`) — **não implementado** |
| Destaques (Highlights) | `/stories/highlights/<highlight_id>/` | `https://www.instagram.com/stories/highlights/17923456789012345/` | **Recusa imediata tipada**: `ExtractError::AuthenticationRequired` (código CLI `4`) — **não implementado** |
| Perfil de Usuário | `/<username>/` | `https://www.instagram.com/instagram/` | **Recusa imediata tipada**: `ExtractError::AuthenticationRequired` (código CLI `4`) — **não implementado** |

### Regras Implementadas
1. **Identidade e `CanonicalUrl`**: `PlatformId = instagram`, `ExtractorId = instagram`, preservando a `CanonicalUrl` validada do post/reel.
2. **Conversão Shortcode ↔ Media ID**: Conversão Base64 URL-safe (`A-Z a-z 0-9 - _`) entre `<shortcode>` e `media_id` numérico. Shortcodes com mais de 28 caracteres representam posts privados: quando a API retorna `null`, são classificados como `ExtractError::AuthenticationRequired`.
3. **Desambiguação de Rotas Reservadas**: Rotas internas (`p`, `reel`, `reels`, `tv`, `stories`, `highlights`, `explore`, `direct`, `accounts`, `developer`, `about`, `graphql`, `api`, `static`, `legal`) não são tratadas como perfis.

---

## 3. Tipos de Recurso Provados

- **`MediaKind::Image`**: Foto pública em resolução original e variantes disponíveis (`display_resources` / `image_versions2.candidates`). Provado em `mf0PAYtPrg` (640×640 JPEG).
- **`MediaKind::Video`**: Reel ou post de vídeo em MP4 (H.264 + AAC). Quando `video_dash_manifest` traz faixas separadas de vídeo HD e áudio `m4a`, o Savor gera formatos separados para seleção automática com `PostProcessingStep::MergeVideoAudio`. Provado em `DgLBIFYxY4O` (720×1280 H.264 + AAC), `CDUMkliABpa` (720×1280 H.264 + AAC) e `Chunk8-jurw` (720×1280 H.264 sem áudio na origem).
- **`MediaKind::Gallery`**: Carrossel público com expansão em `children`, baixando cada item individualmente pela CLI. Provado em `BQ0eAlwhDrw` (3/3 vídeos MP4).

---

## 4. Autenticação, Cookies Netscape e Segurança

### 4.1 Modo `AnonymousAuth` (Padrão)
- Sem `network.cookies_file` (`--cookies`), o extrator executa o fluxo anônimo da S0160:
  1. `GET https://www.instagram.com/` para obter cookies de sessão anônima (`csrftoken`, `mid`) e token `lsd` (`<script id="__eqmc">` ou bloco `["LSD",[],{"token":"..."}`).
  2. `POST https://www.instagram.com/api/graphql` com `doc_id=27130156389949648`, `fb_api_req_friendly_name=PolarisLoggedOutDesktopWWWPostRootContentQuery` e `X-IG-App-ID: 936619743392459`.
  3. Reserva `GET https://www.instagram.com/p/<shortcode>/` buscando `<script ... data-sjs>` com `RelayPrefetchedStreamCache` e `xig_polaris_media` (sem necessidade de `QuickJS` / `sandbox` JS nesta versão — parsing direto em Rust).

### 4.2 Cookies Netscape do Usuário (Opcional)
- Quando configurado via `Config.network.cookies_file` ou CLI `--cookies <arquivo>`:
  - Em todo pedido ao Instagram (`GET /`, `POST /api/graphql` e reserva `GET /p/<shortcode>/`), o extrator consulta `ctx.cookies.cookie_header_for_url(url)`.
  - Escopo estrito aos hosts `instagram.com` e subdomínios `.instagram.com` (ex.: `www.instagram.com`, `i.instagram.com`). Cookies de outros domínios nunca são enviados.
  - Em caso de colisão com cookies da página inicial (`Set-Cookie`), **os cookies do usuário têm precedência** (inclusive para o header `x-csrftoken`).
  - **Cookies de sessão vencidos (`sessionid` rejeitado):** quando o usuário envia `sessionid` e o Instagram rejeita a sessão (`REDIRECT_LIMIT` por laço 302 em `GET /` ou redirecionamento para `/accounts/login`), o extrator descarta apenas o `sessionid` (mantendo os outros cookies), tenta uma vez sem login e, se obtiver o post público, emite aviso em `extra_metadata` (`cookies_expired_warning`) exibido pela CLI (`Aviso: os cookies do Instagram não valem mais (sessão vencida); baixado sem login. Exporte os cookies de novo.`). Se sem login também não liberar (post restrito, story, destaque ou perfil), falha com `ExtractError::AuthenticationRequired` (código CLI `4`: `"os cookies do Instagram não valem mais (sessão vencida); exporte de novo"`).
  - **Redação:** Valores de cookies e segredos de URL nunca são incluídos em logs, eventos, avisos ou mensagens de erro.

### 4.3 Limitação Declarada sobre Uso Logado
- **Não foi usada nenhuma conta do Instagram** para validar este extrator (`S0161`).
- Downloads que dependem de conta logada (**story, destaque, timeline de perfil e posts restritos/privados**) **não são implementados nem provados** e recusam de forma explícita e tipada.

---

## 5. Formatos, DASH MPD e Política de DRM

- **`video_dash_manifest`**: Lido reutilizando `savor_media::dash::parser::parse_mpd` (ADR/S0007).
  - URLs `<BaseURL>` com entidades XML (`&amp;`, etc.) são decodificadas antes de compor o `MediaUrl`.
  - Faixas de vídeo geram `MediaKind::Video` (`ext: mp4`, `vcodec` preenchido, `acodec: None`, resolução e bitrate reais).
  - Faixas de áudio geram `MediaKind::Audio` (`ext: m4a`, `vcodec: None`, `acodec` preenchido, bitrate real).
  - `video_versions` é mantido com `acodec: None` quando `has_audio == false`; dimensões faltantes não recebem `original_width`/`original_height` quando já há vídeo DASH, permitindo ao seletor escolher `[vídeo 720p, áudio m4a]` com `MergeVideoAudio`.
- **DRM (`ContentProtection`)**: Qualquer `<ContentProtection>` que não seja `DrmClassification::Clear` em `AdaptationSet` ou `Representation` é rejeitado com `ExtractError::DrmProtected` (código de saída CLI `5`), sem contorno (ADR-0009).

---

## 6. Matriz de Erros Conhecidos e Códigos de Saída CLI

| Cenário | Indicador / Origem | Erro Retornado | Categoria / Código CLI |
|---|---|---|---|
| Story, destaque ou perfil | Rota `/stories/`, `/stories/highlights/` ou `/<username>/` | `ExtractError::AuthenticationRequired` | `Auth` / `4` (`AUTH_REQUIRED`) |
| Limite anônimo atingido (sem `sessionid`) | Redirect HTTP para `/accounts/login*` | `ExtractError::AuthenticationRequired` | `Auth` / `4` (`AUTH_REQUIRED`) |
| `sessionid` vencido com fallback bem-sucedido | `REDIRECT_LIMIT` ou `/accounts/login*` com `sessionid` → retry sem `sessionid` libera post | Sucesso com `extra_metadata.cookies_expired_warning` (`Aviso: ...`) | `0` (`SUCCESS`) |
| `sessionid` vencido e conteúdo indisponível sem login | `REDIRECT_LIMIT` ou `/accounts/login*` com `sessionid` e falha anônima (ou story/destaque/perfil) | `ExtractError::AuthenticationRequired` (`os cookies do Instagram não valem mais (sessão vencida); exporte de novo`) | `Auth` / `4` (`AUTH_REQUIRED`) |
| Checkpoint / Desafio | Redirect HTTP para `/challenge/*` | `ExtractError::Core(INSTAGRAM_CHECKPOINT_REQUIRED)` | `Auth` / `4` (`AUTH_REQUIRED`) |
| Post privado / login no payload | Shortcode `> 28` chars ou `is_private: true` sem mídia ou `status: "fail"` (`login`/`checkpoint`) | `ExtractError::AuthenticationRequired` | `Auth` / `4` (`AUTH_REQUIRED`) |
| Cookies Netscape ilegíveis/inválidos | Falha ao ler/parsear `cookies_file` | `SavorError::auth` (`COOKIES_FILE_UNREADABLE` / `COOKIES_FILE_INVALID`) | `Auth` / `4` (`AUTH_REQUIRED`) |
| DRM no manifesto DASH | `<ContentProtection>` não `Clear` | `ExtractError::DrmProtected` | `Drm` / `5` (`CONTENT_BLOCKED`) |
| Rate Limit | HTTP `429` ou `status: "fail"` com rate limit | `ExtractError::Core(INSTAGRAM_RATE_LIMITED)` | `RateLimit` / `6` (`NETWORK_FAILURE`) |
| Acesso anônimo negado sem 404 | `xig_polaris_media: null` ou HTML `200` sem mídia | `ExtractError::ExtractionFailed("O Instagram não liberou este post sem login (pode ser restrito, privado ou removido)")` | `Extract` / `6` (`NETWORK_FAILURE`) |
| Post removido (404) | Resposta HTTP `404` no fallback | `ExtractError::ExtractionFailed("Post não encontrado ou removido no Instagram")` | `Extract` / `6` (`NETWORK_FAILURE`) |

---

## 7. Limitações Conhecidas

1. **Somente posts públicos sem login**: foto, vídeo/reel e carrossel públicos.
2. **Sem suporte provado a conteúdo logado**: story, destaque, perfil e post restrito exigem login e não foram testados contra conta real.
3. **Limite anônimo da plataforma**: requisições repetidas sem autenticação podem receber redirecionamento para `/accounts/login`, `/challenge/` ou HTTP `429`.
4. **Fragilidade de endpoints internos**: `doc_id=27130156389949648`, `X-IG-App-ID=936619743392459` e `PolarisLoggedOutDesktopWWWPostRootContentQuery` foram estudados no `yt-dlp` `2026.11.23` e podem mudar sem aviso pelo Instagram; o comando canary `cargo test --workspace --locked -- --ignored instagram` acusa quebras online.

---

## 8. Canary, Fixtures e Critérios de Aceite

- **Prova CLI + `ffprobe`**: `docs/provas/instagram.md`
- **Health**: `docs/extractors/HEALTH.md` e `docs/extractors/health.json` (`savor extractor health --json`)
- **Fixtures offline reais sanitizadas**: `fixtures/extractors/instagram/` (`post_single_image.json`, `post_single_video.json`, `post_carousel_sidecar.json`, `reel_video.json`, `error_login_required.json`)
- **Canary online (6 testes)**:
  ```powershell
  cargo test --workspace --locked -- --ignored instagram
  ```
- **Suíte offline**:
  - `crates/savor-testkit/tests/instagram_extractor_test.rs`
  - `crates/savor-testkit/tests/instagram_download_integration_test.rs`
  - `crates/savor-testkit/tests/instagram_hardening_test.rs`

### Critérios de Aceite Atendidos (`S0160` + `S0161`)
- [x] Posts públicos (foto, reel DASH HD+áudio, reel sem som na origem, carrossel) provados contra o Instagram real sem login.
- [x] Cookies Netscape escopados (`.instagram.com`) com precedência do usuário e redação total em erros/logs.
- [x] Matriz de erros tipados e códigos de saída CLI (`4` Auth, `5` DRM, `6` Rede/429).
- [x] Estado `stable` publicado em `HEALTH.md` e `health.json` com limitações honestas (uso logado não provado).
