# Prova de Download Real — YouTube (`S0156`)

- **Data:** 2026-11-19
- **Endereço público usado:** `https://www.youtube.com/watch?v=jNQXAC9IVRw` (*Me at the zoo*)
- **Extrator:** `youtube` (via API Innertube `POST https://www.youtube.com/youtubei/v1/player?prettyPrint=false`, cliente `ANDROID`, com fallback `IOS` e página HTML)
- **Tamanho do arquivo baixado:** `629172` bytes (MP4 muxed vídeo+áudio, `itag=18`, assinatura `00000018667479706d703432` / `ftypmp42`)
- **SHA-256:** `280cb385b84657c8cd83c30184a3b3f2c9b0c5e3bc2b46db5a799a50026c7070`
- **BLAKE3 (checkpoint Savor):** `6c25a3e6613388e7cfef0e1c79b965f9335c839a82f242f42ffaaa1a30ac69ef`

## Comandos exatos executados

### 1. Inspeção via CLI

```powershell
cargo run -p savor-cli -- inspect https://www.youtube.com/watch?v=jNQXAC9IVRw
```

Saída obtida:

```text
Inspeção da URL
  Título: Me at the zoo
  URL Original: https://www.youtube.com/watch?v=jNQXAC9IVRw
  Extrator: youtube
  Formatos Encontrados: 20
```

### 2. Download real via CLI

```powershell
.\target\debug\savor-cli.exe download https://www.youtube.com/watch?v=jNQXAC9IVRw -o <diretorio_temporario>
```

Saída obtida:

```text
8b599c8d-9429-42be-a07f-c4e204c8dabb: completed — Some(Object {"blake3": String("6c25a3e6613388e7cfef0e1c79b965f9335c839a82f242f42ffaaa1a30ac69ef")})
```

Verificação do artefato gravado:

```text
File: 8b599c8d-9429-42be-a07f-c4e204c8dabb.mp4 | Size: 629172 bytes | SHA256: 280cb385b84657c8cd83c30184a3b3f2c9b0c5e3bc2b46db5a799a50026c7070 | Magic: 00000018667479706d703432
```

## 3. Qualidade alta (> 360p) em vídeos comuns + fallback para 360p (`S0156`, ponto 1)

- **Data:** 2026-11-19
- **Causa corrigida:** `NativeHttpClient` usava `.timeout(30s)` total (matando streams longos após 30s) e `HttpDownloader` baixava `googlevideo.com` sem chunks `Range` (sofrendo throttling e HTTP 403). Agora `NativeHttpClient` usa `.read_timeout(30s)`, `HttpDownloader` baixa `googlevideo.com` em chunks `Range: bytes=start-end` de 5 MiB (e retenta em chunks se receber HTTP 403), e `DownloadProcessor` cai automaticamente para o formato muxed (360p) se o merge adaptativo falhar em modo `best`.

### 3.1 `https://www.youtube.com/watch?v=dQw4w9WgXcQ` (Rick Astley, 4K Remaster)

```powershell
.\target\debug\savor-cli.exe download https://www.youtube.com/watch?v=dQw4w9WgXcQ -o <diretorio_temporario>
```

- **Saída da CLI (exit code `0`):**

```text
9784bf27-864b-42ea-b526-576f458a6d9b: completed — Some(Object {"blake3": String("2c688ff84a5c2e57e963e476b7a672229b1e56d12abfae89ea3120ee7e51467d")})
```

- **Tamanho:** `243823847` bytes
- **SHA-256:** `f658a83fe2d273964e63c0b5bdbb73c1c0e913b1bb21ce23a457fe5de9627dd9`
- **Prova `ffprobe`:**

```text
stream|index=0|codec_name=av1|codec_type=video|width=3840|height=2160
stream|index=1|codec_name=aac|codec_type=audio
format|duration=213.089524
```

### 3.2 `https://www.youtube.com/watch?v=9bZkp7q19f0` (PSY - Gangnam Style — fallback automático 360p por PO Token nos streams adaptativos)

