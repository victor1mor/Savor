# Extractor Spec: TikTok

Documento técnico do extrator nativo do TikTok para o Savor (`31_TEMPLATE_DE_EXTRACTOR.md`, `32_POLITICA_DE_COMPATIBILIDADE.md`).
Este documento reflete estritamente o comportamento implementado e provado em `docs/provas/tiktok.md` e publicado em `docs/extractors/health.json`.

---

## 1. Identidade

- **ID do Extrator**: `tiktok`
- **Plataforma**: `TikTok`
- **Domínios Oficiais Suportados**:
  - `tiktok.com`
  - `www.tiktok.com`
  - `m.tiktok.com`
  - `vm.tiktok.com`
  - `vt.tiktok.com`
  - `t.tiktok.com`
- **Responsável**: Equipe Core Savor
- **Versão do Contrato**: `v1`
- **Estado de Maturidade**: `stable` — provado em **2026-11-27** nas sessões **S0164** e **S0165** contra o TikTok real **somente para conteúdo público sem login** (vídeo comum sem marca d'água, modo foto com imagens + música e links curtos).

---

## 2. URLs Suportadas e Normalização

| Tipo de Recurso | Padrão / Rota | Exemplo | Comportamento Atual Real |
|---|---|---|---|
| Vídeo Público (`/@<user>/video/<id>`) | `https://(www.\|m.)?tiktok.com/@<user>/video/<id>` | `https://www.tiktok.com/@tiktok/video/7106594312292453675` | Resolve vídeo na melhor qualidade disponível sem marca d'água (`bitrateInfo[]` / `playAddr`, evitando `downloadAddr`) e música |
| Modo Foto (`/@<user>/photo/<id>`) | `https://(www.\|m.)?tiktok.com/@<user>/photo/<id>` | `https://www.tiktok.com/@addisonre/photo/7338943586698054958` | Resolve galeria (`MediaKind::Gallery`) com imagens em resolução original (`imagePost.images[]`) + trilha de áudio (`music.playUrl`) |
| Link Curto Móvel (`vm.tiktok.com` / `vt.tiktok.com` / `/t/<id>`) | `https://(vm\|vt).tiktok.com/<short_id>/` | `https://vt.tiktok.com/ZS5BPSg49/` | Segue redirecionamento HTTP até vídeo, foto ou embed |
| Embed Player (`/embed/[v2/]<id>`) | `https://www.tiktok.com/embed/v2/<id>` | `https://www.tiktok.com/embed/v2/7106594312292453675` | Resolve pelo fluxo SSR `/@_/video/<id>` |
| Perfil de Usuário (`/@<user>`) | `https://www.tiktok.com/@<user>` | `https://www.tiktok.com/@tiktok` | **Recusa imediata tipada**: `ExtractError::UnsupportedUrl` (código CLI `2`) — **ainda não suportado** |
| Música / Som (`/music/<slug>-<id>`) | `https://www.tiktok.com/music/<slug>-<id>` | `https://www.tiktok.com/music/original-sound-7289123456789012345` | **Recusa imediata tipada**: `ExtractError::UnsupportedUrl` (código CLI `2`) — **ainda não suportado** |
| Hashtag (`/tag/<name>`) | `https://www.tiktok.com/tag/<name>` | `https://www.tiktok.com/tag/rustlang` | **Recusa imediata tipada**: `ExtractError::UnsupportedUrl` (código CLI `2`) — **ainda não suportado** |
| Coleção (`/@<user>/collection/<slug>-<id>`) | `https://www.tiktok.com/@<user>/collection/<slug>-<id>` | `https://www.tiktok.com/@tiktok/collection/test-7371330159376370462` | **Recusa imediata tipada**: `ExtractError::UnsupportedUrl` (código CLI `2`) — **ainda não suportado** |
| Live Stream (`/@<user>/live` / `/live/<id>`) | `https://www.tiktok.com/@<user>/live` | `https://www.tiktok.com/@tiktok/live` | **Recusa imediata tipada**: `ExtractError::UnsupportedUrl` (código CLI `2`) — **ainda não suportado** |

---

## 3. Tipos de Recurso Provados

- **`MediaKind::Video`**: Vídeo MP4 direto com prioridade para maior resolução sem marca d'água (`bitrateInfo[]`, depois `playAddr`; `downloadAddr` recebe `quality_score = -100` e `resolution = None`). Suporte a `h264` e `h265` (`bytevc1`). Provado em `@tiktok/video/7106594312292453675` (`1080x1920` `hevc` + áudio `aac`, 3.360.445 bytes).
- **`MediaKind::Gallery`**: Modo foto com filhos `MediaKind::Image` (`slide_01`, `slide_02`, ...) e trilha `music.playUrl` (`MediaKind::Audio`) no recurso pai. Provado em `@addisonre/photo/7338943586698054958` (2 imagens JPEG `2160x2880` + música MP3 `128 kbps`). Título prioriza `itemStruct.desc`, depois `imagePost.title`, depois `shareMeta.desc`, com fallback `"TikTok <id>"`.

---

## 4. Autenticação, Cookies Netscape e Segurança

### 4.1 Modo `AnonymousAuth` (Padrão)
- Sem `--cookies` (`Config.network.cookies_file`), o extrator acessa via `ctx.http` (`User-Agent: Savor/1.0`, sem imitar navegador e sem resolver desafios anti-robô):
  1. `GET https://www.tiktok.com/@<handle>/video/<id>` (inclusive para `/photo/<id>`, pois o TikTok embute `webapp.video-detail` na rota `/video/<id>`), preservando `CanonicalUrl`.
  2. Extrai `<script id="__UNIVERSAL_DATA_FOR_REHYDRATION__">` → `__DEFAULT_SCOPE__["webapp.video-detail"].itemInfo.itemStruct` (sem necessidade de `QuickJS` / `sandbox` JS nesta versão — parsing direto em Rust).
  3. No download das mídias, `MediaFormat.http_headers` envia `Referer`, `User-Agent` e **somente os cookies recebidos em `Set-Cookie` da página** (ex.: `tt_chain_token`). O `savor-download` restringe o envio de `Cookie` estritamente ao host do próprio formato e mascara `Cookie` em `--dry-run`, `--json`, logs e erros.

### 4.2 Cookies Netscape do Usuário (Opcional)
- Quando configurado via `Config.network.cookies_file` ou CLI `--cookies <arquivo>`:
  - Nos pedidos da **página** e de **links curtos**, o extrator envia `ctx.cookies.cookie_header_for_url(url)` com escopo estrito a `tiktok.com` / `.tiktok.com`. Cookies de outros domínios nunca são enviados.
  - Em caso de colisão com cookies da página, **os cookies do usuário têm precedência**.
  - **Regra de persistência:** os cookies do usuário **NUNCA** entram em `MediaFormat.http_headers` nem no `DownloadPlan` persistido no SQLite. O header `Cookie` dos formatos de mídia continua vindo exclusivamente do `Set-Cookie` da resposta da página.
  - **Comportamento observado com `sessionid` falso/vencido em vídeo público (`S0165`):** contra o TikTok real, cookies inventados (`sessionid`, `sessionid_ss`, `sid_tt`, `uid_tt`) são **ignorados silenciosamente** em conteúdo público — a página responde HTTP `200` com `statusCode: 0` e `webapp.app-context.user: null`, sem redirecionar nem emitir erro; nesse caso, **nenhum aviso falso é exibido**.
  - **Fallback defensivo em rejeição de sessão:** se o TikTok rejeitar ativamente a sessão (`REDIRECT_LIMIT` ou redirecionamento para `/login` enquanto `sessionid`/`sessionid_ss`/`sid_tt` está presente), o extrator descarta apenas os cookies de sessão, tenta uma vez sem login e emite aviso em `extra_metadata.cookies_expired_warning` (`Aviso: os cookies do TikTok não valem mais (sessão vencida); baixado sem login. Exporte os cookies de novo.`). Se sem login também não liberar, falha com `ExtractError::AuthenticationRequired` (código CLI `4`: `"os cookies do TikTok não valem mais (sessão vencida); exporte de novo"`).
  - **Redação:** Valores de cookies do usuário nunca aparecem em logs, avisos, erros, `--json` ou `--dry-run`.

### 4.3 Limitação Declarada sobre Uso Logado
- **Nenhuma conta real do TikTok foi usada** para validar este extrator (`S0164`, `S0165`).
- Conteúdos que exigem login (post privado `10216`, conta privada `10222`, conteúdo restrito por idade `isContentClassified`) **não foram provados** e recusam com `ExtractError::AuthenticationRequired` (código CLI `4`).

---

## 5. Matriz de Erros e Códigos de Saída CLI

| Cenário | Indicador / Origem | Erro Retornado | Categoria / Código CLI |
|---|---|---|---|
| Perfil, som/música, hashtag, coleção ou live | Classificação da URL (ou redirecionamento de link curto) | `ExtractError::UnsupportedUrl` ("ainda não suportado") | `Unsupported` / `2` (`INVALID_USAGE`) |
| Post privado / conta privada | `statusCode` `10216`, `10222`, `10202` ou `privateItem: true` sem mídia | `ExtractError::AuthenticationRequired` | `Auth` / `4` (`AUTH_REQUIRED`) |
| Conteúdo restrito por idade | `isContentClassified: true` sem nó `video` reproduzível | `ExtractError::AuthenticationRequired` | `Auth` / `4` (`AUTH_REQUIRED`) |
| Exige login (sem `sessionid`) | Redirect HTTP para `/login` | `ExtractError::AuthenticationRequired` | `Auth` / `4` (`AUTH_REQUIRED`) |
| `sessionid` rejeitado com fallback bem-sucedido | `/login` ou `REDIRECT_LIMIT` com cookie de sessão → retry sem sessão libera | Sucesso com `extra_metadata.cookies_expired_warning` | `0` (`SUCCESS`) |
| `sessionid` rejeitado e indisponível sem login | `/login` ou `REDIRECT_LIMIT` com cookie de sessão e falha anônima | `ExtractError::AuthenticationRequired("os cookies do TikTok não valem mais (sessão vencida); exporte de novo")` | `Auth` / `4` (`AUTH_REQUIRED`) |
| Cookies Netscape ilegíveis/inválidos | Falha ao ler/parsear `cookies_file` | `SavorError::auth` (`COOKIES_FILE_UNREADABLE` / `COOKIES_FILE_INVALID`) | `Auth` / `4` (`AUTH_REQUIRED`) |
| Desafio anti-robô (WAF / `id="cs"`) | HTML sem `__UNIVERSAL_DATA_FOR_REHYDRATION__` contendo `id="cs"`, `_wafchallengeid`, `SlardarWAF` ou `"Please wait..."` | `ExtractError::Core(TIKTOK_ANTIBOT_CHALLENGE)` | `Extract` / `5` (`CONTENT_BLOCKED`) |
| IP bloqueado pelo TikTok | `statusCode == 10204` (sem mensagem "not exist") | `ExtractError::Core(TIKTOK_IP_BLOCKED)` | `Extract` / `5` (`CONTENT_BLOCKED`) |
| Rate Limit / Erro de Rede | HTTP `429` ou `statusCode == 10201` (`TIKTOK_RATE_LIMITED`) / falha de transporte | `RateLimit` / `Network` | `RateLimit` / `Network` / `6` (`NETWORK_FAILURE`) |
| Item removido / inexistente | HTTP `404` ou `statusCode == 10204` com `"doesn't exist"` / `"not exist"` | `ExtractError::ExtractionFailed` | `Extract` / `6` (`NETWORK_FAILURE`) |
| DRM detectado | Campo `drm_type` / `drmType` | `ExtractError::DrmProtected` | `Drm` / `5` (`CONTENT_BLOCKED`) |

---

## 6. Limitações Conhecidas

1. **Somente conteúdo público sem login** (vídeo comum, modo foto e links curtos).
2. **Privado e restrito por idade não provados**: `10216`, `10222` e `isContentClassified` exigem login e recusam com código CLI `4`.
3. **Sem contorno de desafio anti-robô**: o Savor não resolve o desafio WAF (`id="cs"`) nem imita navegador; se o TikTok retornar desafio, o download falha com código CLI `5`.
4. **Rotas não suportadas**: perfil, música/som isolado, hashtag, coleção e live retornam código CLI `2` (`UnsupportedUrl`).
5. **Codec H.265 (`bytevc1` / `hevc`)**: os vídeos de maior qualidade sem marca d'água do TikTok usam H.265; alguns players nativos do Windows requerem a extensão de vídeo HEVC instalada.
6. **Dependência de SSR web estudado no `yt-dlp 2026.11.23`**: mudanças no JSON `__UNIVERSAL_DATA_FOR_REHYDRATION__` ou cabeçalhos exigidos pelo CDN são monitoradas pelo canary online.

---

## 7. Canary, Fixtures e Critérios de Aceite

- **Prova CLI + `ffprobe`**: `docs/provas/tiktok.md`
- **Health**: `docs/extractors/HEALTH.md` e `docs/extractors/health.json` (`savor extractor health --json`)
- **Fixtures offline reais sanitizadas**: `fixtures/extractors/tiktok/` (`video_standard_ssr.json`, `photo_mode_carousel.json`, `error_private_video.json`, `error_not_found.json`, `challenge_waf.html`)
- **Canary online (3 testes)**:
  ```powershell
  cargo test --workspace --locked -- --ignored tiktok
  ```
- **Suíte offline**:
  - `crates/savor-testkit/tests/tiktok_extractor_test.rs`
  - `crates/savor-testkit/tests/tiktok_hardening_test.rs`
  - `crates/savor-cli/tests/cli_tests.rs`
