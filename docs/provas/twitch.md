# Prova de Download Real — Twitch (`S0184`)

- **Data:** 2026-11-30
- **Quem fez:** Claude, numa sessão aberta pelo dono do projeto (Twitch em paralelo com Pinterest e Vimeo).
- **Escopo:** download real pela CLI do Savor:
  - VOD (variante Source, HLS);
  - clipe (MP4 direto);
  - canal ao vivo (HLS ao vivo, 75 s);
  - recusas (lista de vídeos, coleção) e erros (VOD, clipe e canal inexistentes ou fora do ar).

  O endurecimento, os cookies, o canary, o `health.json` e o estado `stable` pertencem à `S0185`.
- **Extrator:** `twitch`, ligado em `crates/savor-core/src/execution.rs`, em `resolve_resource` e em `online_descriptors`.
- **Juiz:** `yt-dlp 2026.11.23` (`yt-dlp.exe`), usado só para comparar, fora do Savor.

## Decisão do dono do projeto (30/11/2026)

- A Twitch só entrega o vídeo pelo GraphQL, e o GraphQL exige um `Client-ID` (sem ele: HTTP 400).
- Opção escolhida pelo dono: **"Sim, ler da página"**.
  - O Savor lê o Client-ID do site web na página pública, a cada resolução.
  - Nada fixo no código.
  - Isso é o Savor se apresentar como o cliente web da Twitch.
- Sem conta, sem cookie, sem User-Agent de navegador (`Savor/1.0`), sem desafio anti-robô.

## Condições de rede (medido em 30/11/2026)

1. A página (`www.twitch.tv/videos/<id>`, `/clip/<slug>`, `/<canal>`) responde 200 com `Savor/1.0`.
   - Ela traz o `clientId` no script.
   - `clips.twitch.tv/<slug>` não traz; por isso o clipe lê `www.twitch.tv/clip/<slug>`.
2. O GraphQL responde 200 a uma consulta própria do Savor (não a "persisted query" do site).
3. O Usher entrega o mestre HLS. As variantes do VOD ficam no CloudFront, sem token.
4. O MP4 do clipe responde **401 sem `sig`/`token`** e 200 com eles.

## Resumo

| Caso | Endereço público | Resultado (`ffprobe`) | Duração | Tamanho (bytes) | SHA-256 |
|---|---|---|---|---|---|
| 1. VOD, Source 720p60 | `https://www.twitch.tv/videos/5938473` | MPEG-TS, `1280x720` `h264` 60 fps + `aac` 44,1 kHz | 39,69 s | 14488210 | `a5668ebda88556cb2c2462d7d6f1f97309443574803dfa52125cfc910bf45889` |
| 2. Clipe 1080p | `https://clips.twitch.tv/FaintLightGullWholeWheat` | MP4, `1920x1080` `h264` + `aac` 48 kHz | 32,10 s | 16299328 | `9d3021eae0ac932a520b5ebedf995ec14901d882d97b27eeccbbb5b9440a4317` |
| 3. Canal ao vivo (75 s) | `https://www.twitch.tv/pgl_cs2` | fMP4, `1920x1080` `h264` + `aac`; propaganda + transmissão (ver §3) | ~75 s gravados | 61654984 | `ab964f806a63f4705741bea535d965622c3a0a5a3931b7c5c1d0f2f054c5adb5` |
| 4. Lista de vídeos do canal | `https://www.twitch.tv/riotgames/videos` | recusado, código `2` | — | — | — |
| 5. Coleção | `https://www.twitch.tv/collections/o9zZer3IQBhTJw` | recusado, código `2` | — | — | — |
| 6. VOD inexistente | `https://www.twitch.tv/videos/1` | `ExtractionFailed`, código `6` | — | — | — |
| 7. Clipe inexistente | `https://clips.twitch.tv/NaoExisteSlugSavorXyz` | `ExtractionFailed`, código `6` | — | — | — |
| 8. Canal fora do ar | `https://www.twitch.tv/monstercat` | `ExtractionFailed`, código `6` | — | — | — |

## Comparação com o juiz (`yt-dlp 2026.11.23`)

