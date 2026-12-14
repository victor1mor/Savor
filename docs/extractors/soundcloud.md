# Extractor Spec: SoundCloud

Ficha do extrator do SoundCloud, no formato de `31_TEMPLATE_DE_EXTRACTOR.md`.
Reescrita na S0192 (30/11/2026) a partir do site real. A versão anterior descrevia um extrator que
inventava URLs (MP3 progressivo fixo, Opus 160k, download original lossless, feed de perfil,
QuickJS) e se dizia `stable` sem prova; ela foi descartada.

---

## 1. Identidade

- **ID do extrator:** `soundcloud`
- **Plataforma:** SoundCloud
- **Domínios aceitos:** `soundcloud.com`, `www.soundcloud.com`, `m.soundcloud.com`,
  `on.soundcloud.com` (link curto).
- **Domínios acessados:** `soundcloud.com` (página), `api-v2.soundcloud.com` (API do site web),
  `on.soundcloud.com` (só o salto do link curto). A mídia vem do CDN
  (`playback.media-streaming.soundcloud.cloud`, `cf-hls-media.sndcdn.com`, `cf-media.sndcdn.com`).
- **Estado de maturidade:** `stable` desde 30/11/2026 (S0193), com as limitações de
  `docs/extractors/health.json`. O download real foi provado na S0192; cookies, matriz de erros,
  canary (`SOUNDCLOUD_CANARY_URL`) e `health.json` entraram na S0193.
- **Fluxo estudado em:** `yt-dlp 2026.11.23` (`yt_dlp/extractor/soundcloud.py`, licença Unlicense).

---

## 2. URLs

### 2.1 Rotas que funcionam

| Forma | Exemplo |
|---|---|
| Faixa pública | `https://soundcloud.com/giovannisarani/mezzo-valzer` |
| Faixa privada (link com código `s-`) | `https://soundcloud.com/jaimemf/youtube-dl-test-video-a-y-baw/s-8Pjrp` |
| Endereço móvel | `https://m.soundcloud.com/<artista>/<faixa>` |
| Link curto | `https://on.soundcloud.com/ZCm4qxzd344ik8HxZT` |
| Set / álbum / EP público | `https://soundcloud.com/the-concept-band/sets/the-royal-concept-ep` |

- Faixa e set viram UM pedido à página pública em `https://soundcloud.com/...` (o host móvel é
  trocado; parâmetros como `utm_source`, `si`, `ref` são descartados).
- Link curto: UM pedido a `on.soundcloud.com/<código>` (responde 302 para a faixa). Destino fora de
  `soundcloud.com` é recusado sem repetir o endereço inteiro.

### 2.2 Rotas recusadas (`UnsupportedUrl`, código CLI `2`, sem acessar a rede)

- perfil e suas abas (`/<artista>`, `/tracks`, `/albums`, `/sets`, `/likes`, `/reposts`...);
- set privado (`/<artista>/sets/<nome>/s-<código>`): não provado;
- endereço da API (`api.soundcloud.com/tracks/<id>`), player embutido (`w.soundcloud.com`),
  rotas do portal (`/discover`, `/search`, `/stream`, `/stations`...).

A mensagem diz "ainda não suportado" e pede o endereço de uma faixa ou de um set público.

### 2.3 URL canônica (`CanonicalUrl`)

`permalink_url` da faixa ou do set (`https://soundcloud.com/<artista>/<faixa>`), com `/s-<código>`
no fim na faixa privada.

---

## 3. Tipos de recurso

