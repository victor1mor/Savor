# Extractor Spec: Twitch

Ficha do extrator da Twitch, no formato de `31_TEMPLATE_DE_EXTRACTOR.md`.
Reescrita na S0184 (30/11/2026) a partir do site real. A versão anterior descrevia um extrator que
inventava a URL do Usher e se dizia `stable` sem prova; ela foi descartada.

---

## 1. Identidade

- **ID do extrator:** `twitch`
- **Plataforma:** Twitch
- **Domínios aceitos:** `twitch.tv`, `www.twitch.tv`, `m.twitch.tv`, `go.twitch.tv`, `clips.twitch.tv`.
  - `gql.twitch.tv` e `usher.ttvnw.net` são usados por dentro, mas não são páginas: não entram no descritor.
- **Estado de maturidade:** `stable` desde 30/11/2026 (S0185), com as limitações da seção 9.
  - O download real foi provado na S0184.
  - Cookies, matriz de erros, canary (`TWITCH_CANARY_URL`) e `health.json` entraram na S0185.
- **Fluxo estudado em:** `yt-dlp 2026.11.23` (`yt_dlp/extractor/twitch.py`, licença Unlicense).

---

## 2. URLs

### 2.1 Rotas que funcionam

| Forma | Exemplo |
|---|---|
| VOD | `https://www.twitch.tv/videos/5938473` (também `v5938473`, `?t=...`) |
| VOD antigo | `https://www.twitch.tv/<canal>/v/<id>` |
| Clipe | `https://clips.twitch.tv/FaintLightGullWholeWheat` |
| Clipe com canal | `https://www.twitch.tv/<canal>/clip/<slug>`, `https://clips.twitch.tv/<canal>/<slug>` |
| Clipe sem canal | `https://www.twitch.tv/clip/<slug>` |
| Clipe embutido | `https://clips.twitch.tv/embed?clip=<slug>` |
| Canal ao vivo | `https://www.twitch.tv/<canal>` |
| Outros hosts | `m.`, `go.twitch.tv` |

### 2.2 Rotas recusadas (`UnsupportedUrl`, código CLI `2`, sem acessar a rede)

- lista de vídeos do canal (`/<canal>/videos`);
- coleção (`/collections/<id>`);
- outras páginas de canal (`/<canal>/about`, `/<canal>/schedule`...).

A mensagem diz "ainda não suportada" e pede o endereço de um vídeo.
Rotas de sistema (`/directory`, `/settings`...) não são reconhecidas.

---

## 3. Tipos de recurso

| Rota | Recurso | Origem da mídia |
|---|---|---|
| VOD | `MediaKind::Video` | manifesto HLS mestre do Usher (`/vod/<id>.m3u8`) |
| Clipe | `MediaKind::Video` | MP4 direto do CDN, com `sig` e `token` na URL |
| Canal ao vivo | `MediaKind::LiveStream` (o "Live" do domínio) | manifesto HLS mestre do Usher (`/api/channel/hls/<canal>.m3u8`) |

`MediaKind::Playlist` **não é produzido**: lista de vídeos e coleção são recusadas (seção 2.2).

**JS sandbox (QuickJS):** não é usado. A Twitch responde JSON e M3U8 puros.

---

## 4. Fluxo de resolução e rede

São 3 pedidos (2 no clipe):

1. **Página pública** `https://www.twitch.tv/...` (o clipe usa `https://www.twitch.tv/clip/<slug>`,
   porque `clips.twitch.tv` não traz o Client-ID). O Savor lê o `clientId="..."` do script da página.
2. **GraphQL** `POST https://gql.twitch.tv/gql`, com `Client-ID` (o da página) e uma consulta própria:
   - VOD: `video(id)` + `videoPlaybackAccessToken(id)`;
   - clipe: `clip(slug)` com `videoQualities`, `assets` e `playbackAccessToken`;
   - canal: `user(login) { stream }` + `streamPlaybackAccessToken(channelName)`.
3. **Usher** (VOD e canal): `https://usher.ttvnw.net/...m3u8?...&sig=<assinatura>&token=<token>`.
   O mestre lista as variantes reais; elas viram um formato HLS cada.

### 4.1 Client-ID — decisão do dono do projeto (30/11/2026)

- Sem `Client-ID`, o GraphQL responde HTTP 400 ("The Client-ID header is missing").
- A página não tem a URL do vídeo; o tocador web monta tudo pelo GraphQL.
- O Client-ID usado é o do **site web** da Twitch, que a própria página entrega a qualquer visitante.
- Ele é **lido da página a cada resolução**. Não há Client-ID fixo no código.
- Isto é o Savor se apresentar como o cliente web da Twitch.
  Foi aprovado pelo dono ("Sim, ler da página").