| Caso | Melhor formato do juiz | Savor |
|---|---|---|
| 1 | `720p60`, `1280x720` 60 fps, `avc1.100.32` + `mp4a.40.2` (Source) | `hls-source`, `1280x720` 60 fps + `aac` |
| 2 | `1080`, MP4 | `mp4-1080`; **arquivo idêntico** ao do juiz (mesmo SHA-256 e mesmo tamanho) |

No caso 2, o MD5 dos primeiros 10.241 bytes (`761769e1eafce0ffebfb4089cb3847cd`) é o mesmo que o
teste do próprio yt-dlp registra para esse clipe.

## Comandos (Windows)

```powershell
target\debug\savor-cli.exe download https://www.twitch.tv/videos/5938473 -o <pasta temporária>\vod
```

```powershell
target\debug\savor-cli.exe download https://clips.twitch.tv/FaintLightGullWholeWheat -o <pasta temporária>\clip
```

```powershell
target\debug\savor-cli.exe download https://www.twitch.tv/pgl_cs2 --live-duration 75 -o <pasta temporária>\live
```

Saídas da CLI (exit code `0`; o nome do arquivo é o id do job):

```text
1  9a037918-c60b-4352-bc72-a4df48568f6f: completed — {"blake3": "7428702736be7b642dc4a8ff154ea6bd691f54086ea3545fc754307872721523", "file": "...\9a037918-c60b-4352-bc72-a4df48568f6f.ts"}
2  1cdc37cd-1719-45d0-b7ff-7dd6e8a5f406: completed — {"blake3": "44e523df28e2c7b4c71ca19c05fac780d0ededa24303b469c5d0f345a51828ed", "file": "...\1cdc37cd-1719-45d0-b7ff-7dd6e8a5f406.mp4"}
3  48456fd9-722c-4a19-820a-8b553e4878f8: completed — {"blake3": "e0b9417d886f92f41ef5f8174567752a00d26ce1e65d787e5610a8f405c7e606", "file": "...\48456fd9-722c-4a19-820a-8b553e4878f8.ts"}
```

Recusas e erros (stderr):

```text
4  exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Lista de vídeos de canal da Twitch ainda não suportada; use o endereço de um vídeo (/videos/<id>)
5  exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Coleção da Twitch ainda não suportada; use o endereço de um vídeo (/videos/<id>)
6  exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) VOD da Twitch não encontrado ou removido
7  exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) Clipe da Twitch não encontrado ou removido
8  exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) O canal monstercat não está ao vivo agora na Twitch
```

## §3 Canal ao vivo — o que foi gravado (e o defeito)

- Canal `pgl_cs2` (campeonato público de CS2), gravado em 30/11/2026 às 14:41 UTC.
- O manifesto ao vivo começou com uma **propaganda** de ~30 s (`twitch-stitched-ad`), inserida pela
  Twitch para quem não está logado. Depois veio a transmissão.
- O arquivo tem **dois** segmentos de inicialização (`moov`): o da propaganda e o da transmissão.
- `ffprobe`: 3.668 pacotes de vídeo, ~30 s a 30 fps (propaganda) + ~45 s a 60 fps (transmissão).
  O carimbo de tempo salta de ~90 s para ~33.100 s na troca.
- `ffmpeg -i <arquivo> -f null -` decodifica até o fim, mas avisa "non monotonically increasing dts".
- Uma primeira gravação de 20 s pegou **só** a propaganda (1920x1080 a 30 fps).
- **Conclusão:** o canal ao vivo baixa de verdade, mas o arquivo não é limpo. A causa é o baixador
  HLS ao vivo do Savor, que junta os pedaços sem tratar `#EXT-X-DISCONTINUITY`. Não foi corrigido
  aqui (fora do escopo do extrator).

## Segredo e privacidade

- As fixtures não têm assinatura nem token de reprodução (trocados por texto fixo), nem o IP do
  usuário (`USER-IP`) do manifesto, nem cookie.
- O token de reprodução do clipe vai na URL do MP4 (o CDN exige). Ele é anônimo (`user_id` vazio).

## Testes ao vivo

```powershell
cargo test --workspace --locked -- --ignored twitch
```

