# Extractor Spec: Steam

Ficha do extrator da Steam, no formato de `31_TEMPLATE_DE_EXTRACTOR.md`.
Reescrita na S0246 (30/11/2026) a partir do site real. A versão anterior descrevia um extrator que
inventava URLs (MP4 4K direto, `/api/appdetails`, QuickJS, cookie de idade inventado) e se dizia
`stable` sem prova; ela foi descartada.

---

## 1. Identidade

- **ID do extrator:** `steam`
- **Plataforma:** Steam (Valve)
- **Domínios aceitos:** `store.steampowered.com`, `steamcommunity.com`, `www.steamcommunity.com`.
  (`steamvideo.com`, da ficha antiga, não foi encontrado em uso e saiu.)
- **Estado de maturidade:** `stable` desde 30/11/2026 (S0246), com as limitações da seção 7 e de
  `docs/extractors/health.json`. Prova em [`docs/provas/steam.md`](../provas/steam.md).
- **Fluxo estudado em:** `yt-dlp 2026.11.23` (`yt_dlp/extractor/steam.py`, licença Unlicense).

---

## 2. URLs Suportadas

### 2.1 Rotas que funcionam

| Forma | Padrão | Exemplo |
|---|---|---|
| Jogo/app na loja | `store.steampowered.com/app/<id>[/<nome>]` | `https://store.steampowered.com/app/105600/Terraria/` |
| Verificação de idade (vira a mesma rota) | `store.steampowered.com/agecheck/app/<id>` | `https://store.steampowered.com/agecheck/app/339800/` |

Viram UM pedido à página `https://store.steampowered.com/app/<id>/` e, para cada trailer, um pedido
à master HLS e um à primeira lista de mídia (para conferir DRM), no CDN `video.fastly.steamstatic.com`.

### 2.2 Rotas recusadas sem acessar a rede (`UnsupportedUrl`, código CLI `2`)

- Item da comunidade/oficina (`steamcommunity.com/sharedfiles/filedetails/?id=<id>` ou
  `/sharedfiles/filedetails/<id>`). Medido em 30/11/2026: o vídeo de um item, quando há, é do
  YouTube (`rgMovieFlashvars` `YOUTUBE_VIDEO_ID` ou `<iframe class="movieFrame modal">`), e a
  comunidade respondia HTTP 429 a pedidos com o cabeçalho `Accept-Encoding` (com o `curl`: com ele
  429, sem ele 200). O cliente HTTP do Savor (`savor-net`) sempre manda `Accept-Encoding: identity`,
  então a leitura da página não era confiável. A mensagem explica que o vídeo é do YouTube e pede o
  endereço do YouTube.
- Transmissão ao vivo (`steamcommunity.com/broadcast/watch/<steamid>`): ver seção 6.3.
- Pacote, bundle, DLC, curador, desenvolvedora, editora e franquia na loja.
- Perfil, grupo, mercado, listas de vídeos/capturas de um jogo na comunidade.
- Qualquer outra página da Steam ("ainda não suportado").

### 2.3 URL canônica (`CanonicalUrl`)

`https://store.steampowered.com/app/<id>/` (o nome do jogo no endereço é descartado). Os trailers de
uma galeria usam a mesma URL canônica do jogo.

---

## 3. Tipos de recurso

- **`MediaKind::Video`**: jogo com UM trailer na página.
- **`MediaKind::Gallery`**: jogo com vários trailers; um filho `MediaKind::Video` por trailer, na
  ordem da página, com o título `<jogo> [Trailer <n>]` (como a playlist do yt-dlp).
- Capturas de tela da loja não são baixadas (fora do escopo desta caixa).

---

## 4. Autenticação

### 4.1 Modo AnonymousAuth (padrão)

- Sem cookie, sem conta, `User-Agent: Savor/1.0`. Nenhum pedido se passa por navegador, nenhuma
  chave de API, nenhum cookie inventado.