- O yt-dlp 2026.11.23 faz diferente: usa, fixo, o Client-ID de outro aplicativo da Twitch.

### 4.2 Sem cookies (`AnonymousAuth`)

- É o modo normal. VOD público, clipe e canal ao vivo abrem sem conta.
- O User-Agent é sempre `Savor/1.0`. Não há imitação de navegador nem desafio anti-robô.
- Sem login, a Twitch limita a `FULL_HD` (1080p). `QUAD_HD`/`ULTRA_HD` pedem login (campo `maximum_resolution_reasons` do token).

### 4.3 Com `--cookies` (arquivo Netscape)

- O cabeçalho `Cookie` vai **somente** no pedido da página `www.twitch.tv`.
- O cookie `auth-token`, se existir, vira `Authorization: OAuth <valor>` **somente** no GraphQL (como faz o site).
- Nada vai para o Usher, para o CDN dos segmentos/clipes nem para `MediaFormat.http_headers`.
- O valor do `auth-token` só é usado se for texto seguro (letras, números, `-` e `_`); senão, é ignorado.

### 4.4 Token de login recusado (S0185)

- Se o GraphQL recusar o token (HTTP 401, "The Authorization token is invalid"), o Savor faz **UMA** nova tentativa **sem** ele.
- Se abrir, o recurso sai com o aviso `cookies_expired_warning` em `extra_metadata` (a CLI mostra o aviso).
- Se o GraphQL recusar de novo, a saída é `ExtractionFailed` (código `6`, Client-ID recusado). São no máximo 2 pedidos ao GraphQL, sem laço.
- Medido em 30/11/2026: `auth-token` inventado → 401 no GraphQL; a página continua 200 com o Client-ID.
- O valor do token nunca aparece em mensagem de erro, no recurso, no plano nem no SQLite.

---

## 5. Formatos, seleção, título e DRM

- **VOD e canal (HLS):** um formato por variante do mestre, já ordenado do melhor para o pior.
  - O plano HLS pega o primeiro: a "Source" (grupo `chunked`, id `hls-source`), depois altura, fps e banda.
  - `hls-<nome>` para os outros (`hls-720p`, `hls-480p`...); `hls-audio_only` vem por último (`MediaKind::Audio`).
  - Codecs pedidos ao Usher: `h265,h264`. O AV1 fica de fora: o Savor junta os segmentos num arquivo só, e AV1 em MPEG-TS não é bem suportado.
  - A saída do VOD é `.ts` (MPEG-TS, como a Twitch entrega).
- **Clipe (direto):** `mp4-<altura>` (paisagem) e `portrait-<altura>` (retrato, prioridade menor).
  - A URL leva `sig` e `token`. Sem eles, o CDN responde 401 (medido em 30/11/2026).
  - O token é o de reprodução, curto (cerca de 20 h) e anônimo; não é cookie.
- **URL canônica (`CanonicalUrl`):** `https://www.twitch.tv/videos/<id>` (VOD), `https://clips.twitch.tv/<slug>` (clipe), `https://www.twitch.tv/<canal>` (ao vivo).
- **Título:** `title`, com espaços juntados e até 200 caracteres. Canal: `<nome> (ao vivo): <título>`.
- **`extra_metadata`:** `duration`, `broadcast_type`, `created_at`, `game` (VOD); `duration`, `slug`, `curator` (clipe); `is_live`, `stream_type`, `started_at` (canal).
- **Criador:** `owner`/`broadcaster`/`user` (`displayName`, `id`, `https://www.twitch.tv/<login>`).
- **DRM:** `#EXT-X-KEY`/`#EXT-X-SESSION-KEY` com `SAMPLE-AES` ou `KEYFORMAT` de DRM vira `DrmProtected` (código `5`).
  A Twitch real não usa DRM; o caso é testado com manifesto sintético.

---

## 6. Erros (`ExtractError`) e códigos da CLI