```powershell
.\target\debug\savor-cli.exe download https://www.youtube.com/watch?v=9bZkp7q19f0 -o <diretorio_temporario>
```

- **Saída da CLI (exit code `0`):**

```text
4970d763-e4cd-455e-88d0-6ffd5c8786f1: completed — Some(Object {"blake3": String("6cb961071ece5f9e0ad6d18de34f5b6966eb9487e4cfc5ae55b18ebd0bdfc3ce")})
```

- **Tamanho:** `15674697` bytes
- **SHA-256:** `b7032ceece2f1c0ea6aa207d1415df9c59d38820d8eca8db4b00ed125e3d681c`
- **Prova `ffprobe`:**

```text
stream|index=0|codec_name=h264|codec_type=video|width=640|height=360
stream|index=1|codec_name=aac|codec_type=audio
format|duration=252.168707
```

## 3. Qualidade alta (> 360p) — Merge adaptativo vídeo + áudio (`S0156`, ponto 1)

- **Data:** 2026-11-19
- **Endereço público usado:** `https://www.youtube.com/watch?v=EngW7tLk6R8` (*Sample Videos / Dummy Videos For Demo Use*, 5s, 720p HD)
- **Comando exato:**

```powershell
.\target\debug\savor-cli.exe download https://www.youtube.com/watch?v=EngW7tLk6R8 -o <diretorio_temporario>
```

- **Saída da CLI:**

```text
4b22495a-0549-4e42-b1ab-bdbfd6e0e810: completed — Some(Object {"blake3": String("dd6eb824f829c742d8a2d4ec70ac58f2b4194e91c651581e0684a96af55e8ae9")})
```

- **Tamanho do arquivo:** `1105887` bytes
- **SHA-256:** `f0cbe2c97ab9b2f0b6e3b583d6c0662bb112776e9019c2dfa5b23ec710db619b`
- **Prova `ffprobe` (vídeo > 360p + áudio):**

```powershell
ffprobe -v error -show_entries "stream=index,codec_type,codec_name,width,height" -of compact <arquivo.mp4>
```

```text
stream|index=0|codec_name=h264|codec_type=video|width=1280|height=720
stream|index=1|codec_name=aac|codec_type=audio
```

## 4. Opção `--format` da CLI (`audio` e `worst`) (`S0156`, ponto 2)

- **Data:** 2026-11-19
- **Endereço público usado:** `https://www.youtube.com/watch?v=EngW7tLk6R8`

### 4.1 `--format audio` em vídeo comum (`dQw4w9WgXcQ`, 213s — ponto 2)

```powershell
.\target\debug\savor-cli.exe download https://www.youtube.com/watch?v=dQw4w9WgXcQ --format audio -o <diretorio_temporario>
```

- **Saída da CLI (exit code `0`):**

```text
97171b35-ce8e-4c7d-9577-7f73b261b197: completed — Some(Object {"blake3": String("4c9f8c5395b347732db667e7b4eec905368665ba905157761de7b8985ce6e7b2")})
```

- **Tamanho:** `3433755` bytes
- **SHA-256:** `deb23dc7edf771edc6c137108191b50b7987d3cc88e204a0d91f8c92f7c56344`
- **Prova `ffprobe`:**

```text
stream|index=0|codec_name=opus|codec_type=audio
format|duration=213.061000
```

### 4.1 `--format audio` (somente áudio)

```powershell
.\target\debug\savor-cli.exe download https://www.youtube.com/watch?v=EngW7tLk6R8 --format audio -o <diretorio_temporario>
```

- **Saída da CLI:**

```text
1c5899d4-5138-4388-a65c-4ef60f47c01d: completed — Some(Object {"blake3": String("48580ba64ba940e20b81ab4d2cc071b8a544a50a41ef0bcf29a0670dc4f35314")})
```