- **`MediaKind::Audio`:** uma faixa, com um formato por `media.transcodings` utilizável.
- **`MediaKind::Playlist`:** set público. Cada faixa baixável vira uma filha (sem formatos) com o
  endereço público dela; a CLI resolve cada filha de novo. Faixa do set só para assinantes Go+ ou
  bloqueada no país fica de fora, com o aviso `playlist_incomplete` (a CLI mostra "Aviso: playlist
  incompleta"). Faixas que a página traz só como id são completadas por
  `api-v2.soundcloud.com/tracks?ids=...` (50 por pedido, no máximo 10 pedidos).

---

## 4. Autenticação e sessão

### 4.1 Modo anônimo (AnonymousAuth, o único provado)

- Sem cookie, sem conta, `User-Agent: Savor/1.0`. Nenhum pedido se passa por navegador: a página
  e a API respondem normalmente com esse nome (medido em 30/11/2026).
- **`client_id` (decisão do dono, 30/11/2026, "Ler da página"):** a API responde 401 sem ele. O
  Savor lê o `apiClient.id` do `__sc_hydration` da própria página da faixa, A CADA resolução, e o
  envia só aos pedidos de `api-v2.soundcloud.com`. Nada fica fixo no código, nas fixtures, no
  recurso, no plano ou no banco. É se apresentar como o cliente web do SoundCloud (o yt-dlp faz o
  mesmo, lendo dos scripts da página). A alternativa oficial (API pública registrada) exige a
  assinatura Artist Pro e um app do próprio dono.

### 4.2 Cookies Netscape (`--cookies`)

- `Cookie` SÓ no pedido da página (`soundcloud.com`).
- Token de login (cookie `oauth_token`) SÓ nos pedidos da API (`api-v2.soundcloud.com`), como
  `Authorization: OAuth <token>`. Token com caractere inseguro para cabeçalho não é enviado.
- Nada vai ao link curto, ao CDN, a `MediaFormat.http_headers`, ao plano, ao `--dry-run` ou ao
  SQLite.
- Medido com valores inventados: a página e a API ignoram o cookie; a API responde 401 ao token.
- Login recusado (página 401/403 ou ida para `/signin` com cookie; API 401/403 com token) → UMA
  nova rodada sem cookie e sem token, com o aviso `cookies_expired_warning`; se falhar de novo,
  `AuthenticationRequired` (código `4`) pedindo um `cookies.txt` novo. No máximo 2 rodadas.
- `--cookies` inexistente ou malformado: código `4`, sem repetir o valor.
- Login real e Go+ com assinatura: não provados (nenhuma conta usada).

---

## 5. Fluxo de resolução

```text
URL → rota → (link curto: 1 pedido a on.soundcloud.com, segue o 302)
    → página pública (1 pedido) → __sc_hydration: apiClient.id + sound | playlist
    → faixa: para cada formato utilizável, 1 pedido à API → {"url": mídia no CDN}
    → set: 0 ou mais pedidos a /tracks?ids=... → filhas
```

Sem JS sandbox (QuickJS): os dados vêm em JSON dentro da página e são lidos com `serde_json`, sem
executar JavaScript do site.

---

## 6. Formatos, qualidades e DRM

### 6.1 Formatos medidos em 30/11/2026

| `preset` (SoundCloud) | Protocolo | `format_id` no Savor | Extensão | Codec | Bitrate |
|---|---|---|---|---|---|
| `aac_160k` | HLS (fMP4, `EXT-X-MAP`) | `hls-aac_160k` | `m4a` | `mp4a.40.2` (AAC LC) | 160 kbps |
| `aac_96k` | HLS (fMP4) | `hls-aac_96k` | `m4a` | `mp4a.40.2` | 96 kbps |
| `mp3_0_0`, `mp3_1_0`... | MP3 progressivo | `http-mp3_0_0` | `mp3` | `mp3` | 128 kbps (lido de `.128.mp3`) |
| `mp3_0_0`... | HLS (segmentos MP3) | `hls-mp3_0_0` | `mp3` | `mp3` | 128 kbps |
| `abr_sq` | HLS adaptativa | — (pulada: a API responde 404; o yt-dlp também pula) | — | — | — |

- Faixas recentes só têm AAC em HLS; faixas antigas ainda têm MP3 progressivo + HLS.
- Opus (`opus_64k`): não apareceu em nenhuma faixa medida; se aparecer, vira formato `opus`.
- Ordem: maior bitrate primeiro; no empate, o arquivo progressivo antes do HLS. Como o motor do
  Savor escolhe arquivo direto antes de HLS, um MP3 progressivo com bitrate MENOR que o melhor HLS
  sai da lista (para não baixar a qualidade pior).
- Download do arquivo original (`downloadable`, "original download"): exige login; não suportado.

### 6.2 Capa

`artwork_url` (ou o avatar do artista) trocando `-large.` por `-t500x500.` (500x500).

### 6.3 DRM e recusas (sem contorno; decisão do dono, 30/11/2026)

| Caso | Sinal no site | Resultado |
|---|---|---|
| DRM | `format.protocol` `ctr-encrypted-hls` / `cbc-encrypted-hls` | `DrmProtected`, código `5` (formato com DRM é pulado; se não sobrar nada, recusa) |
| Só para assinantes Go+ | `snipped: true`, `/preview/` no endereço, `policy: SNIP` (amostra de 30 s) | `AuthenticationRequired`, código `4`; a amostra NÃO é baixada |
| Bloqueada no país | `policy: BLOCK`, nenhum formato | `SOUNDCLOUD_GEO_BLOCKED`, código `5` |
| HLS cifrado com AES (`encrypted-hls`) | `format.protocol` | pulado; se não sobrar nada, `ExtractionFailed` ("ainda não suportado") |

O DRM não apareceu sem conta em nenhuma faixa medida (as faixas Go+ mostram só a amostra); o
teste de DRM é sintético.

---

## 7. Erros conhecidos (`ExtractError`)

| Condição | Resposta medida | Erro Savor | Código CLI |
|---|---|---|---|
| Faixa/set inexistente | página **200** sem `sound`/`playlist` no `__sc_hydration` | `ExtractionFailed` ("não encontrado") | `6` |
| Página 404 | 404 | `ExtractionFailed` | `6` |
| Link curto inexistente | 404 | `ExtractionFailed` | `6` |
| Página/API 429 | 429 | `SOUNDCLOUD_RATE_LIMITED` (RateLimit), sem nova tentativa | `6` |
| Página/API 5xx | 5xx | `SOUNDCLOUD_SERVER_ERROR` (Network) | `6` |
| API 401/403 sem login | 401/403 | `SOUNDCLOUD_API_REFUSED` | `6` |
| Página 401/403 sem cookies | 401/403 | `AuthenticationRequired` | `4` |
| Login recusado (com cookies) | 401/403, `/signin` | UMA nova rodada sem login + aviso, ou `AuthenticationRequired` | `0` / `4` |
| Formato com 404 na API | 404 | formato pulado | — |
| Go+ / DRM / bloqueio | ver 6.3 | ver 6.3 | `4` / `5` / `5` |

---

## 8. Fixtures e testes

- **Fixtures reais** em `fixtures/extractors/soundcloud/`, gravadas em 30/11/2026 com
  `User-Agent: Savor/1.0` e enxutas: a página guarda só o `__sc_hydration` com os campos usados (sem
  localização, sem identificador anônimo, sem `track_authorization`); o `client_id` real virou
  `fixtureClientId0fixtureClientId0`; as assinaturas do CDN (`Policy`, `Signature`,
  `Key-Pair-Id`) viraram `fixture`.
  - `track_public_page.html` + `track_public_stream_aac_160k_hls.json` / `_aac_96k_hls.json`
  - `track_private_page.html` + `track_private_stream_mp3_0_0_hls.json` / `_progressive.json`
  - `track_snip_page.html` (Go+), `track_block_page.html` (bloqueio), `not_found_page.html`
  - `set_public_page.html` + `set_public_tracks_ids.json`, `user_profile_page.html`
- **Testes sem rede:** `crates/savor-testkit/tests/soundcloud_extractor_test.rs`.
- **Testes ao vivo** (`#[ignore]`): `soundcloud_live_*` em `crates/savor/tests/integration.rs`
  (`cargo test --workspace --locked -- --ignored soundcloud`).
- **Prova:** `docs/provas/soundcloud.md`.

---

## 9. Critérios de Aceite

1. Faixa pública, faixa privada (`s-`), link curto e set público baixam de verdade pela CLI
   (`docs/provas/soundcloud.md`), na melhor qualidade oferecida sem conta.
2. DRM, Go+ e bloqueio no país são recusados com código próprio, sem contorno.
3. `client_id` lido da página a cada resolução; nunca gravado.
4. Fixtures reais sem segredo; testes sem rede verdes; testes ao vivo verdes.
