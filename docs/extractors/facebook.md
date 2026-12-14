# Extractor Spec: Facebook

Documento de especificação técnica do extrator nativo do Facebook para o Savor, em conformidade com o template `31_TEMPLATE_DE_EXTRACTOR.md`.

---

## 1. Identidade

- **ID do Extrator**: `facebook`
- **Plataforma**: `Facebook`
- **Domínios Suportados na Página**:
  - `facebook.com`
  - `www.facebook.com`
  - `m.facebook.com`
  - `mbasic.facebook.com`
  - `web.facebook.com`
  - `fb.watch`
  - `fb.com`
- **Responsável**: Equipe Core Savor
- **Versão do Contrato**: `v1`
- **Estado de Maturidade**: `stable` (promovido na **S0173** após hardening, cookies Netscape escopados, matriz completa de erros, canary e provas em `docs/provas/facebook.md` e `docs/extractors/health.json`)

---

## 2. URLs Suportadas e Recusadas

### 2.1 Rotas funcionais (sem login)

| Tipo de Recurso | Padrão | Exemplo | Resultado Esperado |
|---|---|---|---|
| Facebook Watch | `/watch/?v=<id>` | `https://www.facebook.com/watch/?v=10155529876156509` | `MediaKind::Video` (DASH VP9+AAC ou progressivo) |
| Vídeo em Página / Usuário | `/<page>/videos/<id>/` | `https://www.facebook.com/cnn/videos/10155529876156509/` | `MediaKind::Video` |
| Rota Legada `video.php` | `/video.php?v=<id>` | `https://www.facebook.com/video.php?v=274175099429670` | `MediaKind::Video` (progressivo SD/HD ou DASH) |
| Facebook Reels | `/reel/<id>` ou `/reels/<id>` | `https://www.facebook.com/reel/1195289147628387` | `MediaKind::Video` (buscado via `/watch/?v=<id>&_rdr`) |
| Post Público com Vídeo(s) | `/<page>/posts/<id>` ou `/permalink.php?story_fbid=<id>` | `https://www.facebook.com/meta/posts/777888999000111` | `MediaKind::Video` ou `MediaKind::Gallery` (`children`) |
| Links Curtos | `fb.watch/<id>`, `/share/v/<id>`, `/share/r/<id>` | `https://fb.watch/mXz8kL9q0r/` | Segue redirecionamento HTTP até o alvo final |

### 2.2 Rotas recusadas explicitamente (`ExtractError::UnsupportedUrl`, código CLI `2`)

| Rota | Motivo / Estado atual |
|---|---|
| Perfil / Página (`/<page>`) | Recusada com `"ainda não suportado"` (sem paginação sem login) |
| Grupos (`/groups/...`) | Recusada com `"ainda não suportado"` |
| Eventos (`/events/...`) | Recusada com `"ainda não suportado"` |
| Watch Party (`/watchparty/...`) | Recusada com `"ainda não suportado"` |
| Anúncios (`/ads/library/...`) | Recusada com `"ainda não suportado"` |
| Transmissões ao Vivo (`/watch/live/...`, `/live/...`, `/videos/live/...`) | `MediaKind::Live` — recusada com `"ainda não suportado"` |
| Fotos (`/photo.php?fbid=...`, `/<page>/photos/...`) | `MediaKind::Image` — recusada com `"ainda não suportado"` (sem entrega pública confiável sem login no JSON) |
| Stories (`/stories/...`) | Recusada com `"ainda não suportado"` |

### Regras de Normalização Canônica (`CanonicalUrl`)
1. Subdomínios `m.facebook.com`, `mbasic.facebook.com`, `web.facebook.com`, `facebook.com` e `fb.com` são normalizados para `https://www.facebook.com/...` antes da requisição HTTP.
2. Rotas `/reel/<id>` e `/reels/<id>` são buscadas em `https://www.facebook.com/watch/?v=<id>&_rdr`.
3. Links curtos (`fb.watch`, `/share/v/`, `/share/r/`) seguem redirecionamentos no cliente HTTP (até 10 saltos); se caírem em `/login`, retornam `AuthenticationRequired` (código `4`), e se caírem fora do Facebook, retornam `UnsupportedUrl` (código `2`).

---

## 3. Tipos de Recurso