- **Tamanho:** `261439` bytes
- **SHA-256:** `e5d7ded829d3d1c6b556a70d7a4c82016b5880bff016b1b3950c28ab78d4c5db`
- **Prova `ffprobe`:**

```text
stream|index=0|codec_name=aac|codec_type=audio
```

### 4.2 `--format worst` (menor qualidade muxed)

```powershell
.\target\debug\savor-cli.exe download https://www.youtube.com/watch?v=EngW7tLk6R8 --format worst -o <diretorio_temporario>
```

- **Saída da CLI:**

```text
70433b3b-826f-4b37-80a7-479b8fa04abe: completed — Some(Object {"blake3": String("b16960d7abb933347000bfd9a92e9246199b321afd964047264f9cbc026a7cfd")})
```

- **Tamanho:** `242565` bytes
- **SHA-256:** `76e425d5459f889515c0bb93ece2e3da5b5fd0e400be954fba834d981a61d72a`
- **Prova `ffprobe`:**

```text
stream|index=0|codec_name=h264|codec_type=video|width=640|height=360
stream|index=1|codec_name=aac|codec_type=audio
```

## 5. Live Stream via HLS — gravação contínua até Ctrl+C e `--live-duration` (`S0156`, ponto 4)

- **Data:** 2026-11-19
- **Comportamento:** gravar continuamente até o usuário parar (`Ctrl+C`/`Ctrl+Break`), finalizando o arquivo de forma limpa e tocável, com flag opcional `--live-duration <segundos>` para limitar o tempo em uso automático.
- **Observação sobre `jfKfPfyJRdk`:** a URL retornou `UNPLAYABLE` ("This live stream recording is not available") no próprio YouTube (`ANDROID`, `IOS` e página HTML) por ser uma transmissão encerrada sem gravação; desconsiderada e provada na live 24/7 ativa `https://www.youtube.com/watch?v=4xDzrJKXOOY`.

### 5.1 Gravação contínua (~2 min) parada com Ctrl+C/Break

```powershell
.\target\debug\savor-cli.exe download https://www.youtube.com/watch?v=4xDzrJKXOOY -o <diretorio_temporario>
# após 120s: sinal de interrupção (Ctrl+C / Ctrl+Break)
```

- **Saída da CLI (elapsed `120.7s`, exit code `0`):**

```text
c03017eb-fce8-48b5-8a4f-28d76cc33899: completed — Some(Object {"blake3": String("6fe236a8da5a0f652226ba4069145836e39ba5b8c5d1c63457d43fd6df34734f")})
```

- **Tamanho:** `17018512` bytes
- **SHA-256:** `5214a9dcece508dd139b17268e8b99f141be2ca00a8dcd6d613effee82c07906`
- **Prova `ffprobe` e decodificação `ffmpeg`:**

```text
stream|index=0|codec_name=aac|codec_type=audio
stream|index=1|codec_name=h264|codec_type=video|width=1920|height=1080
format|duration=150.007167
ffmpeg decode check: exit=0 stderr=''
```

### 5.2 Gravação limitada com `--live-duration 60`

```powershell
.\target\debug\savor-cli.exe download https://www.youtube.com/watch?v=4xDzrJKXOOY --live-duration 60 -o <diretorio_temporario>
```

- **Saída da CLI (parou sozinho em `63.6s`, exit code `0`):**

```text
8b9a7e3b-61f0-48ab-bc31-d9c1ec4f4b40: completed — Some(Object {"blake3": String("faaaebcaa7e540c9c00e891bc9bdfece5eaf9061434afbf74c1439746ad36399")})
```

- **Tamanho:** `10261040` bytes
- **SHA-256:** `407282b1c24f57949bb832fdfa0dfc33df40db974e4e335a4d68aee310823cdf`
- **Prova `ffprobe`:**

```text
stream|index=0|codec_name=aac|codec_type=audio
stream|index=1|codec_name=h264|codec_type=video|width=1920|height=1080
format|duration=90.000544
```

## 5. Live Stream via HLS (`S0156`, ponto 3)