| Situação | Erro | Código |
|---|---|---|
| VOD inexistente ou removido (`video: null`, Usher 404/410) | `ExtractionFailed` | 6 |
| Clipe inexistente (`clip: null`) | `ExtractionFailed` | 6 |
| Canal inexistente (`user: null`) | `ExtractionFailed` | 6 |
| Canal fora do ar (`stream: null`, Usher 404) | `ExtractionFailed` ("não está ao vivo") | 6 |
| Página sem Client-ID | `ExtractionFailed` | 6 |
| GraphQL recusa o Client-ID (400/401 sem login) | `ExtractionFailed` | 6 |
| GraphQL recusa o `auth-token` (401) e aceita sem login | sucesso com `cookies_expired_warning` | 0 |
| GraphQL recusa com e sem login | `ExtractionFailed` (2 pedidos, sem laço) | 6 |
| GraphQL 200 que não é JSON, ou com `errors` | `ExtractionFailed` (`rate limit` em `errors` vira `TWITCH_RATE_LIMITED`) | 6 |
| Sem token de reprodução | `ExtractionFailed` | 6 |
| Usher 403 com outro `error_code` | `ExtractionFailed` (mostra o código) | 6 |
| Outro 4xx (página, GraphQL, Usher) | `ExtractionFailed` | 6 |
| `--cookies` inexistente ou malformado | `AuthenticationRequired`, sem vazar o valor | 4 |
| Token com `authorization.forbidden` | `AuthenticationRequired` | 4 |
| Só para inscritos (Usher 403 `vod_manifest_restricted` / `unauthorized_entitlements`) | `AuthenticationRequired` | 4 |
| 429 (com `Retry-After`) | `rate_limit("TWITCH_RATE_LIMITED")`, um pedido só | 6 |
| 5xx | `network("TWITCH_SERVER_ERROR")` | 6 |
| Manifesto com DRM | `DrmProtected` | 5 |
| Rota recusada | `UnsupportedUrl` | 2 |

---

## 7. Fixtures e testes

- **Fixtures:** `fixtures/extractors/twitch/`, gravadas do site real em 30/11/2026.
  - Assinatura e token de reprodução trocados por texto fixo (`assinatura-removida-da-fixture`).
  - Sem o IP do usuário (`USER-IP`) nem `SERVING-ID` no manifesto.
  - As URLs assinadas das variantes ao vivo foram trocadas por caminhos fixos.
  - Sem cookie.
- **Testes sem rede:** `crates/savor-testkit/tests/twitch_extractor_test.rs` (rotas, Client-ID da página,
  parser de cada fixture, ordem dos formatos, fluxo página → GraphQL → Usher com HTTP falso, recusas,
  escopo do cookie e do `auth-token`, token recusado, matriz de erros).
- **CLI:** `crates/savor-cli/tests/cli_tests.rs` (`extractor list/health/show`, rotas recusadas, `--cookies` inexistente/malformado).
- **Testes ao vivo (`#[ignore]`):** `twitch_live_*` em `crates/savor/tests/integration.rs`.

  ```powershell
  cargo test --workspace --locked -- --ignored twitch
  ```

  O do canal ao vivo precisa de um canal no ar:

  ```powershell
  $env:SAVOR_TWITCH_LIVE_URL = "https://www.twitch.tv/<canal no ar>"
  ```

- **Prova:** `docs/provas/twitch.md`.

---

## 8. Critérios de Aceite

- **S0184 (feita, 30/11/2026):** VOD (Source), clipe e canal ao vivo baixados pela CLI, com prova em `docs/provas/twitch.md`.
- **S0185 (feita, 30/11/2026):**
  - cookie só na página e `auth-token` só no GraphQL; nada no Usher, CDN, plano ou SQLite;
  - token recusado com UMA nova tentativa sem login e aviso;
  - matriz de erros completa nos testes sem rede;
  - `--cookies` inexistente ou malformado dá código `4`, sem vazar segredo;
  - teste ao vivo com cookies inventados (`twitch_live_fake_cookies_download`);
  - canary `TWITCH_CANARY_URL`, `health.json` e `HEALTH.md` com estado `stable`.

## 9. Limitações conhecidas

- **Ao vivo, o arquivo não é limpo:**
  - começa com cerca de 30 s de propaganda que a Twitch insere para quem não está logado;
  - na troca propaganda → transmissão, o arquivo ganha um segundo segmento de inicialização e um salto de tempo;
  - o `ffmpeg` decodifica tudo, mas avisa de "dts" fora de ordem;
  - isso vem do baixador HLS ao vivo do Savor, que junta os pedaços sem tratar `#EXT-X-DISCONTINUITY`.
- A saída HLS ao vivo é fMP4 dentro de um arquivo `.ts` (nome dado pelo Savor a todo HLS).
- Lista de vídeos do canal e coleção ainda não são suportadas.
- Conteúdo só para inscritos e login real não foram provados ao vivo (nenhuma conta usada).
- Depende do Client-ID do site web e de consultas GraphQL próprias. Se a Twitch mudar, falha com código `6`.