- **`MediaKind::Video`**: vídeo único do Facebook com fluxos adaptativos DASH (VP9 ou AV1 em MP4 sem áudio + áudio AAC em M4A, unidos automaticamente via `MergeVideoAudio` no FFmpeg) e/ou variantes progressivas MP4 (`sd`/`hd`) com áudio embutido.
- **`MediaKind::Gallery`**: publicação com múltiplos vídeos (`all_subattachments.nodes`), desdobrada em nós filhos (`children`), cada um como `MediaKind::Video`. Quando a URL aponta para um `video_id` específico, apenas aquele vídeo é selecionado.
- **`MediaKind::Image`** / **`MediaKind::Live`**: mapeados apenas para recusa explícita (`UnsupportedUrl`) na S0172.

---

## 4. Autenticação e Decisão de User-Agent

### 4.1 Modo `AnonymousAuth`
- O extrator acessa conteúdo público **sem login**, via `GET` HTML na página web, extraindo os blocos `<script ... data-sjs>` (`ScheduledServerJS` / `RelayPrefetchedStreamCache`).
- **Não** utiliza POST `/api/graphql/` nem a API `tahoe`.
- **Decisão soberana de `User-Agent` (exclusiva do Facebook):**
  - Na requisição da **página HTML**, o extrator envia `Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36`, além de `Accept` HTML e `Accept-Language: en-US,en;q=0.5`. Motivo: com `"Savor/1.0"` na página, o Facebook entrega no máximo 720p; com este User-Agent, entrega 1080p VP9 no DASH.
  - No download da **mídia** (`fbcdn.net`), o Savor continua usando `"Savor/1.0"` (o CDN respondeu normalmente sem precisar do UA de navegador).
- Nenhum código JS externo é executado fora do ambiente controlado (`JsSandbox` não é necessário para o HTML SSR atual).

### 4.2 Modo `Netscape` CookieJar (`--cookies`, S0173)
- Com `--cookies <arquivo Netscape>` (ou `network.cookies_file`), o cabeçalho `Cookie` é obtido via `ctx.cookies.cookie_header_for_url(<url>)` e enviado **somente** nos pedidos de página do Facebook (`www.facebook.com`, subdomínios `.facebook.com` / `.fb.com` e salto de link curto `fb.watch` / `/share/...`).
- Cookies de outros domínios jamais são incluídos (escopo estrito do `CookieJar`).
- **Isolamento estrito:** nenhum cookie é enviado ao CDN de mídia (`fbcdn.net`), nem gravado em `MediaFormat.http_headers`, `DownloadPlan`, SQLite, saída de `--dry-run`, erros ou logs.
- **Cookies de sessão e fallback sem login:** os cookies de sessão do Facebook verificados são `c_user` e `xs` (padrão do `yt-dlp 2026.11.23`). Se, ao enviar cookies de sessão, o Facebook responder com `/login`, `/checkpoint`, `REDIRECT_LIMIT` ou muro de login sem vídeo, o extrator faz **uma única** nova tentativa **sem cookies** (sem laço: no máximo 2 pedidos de página por tentativa; quando um link curto cai num reel, a nova tentativa sem cookies refaz também o salto `/watch/?v=<id>&_rdr`, até 4 pedidos no total).
  - Se a tentativa anônima resolver o vídeo, o recurso recebe `extra_metadata["cookies_expired_warning"]` (exibido pela CLI como `Aviso: ...`).
  - Se falhar novamente, retorna `ExtractError::AuthenticationRequired` (código CLI `4`).
- Arquivo de cookies inexistente (`COOKIES_FILE_UNREADABLE`) ou malformado (`COOKIES_FILE_INVALID`) falha com código CLI `4`, sem vazar o conteúdo do arquivo.
- **Limitação declarada:** conteúdo que exige login (vídeo privado, grupo fechado, restrição de idade) continua recusando com código `4`; login com conta real **não foi provado** (nenhuma conta ou cookie real é usado nos testes).

---

## 5. Formatos, Seleção, Título e DRM

- **DASH (`dash_manifest_xml_string`, `dash_manifest`, `dash_manifests[].manifest_xml`)**:
  - Parseado via `savor_media::dash::parser::parse_mpd`.
  - Vídeo em MP4 (incluindo `vp09...` 1080x1080 ou 480x848) sem áudio + áudio AAC (`mp4a...`) em M4A, combinados via `PostProcessingStep::MergeVideoAudio` (`ffmpeg -c copy`).
- **Progressivo (`browser_native_hd_url`, `browser_native_sd_url`, `playable_url_quality_hd`, `playable_url`, `progressive_urls`)**:
  - MP4 muxed com áudio embutido. Mantido sem altura conhecida para ficar abaixo do DASH na seleção `best` e ser selecionado diretamente quando o vídeo só oferece progressivo.