- **Data:** 2026-11-19
- **Endereço público usado:** `https://www.youtube.com/watch?v=4xDzrJKXOOY` (*synthwave radio — live 24/7*)
- **Comando exato:**

```powershell
.\target\debug\savor-cli.exe download https://www.youtube.com/watch?v=4xDzrJKXOOY -o <diretorio_temporario>
```

- **Saída da CLI:**

```text
94d52fc4-19bd-45b7-95de-3c5f17e5d5d1: completed — Some(Object {"blake3": String("e2c1a79c0a0c622e97b22b28a10c9b4c4af27083236ef39422b132ed4a994040")})
```

- **Tamanho do arquivo:** `4938384` bytes
- **SHA-256:** `cc7ec35d8430b58bb93a5cb31f5fc63c1c5778eca7d7038555dc7f0c1b1935b5`
- **Prova `ffprobe`:**

```text
stream|index=0|codec_name=aac|codec_type=audio
stream|index=1|codec_name=h264|codec_type=video|width=1920|height=1080
```

## 6. Playlist online — resolução e download de todos os vídeos (`S0156`, ponto 4)

- **Data:** 2026-11-19
- **Endereço público usado:** `https://www.youtube.com/playlist?list=PLBIGlZuGFTxFAwRb_VdHq_GFGrXxAYl3j` (*Blender Open Movies*, 13 itens)
- **Comandos exatos:**

```powershell
.\target\debug\savor-cli.exe inspect "https://www.youtube.com/playlist?list=PLBIGlZuGFTxFAwRb_VdHq_GFGrXxAYl3j"
.\target\debug\savor-cli.exe download "https://www.youtube.com/playlist?list=PLBIGlZuGFTxFAwRb_VdHq_GFGrXxAYl3j" --format worst -o <diretorio_temporario>
```

- **Saída da CLI (`inspect`):**

```text
Inspeção da URL
  Título: Blender Open Movies
  URL Original: https://www.youtube.com/playlist?list=PLBIGlZuGFTxFAwRb_VdHq_GFGrXxAYl3j
  Extrator: youtube
  Formatos Encontrados: 0
  Itens na Playlist: 13
```

- **Saída da CLI (`download`, exit code `0` — 13/13 vídeos `completed`):**

```text
File: 085ff1f3-658a-4152-bb70-4f01c3a1df8c.mp4 | Size: 33859615 bytes | SHA256: d38a8f1bffbd5435f866440547257577b602e9fc9b1b58c99dbe6c2610265aec
File: 25ffd1f1-54e0-4d32-84f1-6c272af35fdc.mp4 | Size: 13021779 bytes | SHA256: 4a83dc6fbd8b9ab83fa7ee818e00e4450982962d1bb791eb4f9e573df91d6f64
File: 5650e2a6-6f64-4dc3-b220-8cf9de3d36e0.mp4 | Size: 24981392 bytes | SHA256: ca01d25ab5619b3651695c4f60e19e5510c09e72a21b3b04b1c2a912d80acd69
File: 65c6c9e1-6335-494d-8f5d-64d97241612d.mp4 | Size: 8820403 bytes | SHA256: 9850248b4cec9a643f1e2118f538b7c671e1b6d3e912fd2673e252aca9a732f6
File: 94886940-0732-492d-a44a-7f2c8244b6fa.mp4 | Size: 33682652 bytes | SHA256: 539d3f7438b3494db5c0928dd1fdf62db958efc30872ee484f71fdc21077d681
File: 958a0e71-aa84-404f-bfca-a40847b43574.mp4 | Size: 6723627 bytes | SHA256: ddd3340e8e859ca47d72a6b84adb038f20f0e8b933effdc9d859fd491ec30601
File: b74bceb7-1722-47a6-8546-faa0efaf299a.mp4 | Size: 15241259 bytes | SHA256: 6fc1f053913c6097d5f012c22f26699151d02d02abf0eb7fe46a4521c661aeea
File: ca44d507-35d5-423f-a549-87580fed1639.mp4 | Size: 8423059 bytes | SHA256: c97322d51d74418b041b461ef3c75ceec11727280fa76d6c9416b1f2c5b8cb86
File: cbd2be27-4ffc-46bc-ba97-da465d2118cd.mp4 | Size: 27669935 bytes | SHA256: 1ca8a7880ab6f1400e0e2e86fff4278af5bdd5b9b038871cd49a5735a70ae3ed
File: d1d006e3-e00c-4db5-b49e-012e0332fb36.mp4 | Size: 8591880 bytes | SHA256: e2cd53ce50374ce69eb7b2a1713a9e890d6fe15871e49478b37b505b6ca8a97d
File: eaf534ef-f98c-455d-bc14-8344ebd714c1.mp4 | Size: 25333815 bytes | SHA256: 14a7856e2c8e2df790b36af80e04acfcb0a22bd727c6b79978e1d7cf499e2a2b
File: eb72fb79-7375-49a9-9538-aee496369a0d.mp4 | Size: 12518093 bytes | SHA256: 5d36de74d4b3339d852f8347e8552948732818c281fda246b48c18b718c35b09
File: ebb6ce5c-4199-42bc-9eab-db4db5ee978c.mp4 | Size: 34312178 bytes | SHA256: 0d735ea7550f6dd0e0cc6ebc23b04026c3207e1ced0cd84123099e934d21603a
```

