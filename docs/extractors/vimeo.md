# Extractor Spec: Vimeo

Ficha do extrator do Vimeo, no formato de `31_TEMPLATE_DE_EXTRACTOR.md`.
Reescrita na S0188 (30/11/2026) a partir do site real. A versão anterior descrevia um extrator que
inventava URLs (MP4 progressivo 4K, `/config` da API, QuickJS) e se dizia `stable` sem prova; ela
foi descartada.

---

## 1. Identidade

- **ID do extrator:** `vimeo`
- **Plataforma:** Vimeo
- **Domínios aceitos:** `vimeo.com`, `www.vimeo.com`, `m.vimeo.com`, `player.vimeo.com`.
- **Estado de maturidade:** `stable` desde 30/11/2026 (S0189), com as limitações da seção 7 e de
  `docs/extractors/health.json`.
  - O download real foi provado na S0188.
  - Cookies, matriz de erros, canary (`VIMEO_CANARY_URL`) e `health.json` entraram na S0189.
- **Fluxo estudado em:** `yt-dlp 2026.11.23` (`yt_dlp/extractor/vimeo.py`, licença Unlicense).

---

## 2. URLs

### 2.1 Rotas que funcionam

| Forma | Exemplo |
|---|---|
| Vídeo | `https://vimeo.com/1236237071` |
| Vídeo não listado (com código) | `https://vimeo.com/392479337/a52724358e` |
| Player embutido | `https://player.vimeo.com/video/1236237071` |
| Player embutido não listado | `https://player.vimeo.com/video/392479337?h=a52724358e` |
| Vídeo dentro de canal | `https://vimeo.com/channels/staffpicks/1236237071` |
| Vídeo dentro de grupo | `https://vimeo.com/groups/<nome>/videos/<id>` |
| Vídeo dentro de showcase/álbum | `https://vimeo.com/showcase/<id>/video/<id>` |

Todas viram UM pedido à página do player: `https://player.vimeo.com/video/<id>` (com `?h=<código>`
no não listado). A página `vimeo.com/<id>` **nunca** é pedida: em 30/11/2026 ela devolvia um
desafio do Cloudflare ("confirm that you're a human") para o Savor.

### 2.2 Rotas recusadas (`UnsupportedUrl`, código CLI `2`, sem acessar a rede)

- canal (`/channels/<nome>`);
- showcase ou álbum (`/showcase/<id>`, `/album/<id>`);
- grupo (`/groups/<nome>`);
- evento ao vivo (`/event/<id>`);
- perfil (`/<usuário>`);
- Vimeo On Demand (`/ondemand/<nome>`).

A mensagem diz "ainda não suportado" e pede o endereço de um vídeo.

### 2.3 URL canônica (`CanonicalUrl`)

`https://vimeo.com/<id>`, ou `https://vimeo.com/<id>/<código>` no vídeo não listado. O código vem
de `video.unlisted_hash` ou, se faltar, do endereço pedido.

---

## 3. Tipos de recurso

- `MediaKind::Video`: o único produzido.
- `MediaKind::Playlist` e `MediaKind::Live` **não são produzidos**: canal, showcase, grupo, perfil
  e evento ao vivo são recusados (seção 2.2). Vídeo com `live_event` em andamento
  (`pending`, `active`, `started`) também é recusado.

---

## 4. Autenticação

- **Modo AnonymousAuth (padrão):** nenhum cookie; `User-Agent: Savor/1.0`.
- **Modo Netscape (`--cookies`, S0189):**
  - o cabeçalho `Cookie` (cookies do arquivo para `.vimeo.com`) vai SOMENTE no pedido da página do
    player; nunca para o CDN (`vimeocdn.com`), nunca em `MediaFormat.http_headers`, no plano, no
    `--dry-run` ou no SQLite;
  - medido em 30/11/2026: com um cookie de sessão `vimeo` inventado, o player responde 200 e marca
    `user.logged_in: 0` (ignora a sessão). O Savor baixa sem login e o recurso sai com o aviso
    `cookies_expired_warning` (a CLI mostra "os cookies do Vimeo não foram aceitos...");
  - página recusada com cookies (401/403 sem texto conhecido, ou ida para `/log_in`) → UMA nova
    tentativa SEM cookies: se abrir, sai com o aviso; se não, `AuthenticationRequired` (código `4`)
    pedindo um `cookies.txt` novo. No máximo 2 pedidos à página, sem laço;
  - verificação de conexão, 404, 429 e 5xx não dependem de cookie: não há nova tentativa;
  - `--cookies` inexistente ou malformado → código `4`, sem mostrar o conteúdo do arquivo;
  - login real **não foi provado** (nenhuma conta usada).
- **Senha de vídeo:** a página do player volta `view == 4` → `AuthenticationRequired`
  (código CLI `4`). O Savor ainda não envia senha de vídeo.

---

## 5. Fluxo de resolução

1. `GET https://player.vimeo.com/video/<id>[?h=<código>]` (HTML, `Savor/1.0`).
2. Lê `window.playerConfig = {...}` (JSON, sem executar JavaScript; nenhum sandbox/QuickJS é usado).
3. Endereço da master HLS: `request.files.hls.cdns[default_cdn].avc_url` (só H.264; `url` se faltar).
4. `GET` da master HLS no CDN (`vod-adaptive-ak.vimeocdn.com`), sem cookie.
5. `GET` da primeira lista de mídia de vídeo, só para conferir DRM (`EXT-X-KEY`).
6. Cada lista de mídia vira um formato: vídeo (sem áudio quando a variante aponta um grupo de
   áudio separado) e áudio (`EXT-X-MEDIA:TYPE=AUDIO`). Vídeo do maior para o menor.