- **Verificação de idade:** medido em 30/11/2026, só jogo de conteúdo adulto pede (ex.: app
  `339800`). A Steam manda para `/agecheck/app/<id>` e de lá para o login. Não há caminho público sem
  conta. O yt-dlp manda cookies de data de nascimento inventados (`birthtime`, `lastagecheckage`,
  `wants_mature_content`); o Savor **não** faz isso e recusa com `AuthenticationRequired` (código 4).
  Jogos de classificação alta comuns (Red Dead Redemption 2, The Witcher 3, Cyberpunk 2077, GTA V,
  Resident Evil 4) abriram sem verificação.

### 4.2 Modo Netscape CookieJar (`--cookies`)

- O cabeçalho `Cookie` vai **só** no pedido da página da loja. Nunca para o CDN
  (`steamstatic.com`), nunca em `MediaFormat.http_headers`, no plano, no `--dry-run` ou no SQLite.
- Sessão: cookie `steamLoginSecure`. A página diz se a conta foi aceita em
  `data-userinfo` (`"logged_in":true|false`).
- Medido em 30/11/2026: com `steamLoginSecure` inventado, a loja responde 200 com a página anônima
  (`logged_in:false`). O recurso sai com o aviso `cookies_expired_warning`, sem nova tentativa.
- Página recusada com cookies (401/403, ida para o login ou para a verificação de idade) → UMA nova
  tentativa sem cookies. Se abrir, sai com o aviso; se não, `AuthenticationRequired` (código 4)
  pedindo um `cookies.txt` novo. No máximo 2 pedidos à página, sem laço.
- Um `cookies.txt` exportado do navegador de quem já confirmou a idade traz os cookies reais dessa
  pessoa; o Savor só repassa o que está no arquivo. Login real não foi provado (nenhuma conta usada).

---

## 5. Fluxo de resolução

1. Classifica a URL (seção 2).
2. Pede a página da loja. Fim do redirecionamento:
   - `/login` ou `/agecheck` → verificação de idade (código 4);
   - outra página que não é o app pedido (ex.: a página inicial, para app inexistente) →
     `ExtractError::ExtractionFailed` "não encontrado" (código 6).
3. Lê o atributo `data-props` de `<div class="gamehighlight_desktopcarousel">`: JSON (com
   entidades HTML) com `appName` e `trailers[]` (`hlsManifest`, `dashManifests[]`, `poster`,
   `thumbnail`, `statsURL`).
4. Para cada trailer: baixa a master HLS e a primeira lista de mídia de vídeo (DRM), sem cookie.
5. Monta o recurso (seção 3).

**Sandbox de JS:** não é usado. Tudo vem do HTML e das listas HLS.

---

## 6. Formatos, qualidades e DRM

### 6.1 Formatos (medido em 30/11/2026)

- Sem MP4/WebM direto na página.
- Master HLS `hls_264_master.m3u8`: variantes de vídeo fMP4 H.264 `1920x1080`, `1280x720`,
  `854x480`, `640x360`, todas com `AUDIO="audio"`, e uma lista de áudio AAC estéreo 48 kHz.
- Cada lista de mídia vira um formato `Protocol::Hls`: vídeo sem áudio (`hls-1080p`, ...) e áudio
  (`hls-audio-audio`, `m4a`). O Savor baixa o melhor vídeo e o áudio e junta com o ffmpeg
  (`MergeVideoAudio`, commit `8c77871`).
- As listas HLS apontam os **mesmos pedaços** do DASH H.264 (`dash_h264/chunk-stream*.m4s`): o HLS
  dá o mesmo vídeo e o mesmo áudio do DASH H.264. O DASH AV1 (`dash_av1.mpd`) tem a mesma resolução e
  a mesma taxa declarada; não é usado (o caminho DASH do `savor-download` junta vídeo e áudio no
  mesmo arquivo, defeito conhecido).

### 6.2 DRM

O Savor não contorna DRM. Lista HLS com `#EXT-X-KEY`/`#EXT-X-SESSION-KEY` `SAMPLE-AES`, FairPlay
(`skd://`), Widevine ou PlayReady → `ExtractError::DrmProtected` (código 5). AES-128 simples não é
DRM. Nenhum trailer medido tem DRM; o teste usa listas reais com uma chave acrescentada (sintético).

### 6.3 Transmissão ao vivo (recusada)