### 6.2 Paginação de playlist com mais de 100 vídeos (`continuation` — ponto 5)

- **Data:** 2026-11-19
- **Endereço público usado:** `https://www.youtube.com/playlist?list=PLTDgOUcX23hbmAATluQUP3aZwSXQa01GJ`
- **Comando exato:**

```powershell
.\target\debug\savor-cli.exe inspect "https://www.youtube.com/playlist?list=PLTDgOUcX23hbmAATluQUP3aZwSXQa01GJ"
```

- **Saída da CLI (exit code `0`):**

```text
Inspeção da URL
  Título: VJ LOOPS - No Copyright videos, 100% Royalty free motion backgrounds - Free Video Background Loops 2022
  URL Original: https://www.youtube.com/playlist?list=PLTDgOUcX23hbmAATluQUP3aZwSXQa01GJ
  Extrator: youtube
  Formatos Encontrados: 0
  Itens na Playlist: 1340
```

## 7. Cookies Netscape ligados da configuração até o extrator (`S0157`, ponto 5)

- **Data:** 2026-11-19
- **Endereço público usado:** `https://www.youtube.com/watch?v=jNQXAC9IVRw`
- **Caminho real conectado:** `Config.network.cookies_file` (`SAVOR_NETWORK_COOKIES_FILE` / `SAVOR_COOKIES_FILE` / `--cookies <arquivo>` na CLI) -> `load_cookie_store(&config)` -> `NetscapeExtractorCookieStore` (`savor_auth::CookieJar`) -> `ExtractContext.cookies` em `resolve_resource` -> `YouTubeExtractor` (escopo estrito `.youtube.com` / `.google.com`, falha fechada para arquivo ausente/inválido).
- **Comando exato (com cookie neutro `SOCS` em arquivo temporário fora do repositório):**

```powershell
.\target\debug\savor-cli.exe download https://www.youtube.com/watch?v=jNQXAC9IVRw --cookies <cookies_temporario.txt> -o <diretorio_temporario>
```

- **Saída da CLI:**

```text
98cf44b6-4ac1-471d-8346-78e7e1dc3d53: completed — Some(Object {"blake3": String("6c25a3e6613388e7cfef0e1c79b965f9335c839a82f242f42ffaaa1a30ac69ef")})
```

- **Tamanho do arquivo:** `629172` bytes
- **SHA-256:** `280cb385b84657c8cd83c30184a3b3f2c9b0c5e3bc2b46db5a799a50026c7070`
- **Teste de ponta a ponta:** `execution::direct_file_tests::netscape_cookies_from_config_reach_youtube_extractor_end_to_end` (`crates/savor-core/src/execution.rs`).