São 3 pedidos por vídeo (página, master, uma lista de mídia). O download da mídia é do motor.

---

## 6. Formatos e DRM

**Medido em 30/11/2026:** `request.files.progressive` vem vazio (nenhum MP4 progressivo). O "DASH"
de `request.files.dash` é um JSON (`playlist.json`), não um MPD, e não é usado.

| Formato | Protocolo | Exemplo (vídeo `1236237071`) |
|---|---|---|
| `hls-1080p`, `hls-720p`, `hls-360p`, `hls-240p` | `Hls` (lista de mídia fMP4, só vídeo H.264) | 1920x1080 a 426x240 |
| `hls-audio-high` | `Hls` (lista de mídia fMP4, só áudio AAC) | `mp4a.40.2`, estéreo |
| `http-<qualidade>` | `Direct` (MP4 com áudio) | só se o Vimeo voltar a mandar progressivo |

O motor (`savor-core`, commit `feat(core): juntar video e audio HLS separados`) baixa a lista de
vídeo e a de áudio cada uma no seu arquivo e junta com o ffmpeg (`MergeVideoAudio`) num MP4 com
1080p e AAC. Vídeo sem trilha de áudio (ex.: o não listado `392479337`) baixa a lista de vídeo
sozinha.

**DRM (sem contorno):** lista HLS com `EXT-X-KEY`/`EXT-X-SESSION-KEY` `SAMPLE-AES`, FairPlay
(`skd://`, `com.apple.streamingkeydelivery`), Widevine ou PlayReady → `DrmProtected`
(código CLI `5`). AES-128 comum não é DRM. Caso real: o vídeo oficial do Vimeo `76979871` vem
cifrado com FairPlay; o próprio yt-dlp 2026.11.23 também recusa ("This format is DRM protected").
A presença do bloco `request.drm` na configuração **não** é sinal de DRM: ele aparece em todos os
vídeos, inclusive nos sem cifra.

---

## 7. Erros (`ExtractError`)

| Situação | Erro | Código CLI |
|---|---|---|
| 404 "This video does not exist." | `ExtractionFailed` (404) | `6` |
| 401/403 "We couldn't verify the security of your connection" | `VIMEO_CONNECTION_CHECK` | `5` |
| 403 "Because of its privacy settings, this video cannot be played here" | `UnsupportedUrl` | `2` |
| outro 403 ("isn't available") | `ExtractionFailed` | `6` |
| 401 sem o texto da verificação | `AuthenticationRequired` | `4` |
| `view == 4` (senha) | `AuthenticationRequired` | `4` |
| 429 | `VIMEO_RATE_LIMITED` (`RateLimit`), cita o `Retry-After` só se for seguro; UM pedido | `6` |
| 5xx | `VIMEO_SERVER_ERROR` (`Network`) | `6` |
| outro 4xx, página sem `playerConfig` | `ExtractionFailed` | `6` |
| CDN recusa a master ou a lista de mídia | `VIMEO_CDN_ERROR` (`Network`) | `6` |
| DRM | `DrmProtected` | `5` |
| rota recusada | `UnsupportedUrl` | `2` |

**Verificação de conexão (401):** alguns vídeos (ex.: `859028877`, `144579403/ec02229140`) só
abrem para um cliente que se pareça com um navegador (impressão TLS). O yt-dlp passa porque se
passa pelo Chrome (`curl_cffi`). O Savor **não** se passa por navegador: recusa com mensagem
clara e não tenta de novo. O mesmo 401 aparece para vídeo não listado pedido sem o código.

---

## 8. Fixtures e testes

- `fixtures/extractors/vimeo/`: gravadas do site real em 30/11/2026 com `Savor/1.0` e enxugadas
  (só os campos usados; sem IP, sem token, sem cookie; assinaturas do CDN trocadas por
  `fixture`; listas de mídia com 3 segmentos):
  - `public_*` (vídeo `1236237071`), `unlisted_*` (`392479337/a52724358e`), `drm_*` (`76979871`);
  - `password_page.html` (`68375962`), `not_found_page.html`, `embed_restricted_page.html`,
    `connection_check_page.html`.
- `crates/savor-testkit/tests/vimeo_extractor_test.rs`: rotas, parser, DRM, senha, matriz de
  erros e "rota recusada não acessa a rede" (sem rede).
- `crates/savor/tests/integration.rs`: `vimeo_live_*` (`#[ignore]`, acessam o Vimeo):
  `cargo test --workspace --locked -- --ignored vimeo`.
- Prova: [docs/provas/vimeo.md](../provas/vimeo.md).

---

## 9. Critérios de Aceite

- S0188: download real pela CLI com prova (vídeo 1080p + áudio AAC juntados, não listado), DRM
  recusado com código 5, rotas recusadas com código 2. Feito em 30/11/2026.
- S0189: cookies Netscape escopados à página do player, aviso e nova tentativa única sem cookies,
  matriz de erros completa (testes sem rede), teste ao vivo com cookies inventados, canary
  (`VIMEO_CANARY_URL`), `health.json`, `HEALTH.md` e `savor extractor health/show`. Feito em
  30/11/2026.