Medido em 30/11/2026 com `steamcommunity.com/broadcast/watch/76561199073851486` (no ar): a rota
`/broadcast/getbroadcastmpd/?steamid=<id>` devolve, sem conta, um `hls_url` com vídeo e áudio em
listas HLS separadas. O motor ainda não grava e junta duas listas ao vivo ao mesmo tempo (o caminho
de lista única do `savor-download` grava o áudio por cima do vídeo). Recusa com código 2 até o motor
ganhar isso (mudança no `savor-download`, fora desta caixa).

---

## 7. Erros conhecidos e mapeamento

| Condição remota | Resposta | Erro Savor | Código CLI |
|---|---|---|---|
| App inexistente | 302 para a página inicial | `ExtractError::ExtractionFailed` (não encontrado) | 6 |
| Página 404/410 | 404/410 | `ExtractError::ExtractionFailed` | 6 |
| Verificação de idade / login | ida para `/agecheck` ou `/login` | `ExtractError::AuthenticationRequired` | 4 |
| Acesso recusado | 401/403 | `ExtractError::AuthenticationRequired` | 4 |
| Limite de pedidos | 429 (+ `Retry-After`, sem laço) | `STEAM_RATE_LIMITED` | 6 |
| Erro de servidor | 5xx | `STEAM_SERVER_ERROR` | 6 |
| Outro 4xx | 4xx | `ExtractError::ExtractionFailed` | 6 |
| Página sem carrossel / sem trailer | 200 | `ExtractError::ExtractionFailed` | 6 |
| CDN recusa a master | não-2xx | `STEAM_CDN_ERROR` | 6 |
| CDN recusa pedaço por um tempo (galeria com vários downloads simultâneos) | 503 (ou outro status transitório) | repetido pelo baixador HLS: até `download.retries` vezes (padrão 8), espera crescente, `Retry-After` até 60 s (S0246b, 03/12/2026); se não passar, `HLS_SEGMENT_FETCH_FAILED` "depois de 9 tentativas" | 0 (ou 6) |
| DRM | `SAMPLE-AES`/FairPlay/Widevine | `ExtractError::DrmProtected` | 5 |
| Oficina/comunidade, ao vivo, outras rotas | — (sem rede) | `ExtractError::UnsupportedUrl` | 2 |

Limitações: login real não provado; ao vivo, capturas de tela e itens da oficina não baixam; a
Steam pode mudar o carrossel da página sem aviso.

Galeria com a concorrência padrão (4 downloads simultâneos): baixa inteira desde 03/12/2026
(S0246b). Antes, o CDN respondia HTTP 503 em pedaços e o baixador HLS não repetia; o contorno
`--concurrency 1` não é mais preciso. Prova: `105600` (5 de 5, mesmos bytes da prova antiga) e
`1157390` (6 de 6), em `docs/provas/steam.md`, seção S0246b.

---

## 8. Fixtures e testes

- `fixtures/extractors/steam/` (gravadas do site real em 30/11/2026, `Savor/1.0`, sem cookie,
  enxutas sem trocar valores; sem token, cookie ou assinatura):
  - `store_terraria_page.html` (app `105600`, 5 trailers) e `store_single_trailer_page.html`
    (app `1817070`, 1 trailer): título, `data-userinfo` e carrossel;
  - `hls_master.m3u8`, `hls_video.m3u8`, `hls_audio.m3u8` (trailer `1114648825`; listas de mídia
    com 3 segmentos).
- Testes sem rede: `crates/savor-testkit/tests/steam_extractor_test.rs`.
- Testes ao vivo (`#[ignore]`): `steam_live_*` em `crates/savor/tests/integration.rs`
  (`cargo test --workspace --locked -- --ignored steam`).

---

## 9. Critérios de Aceite

1. Download real pela CLI de um trailer na maior qualidade com áudio (`docs/provas/steam.md`).
2. Ligado em `resolve_resource` e `online_descriptors`; canary `STEAM_CANARY_URL`.
3. Cookies só na página; aviso e no máximo UMA nova tentativa sem cookies.
4. Matriz de erros tipados sem rede; recusas de idade (4), DRM (5) e rotas (2) com teste.
5. Entrada `stable` em `health.json` e linha em `HEALTH.md`.