## 8. Health publicado e comandos `savor extractor health` / `test` (`S0157`, ponto 6)

- **Data:** 2026-11-19
- **Relatórios publicados:** [docs/extractors/HEALTH.md](../extractors/HEALTH.md) e [docs/extractors/health.json](../extractors/health.json)
- **Comandos exatos executados:**

```powershell
.\target\debug\savor-cli.exe extractor list --json
.\target\debug\savor-cli.exe extractor show youtube
.\target\debug\savor-cli.exe extractor health --json
.\target\debug\savor-cli.exe extractor test https://www.youtube.com/watch?v=jNQXAC9IVRw
```

- **Saídas obtidas (exit code `0`):**

```text
["direct_url","youtube"]
{"canary_url":"https://www.youtube.com/watch?v=jNQXAC9IVRw","id":"youtube","name":"YouTube Extractor","state":"stable","supported_hosts":["youtube.com","www.youtube.com","m.youtube.com","music.youtube.com","gaming.youtube.com","youtu.be"],"version":"1.0.0"}
{"checked_at_unix":1795121007,"extractors":[{"id":"direct_url","state":"stable","verified":true},{"canary_url":"https://www.youtube.com/watch?v=jNQXAC9IVRw","error":null,"formats_found":20,"id":"youtube","state":"stable"}]}
{"extractor":"youtube","formats_found":20,"state":"stable","url":"https://www.youtube.com/watch?v=jNQXAC9IVRw"}
```

## Teste ao vivo reproduzível

```powershell
cargo test --workspace -- --ignored youtube
```

Cobre:
- `youtube_live_download_proof` (`crates/savor/tests/integration.rs`): executa o download real ponta a ponta via `Savor` e valida `JobState::Completed`, tamanho > 100 KB e cabeçalho MP4 (`ftyp`).
- `test_youtube_online_canary_smoke` (`crates/savor-testkit/tests/youtube_hardening_test.rs`): resolve o recurso real via `savor_core::resolve_resource`.

## Hardening, cookies Netscape e estado `stable` (`S0157` — 2026-11-19)

- **Cookies Netscape com scoping estrito:** `ExtractorCookieStore::cookie_header_for_url` conectado ao `YouTubeExtractor` (envia apenas cookies `.youtube.com` / `.google.com`; modo anônimo envia zero cookies).
- **Rate limit (HTTP 429):** propagado como `ErrorCategory::RateLimit` (`YOUTUBE_RATE_LIMITED`, `retryable = true`) sem ser engolido pelo fallback.
- **Sanitização de URLs com fragmento (`#...`):** coberta para `watch`, `youtu.be`, `shorts`, `live` e `embed`.
- **Testes de hardening (`crates/savor-testkit/tests/youtube_hardening_test.rs`):** 6 testes offline + 1 canary online `#[ignore]`.


## 9. Correções do Claude (25/11/2026): só áudio sem PO Token, limite da live e aviso de playlist incompleta


### 9.1 `--format audio` em vídeo que exige PO Token

Quando o YouTube recusa o áudio adaptativo (HTTP 403), o Savor baixa o formato muxed 360p e extrai a trilha AAC sem reencodar (`ffmpeg -vn -c:a copy`).

```powershell
.\target\debug\savor-cli.exe download https://www.youtube.com/watch?v=9bZkp7q19f0 --format audio -o <diretorio_temporario>
.\target\debug\savor-cli.exe download https://www.youtube.com/watch?v=JGwWNGJdvx8 --format audio -o <diretorio_temporario>
```