```text
test twitch_live_channel_live_download ... ok
test twitch_live_errors_are_typed ... ok
test twitch_live_vod_source_download ... ok
test twitch_live_clip_download ... ok
```

1. `twitch_live_vod_source_download`: `hls-source`, `1280x720 h264 aac`, MPEG-TS, mais de 10 MB.
2. `twitch_live_clip_download`: `1920x1080 h264 aac`, 16.299.328 bytes, SHA-256 igual ao do juiz.
3. `twitch_live_errors_are_typed`: VOD e clipe inexistentes (`Extract`), lista de vídeos (`Unsupported`).
4. `twitch_live_channel_live_download`: grava 75 s de um canal no ar.
   - Precisa de `SAVOR_TWITCH_LIVE_URL`. Sem ela, avisa e não roda.
   - Rodado com `https://www.twitch.tv/pgl` em 30/11/2026: ok (80 s).

---

# §S0185 — Cookies, erros tipados, canary e estado `stable` (30/11/2026)

- **Quem fez:** Claude, na mesma sessão.

## Token de login recusado (medido)

| Pedido (30/11/2026, `Savor/1.0`) | Resposta |
|---|---|
| Página `www.twitch.tv/clip/<slug>` com `auth-token` inventado | 200, com o mesmo `clientId` |
| GraphQL com `Authorization: OAuth <inventado>` | 401, "The \"Authorization\" token is invalid." |
| GraphQL sem `Authorization` | 200 |

Comportamento do Savor:

1. Cookie só no pedido da página; `auth-token` como `Authorization: OAuth` só no GraphQL.
2. Se o GraphQL recusar (401), UMA nova tentativa sem login.
3. Se abrir, o recurso sai com `cookies_expired_warning` e a CLI mostra o aviso.
4. No máximo 2 pedidos ao GraphQL, sem laço.

## Prova pela CLI com cookie inventado

```powershell
target\debug\savor-cli.exe download https://clips.twitch.tv/FaintLightGullWholeWheat --cookies <cookies inventados.txt> -o <pasta temporária>\clip_cookies
```

```text
exit 0
ea59f871-60f7-48d4-aa7b-a0dc58b62f2f: completed — {"blake3": "44e523df28e2c7b4c71ca19c05fac780d0ededa24303b469c5d0f345a51828ed", ...}
Aviso: o login da Twitch (cookie auth-token) foi recusado (sessão vencida ou inválida); baixado sem login. Exporte os cookies de novo.
```

- SHA-256 do arquivo: `9d3021eae0ac932a520b5ebedf995ec14901d882d97b27eeccbbb5b9440a4317` (igual ao sem cookies).
- O valor inventado foi procurado na pasta de saída e nas saídas da CLI: **0** achados.

## Testes ao vivo

```powershell
$env:SAVOR_TWITCH_LIVE_URL = "https://www.twitch.tv/<canal no ar>"
```

```powershell
cargo test --workspace --locked -- --ignored twitch
```

```text
test twitch_live_errors_are_typed ... ok
test twitch_live_vod_source_download ... ok
test twitch_live_clip_download ... ok
test twitch_live_fake_cookies_download ... ok
test twitch_live_channel_live_download ... ok
```

- `twitch_live_fake_cookies_download`:
  - `auth-token` e `persistent` inventados em `.twitch.tv` e um cookie de outro site;
  - exige o aviso `cookies_expired_warning`;
  - baixa o clipe com o mesmo SHA-256;
  - procura os valores no recurso, no `DownloadPlan`, no plano redigido e no SQLite (`-wal`/`-shm`): 0 achados.
- `twitch_live_channel_live_download` rodou com `https://www.twitch.tv/yaritaiji` (no ar às ~15 h UTC).

## Health

- `TWITCH_CANARY_URL` = `https://www.twitch.tv/videos/5938473`.
- A entrada `twitch` em `docs/extractors/health.json` está com `state: stable`, 2 canaries e `canary_command` = `cargo test --workspace --locked -- --ignored twitch`.
- A linha `twitch` está em `docs/extractors/HEALTH.md`.
- `savor-cli extractor show twitch` → `"state":"stable"`, `"canary_url":"https://www.twitch.tv/videos/5938473"`.