- **Título**:
  - Prioriza `title.text` / `name` do vídeo; na ausência, usa `<meta property="og:title">` removendo o sufixo `" | Facebook"`; se faltar, usa `"Vídeo do Facebook <id>"`.
  - Entidades HTML (`&amp;`, `&#xb7;`, `&#039;`, `&#x2014;`, emojis hexadecimais etc.) são decodificadas para texto limpo.
- **Política de DRM**:
  - Qualquer `<ContentProtection>` não-`Clear` no MPD ou `is_drm_protected: true` é rejeitado imediatamente com `ExtractError::DrmProtected` (sem bypass).

---

## 6. Erros Conhecidos e Mapeamento (`ExtractError`)

| Condição | Detecção | Mapeamento | Código CLI |
|---|---|---|---|
| Login / checkpoint obrigatório | `>You must log in to continue`, `id="login_form"`, `id="loginbutton"`, redirect `/login` ou `/checkpoint` | `ExtractError::AuthenticationRequired` (com 1 retry sem login se havia `c_user`/`xs`) | `4` |
| Cookies inválidos / ausentes | Arquivo `--cookies` inexistente ou malformado | `SavorError::auth` (`COOKIES_FILE_UNREADABLE` / `COOKIES_FILE_INVALID`) | `4` |
| Restrição de idade | `"is_age_gated": true` | `ExtractError::AuthenticationRequired` | `4` |
| Intersticial / indisponível | `uiInterstitialContent` (com texto limpo da mensagem) | `ExtractError::ExtractionFailed` | `6` |
| Sem vídeo / JSON inválido / HTTP 404 / HTTP 4xx | Nenhum candidato de vídeo, corpo vazio, `data-sjs` truncado, HTTP 404 ou outro HTTP 4xx (ex.: 400 do `fb.watch`) | `ExtractError::ExtractionFailed` | `6` |
| Rate Limit | HTTP 429 (sem `Retry-After`, em segundos ou em data HTTP; 1 pedido só, sem laço) | `SavorError::rate_limit("FACEBOOK_RATE_LIMITED", ...)` | `6` |
| Erro do servidor | HTTP 500 / 502 / 503 | `SavorError::network("FACEBOOK_SERVER_ERROR", ...)` | `6` |
| DRM | `<ContentProtection>` / `is_drm_protected` | `ExtractError::DrmProtected` | `5` |
| Rotas recusadas / redirect externo | Perfil, grupo, evento, watchparty, ads, live, foto, story ou destino externo (URL sanitizada sem query) | `ExtractError::UnsupportedUrl` | `2` |

---

## 7. Fixtures e Testes Automatizados

- **Fixtures reais sanitizadas** (sem `DTSGInitialData`, `lsd`, `fb_dtsg`, `__spin_*`, tokens ou cookies) em `fixtures/extractors/facebook/`:
  - `video_dash_1080p.json` (`10155529876156509`)
  - `reel_dash.json` (`1195289147628387`)
  - `video_progressive_sd.json` (`274175099429670`)
- **Fixtures sintéticas** (prefixo `synthetic_*.json`) para cenários de erro/estrutura não graváveis diretamente:
  - `synthetic_drm_protected.json`, `synthetic_age_gated.json`, `synthetic_interstitial_error.json`, `synthetic_multi_video_post.json`, `synthetic_video_delivery_response_v2.json`.
- **Provas ao vivo:** `crates/savor/tests/integration.rs` (`cargo test --workspace --locked -- --ignored facebook`) e `docs/provas/facebook.md`.

---

## 8. Critérios de Aceite (S0172 + S0173)

1. `docs/extractors/facebook.md`, `docs/extractors/health.json`, `docs/extractors/HEALTH.md` e `docs/provas/facebook.md` atualizados e em conformidade com `extractor_specs_test.rs`.
2. `FacebookExtractor` ligado em `resolve_resource` e `online_descriptors` sem `loop {}`, com `FACEBOOK_CANARY_URL` no comando `savor extractor show facebook`.
3. Cookies Netscape (`c_user`/`xs`) escopados exclusivamente à página do Facebook (nunca enviados a `fbcdn.net` nem gravados em `MediaFormat.http_headers`, `DownloadPlan`, SQLite ou `--dry-run`), com retry único sem cookies e aviso `cookies_expired_warning`.
4. Matriz completa de erros offline testada (`404`, `429` com `Retry-After` sem laço, `5xx`, `4xx`, `/login`, `/checkpoint`, muro de login, `is_age_gated`, `uiInterstitialContent`, corpo vazio/JSON inválido, DRM, redirect externo sanitizado, rotas recusadas código `2`).
5. Download real provado via CLI (anônimo e com cookies Netscape inventados) + portões `fmt`, `clippy -D warnings`, `test --workspace --locked` e testes `--ignored` verdes.