| Vídeo | Arquivo | Bytes | SHA-256 | `ffprobe` |
|---|---|---|---|---|
| `9bZkp7q19f0` | `.m4a` | 4079328 | `82540b7e5cbd00d16ec65903d4f5da3cf2032a494a8197e8269516ade029a5bf` | aac, áudio, 252,17 s (inteiro) |
| `JGwWNGJdvx8` | `.m4a` | 4257798 | `02af91c43dbf6a6cd1304a33d9fdb4ac26485a7e7d041e18f895a71f5cfede44` | aac, áudio, 263,22 s (inteiro) |

Antes da correção, os dois davam `HTTP_DOWNLOAD_FAILED` 403. O `dQw4w9WgXcQ`, que não exige PO Token, continua saindo em Opus (`.webm`, 213,06 s).

### 9.2 `--live-duration` limita a mídia gravada

Antes, o limite contava o relógio: `--live-duration 40` gerou arquivo de 65 s, porque a janela inicial da live já traz dezenas de segundos. Agora conta a duração dos segmentos gravados.

```powershell
.\target\debug\savor-cli.exe download https://www.youtube.com/watch?v=4xDzrJKXOOY --live-duration 30 -o <diretorio_temporario>
```

- Arquivo `.ts`, 3461456 bytes, SHA-256 `4b70b35f226563bde3bfa6e86bb28e9f6786783bed791500ac3173c9600b469f`.
- `ffprobe`: h264 1920x1080 + aac, **30,01 s**. Terminou em 9 s, porque a janela da live já tinha os 30 s.
- Teste: `test_hls_live_duration_limit_counts_recorded_media_not_wall_clock` (`crates/savor-download/tests/hls_live_test.rs`).
- Ctrl+Break conferido pelo Claude: live parada aos 45 s, saída em 1 s com código 0, arquivo de 70 s decodificado inteiro pelo `ffmpeg`.

### 9.3 Playlist incompleta avisa

Se uma página da playlist falhar, ou se o limite de 50 páginas for atingido, o recurso leva `extra_metadata.playlist_incomplete` e a CLI mostra `Aviso: playlist incompleta` (no `inspect` e no `download`). Testes: `test_youtube_playlist_marks_incomplete_when_a_page_fails` e `test_youtube_complete_playlist_is_not_marked_incomplete`. Playlist real de 200 vídeos (`PLMC9KNkIncKtPzgY-5rmhvj7fax8fdxoj`) lida inteira, sem aviso.

### 9.4 PO Token: sem atalho (superado pelo §10)

O guia do yt-dlp (editado em 12/07/2026) lista o cliente `android_vr` como sem exigência de PO Token, mas o código atual do yt-dlp (`yt_dlp/extractor/youtube/_base.py`) registra que, desde 17/08/2026, todos os formatos desse cliente dão 403. O cliente `tv` não exige PO Token, mas entrega formatos com DRM sem cookies e exige executar o JavaScript do player. Gerar PO Token exige rodar o BotGuard do YouTube (os plugins do yt-dlp usam a biblioteca BgUtils ou um navegador). Fica como item próprio, não como correção pequena.

## 10. Alta qualidade sem PO Token: clientes VISIONOS e IOS_PRODUCER (Claude, 25/11/2026)

Atualização de 25/11/2026. Substitui a limitação do §9.4.

### 10.1 Como foi descoberto

- Juiz: `yt-dlp.exe` 2026.11.23, baixado da página oficial de versões (SHA-256 conferido com o `SHA2-256SUMS` publicado). O yt-dlp é domínio público (Unlicense), então seu código pôde ser estudado.
- Os clientes padrão dele hoje são `tv_samsung` e `visionos`, e o cliente "sem JavaScript" é o `visionos` (`_DEFAULT_JSLESS_CLIENTS`). Para vídeos "made for kids", ele recorre ao `ios_producer`.
- Os clientes web (`web`, `web_safari`, `mweb`) são forçados ao protocolo SABR, sem URL direta. Um PO Token próprio não resolveria isso.

### 10.2 O que mudou no Savor

- `crates/savor-extractors/src/youtube.rs`: a ordem dos clientes Innertube passou a ser VISIONOS → IOS_PRODUCER → ANDROID → IOS → página HTML.
- Antes dos clientes, o Savor lê a página do vídeo uma vez. Dela tira a identidade de visitante (`VISITOR_DATA`), que vai no cabeçalho `x-goog-visitor-id` e em `context.client.visitorData`.
- Sem a identidade de visitante, o VISIONOS responde `LOGIN_REQUIRED`.
- A mesma página serve de reserva (`ytInitialPlayerResponse`), sem uma segunda leitura.
- As URLs vêm assinadas pelo próprio servidor, sem `n` e sem `pot`. Não é preciso desafio do player nem PO Token.

### 10.3 Provas pela CLI

```powershell
.\target\debug\savor-cli.exe download https://www.youtube.com/watch?v=9bZkp7q19f0 -o <diretorio_temporario>
.\target\debug\savor-cli.exe download https://www.youtube.com/watch?v=9bZkp7q19f0 --format audio -o <diretorio_temporario>
.\target\debug\savor-cli.exe download https://www.youtube.com/watch?v=LXb3EKWsInQ -o <diretorio_temporario>
.\target\debug\savor-cli.exe download https://www.youtube.com/watch?v=JGwWNGJdvx8 -o <diretorio_temporario>
.\target\debug\savor-cli.exe download https://www.youtube.com/watch?v=XqZsoesa55w -o <diretorio_temporario>
```

| Vídeo | Antes | Agora (`ffprobe`) | Bytes | SHA-256 | Tempo |
|---|---|---|---|---|---|
| `9bZkp7q19f0` | 360p | h264 1920x1080 + aac, 252,26 s (inteiro) | 111876688 | `72c1e7376f8abbb1d313a367c2ca7a2a2e8649ae023fe91323332c522dd12e44` | 9 s |
| `9bZkp7q19f0` `--format audio` | AAC do 360p | opus, 252,24 s (inteiro), direto | 3990497 | `a009361d12f18c00b2724a0c6ce413c6e53c19034c49914cd0afbdc3b0f80481` | — |
| `LXb3EKWsInQ` | — | av1 3840x2160 + aac, 313,84 s (inteiro) | 971324153 | `ad437675f5255e0991c2a02c52ec729c5c31b92611a7b59b8e4295eb11c228c4` | 41 s |
| `JGwWNGJdvx8` | 360p | av1 3840x2160 + aac, 263,27 s (inteiro) | 125832795 | `9b3bf9109af002e33043f7cb782459e2faa77cf005f3894e7257cff4888ff1d2` | — |
| `XqZsoesa55w` ("made for kids") | 360p | h264 1920x1080 + aac, 136,12 s (inteiro), via IOS_PRODUCER | 42967943 | `27c638bb7c371fbf6dbe52c67d8455047dc8c731847064fa415f2d956687b5c8` | — |

### 10.4 Testes

- `crates/savor-testkit/tests/youtube_visionos_test.rs` traz 3 testes offline:
  - o VISIONOS é o primeiro pedido e leva a identidade de visitante;
  - quando o VISIONOS é recusado, o Savor tenta o IOS_PRODUCER;
  - sem a identidade de visitante, o pedido sai sem os campos dela.
- O mesmo arquivo traz 2 testes online `#[ignore]`: `9bZkp7q19f0` ≥ 1080p com `c=VISIONOS`, e `XqZsoesa55w` ≥ 720p com `c=IOS_PRODUCER`.
- Portões: `fmt`, `clippy -D warnings` e `cargo test --workspace --locked` (787 ok).
- `cargo test --workspace --locked -- --ignored youtube`: 5 ok.

### 10.5 Limites

- Os clientes e versões vêm do yt-dlp de 23/11/2026. O YouTube muda isso com frequência. Quando a alta qualidade sumir, comparar com o `yt_dlp/extractor/youtube/_base.py` mais recente.
- Se todos os clientes falharem, a queda automática para 360p muxed continua como reserva (§3).
