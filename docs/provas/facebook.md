# Prova de Download Real — Facebook (`S0172`)

## Verificação de 14/12/2026

O Reel público que antes usava VP9 passou a oferecer AV1.
O plano indicou AV1 e o ffprobe confirmou AV1, áudio AAC e 480×848 no MP4 de 676.871 bytes.
Os testes DASH comparam o codec recebido com o plano e continuam verificando a resolução, a faixa de áudio e o tamanho do arquivo.

## Registro anterior


- **Data:** 2026-11-29
- **Escopo:** download real anônimo (sem login, sem cookies, sem POST GraphQL e sem API `tahoe`) pela CLI do Savor a partir dos blocos `<script ... data-sjs>` (`ScheduledServerJS` / `RelayPrefetchedStreamCache`) das páginas públicas do Facebook: vídeo DASH em 1080p VP9 + AAC (merge via `MergeVideoAudio` / FFmpeg), Reel DASH (via `/watch/?v=<id>&_rdr`) e vídeo progressivo SD com áudio, além de recusa de rota não suportada (código `2`) e erro em vídeo inexistente (código `6`). Cookies Netscape, hardening, `health.json` e estado `stable` pertencem à `S0173`.
- **Extrator:** `facebook` (ligado em `crates/savor-core/src/execution.rs::resolve_resource` e `online_descriptors`).
- **Decisão sobre User-Agent:**
  - **Página HTML do Facebook (`www.facebook.com`):** usa `Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36` (decisão do dono do projeto exclusiva para o Facebook, pois com `"Savor/1.0"` o Facebook entrega no máximo 720p, enquanto com este nome entrega 1080p VP9), acompanhado de `Accept: text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8` e `Accept-Language: en-US,en;q=0.5`.
  - **`Sec-Fetch-Mode: navigate`:** **não foi necessário** — os 3 endereços da prova entregaram todos os dados e o manifesto DASH 1080p sem esse cabeçalho.
  - **Download da mídia (`fbcdn.net`):** **não precisou** do User-Agent de navegador; o CDN aceitou `"Savor/1.0"` normalmente (`MediaFormat.http_headers = None`).

## Resumo das provas

| Caso | Endereço público usado | Resolução / Faixas (`ffprobe`) | Duração | Tamanho (bytes) | SHA-256 |
|---|---|---|---|---|---|
| 1. Vídeo DASH 1080p | `https://www.facebook.com/cnn/videos/10155529876156509/` | `1080x1080` (`vp9` 1.347 kbps + áudio `aac` 48 kHz 47,8 kbps) | `44,48 s` | `7725292` | `3a357ed0bf2b8a776ac3616a678e7978acec365866768b85d23e227e888f2421` |
| 2. Reel DASH | `https://www.facebook.com/reel/1195289147628387` | `480x848` (`vp9` 492 kbps + áudio `aac` 48 kHz 60,9 kbps) | `9,57 s` | `669110` | `1b1f50aba9b4891ac607d889611226ba72fefc353036a06de0d162aecb8e4401` |
| 3. Vídeo só progressivo | `https://www.facebook.com/video.php?v=274175099429670` | `400x300` (`h264` 267 kbps + áudio `aac` 44,1 kHz) | `131,03 s` | `4472703` | `5e51fd6c36b9b2b631414e7fd2ca043534157bc056d0fff506be36923ecd81f0` |

## 1. Vídeo DASH em 1080p (`cnn/videos/10155529876156509`)

- **Data:** 2026-11-29
- **Endereço público usado:** `https://www.facebook.com/cnn/videos/10155529876156509/`

### 1.1 Inspeção via CLI

```powershell
target\debug\savor-cli.exe inspect https://www.facebook.com/cnn/videos/10155529876156509/
```

Saída obtida (exit code `0`):

```text
Inspeção da URL
  Título: Holocaust survivor becomes US citizen
  URL Original: https://www.facebook.com/cnn/videos/10155529876156509/
  Extrator: facebook
  Formatos Encontrados: 7
```

### 1.2 Download real via CLI, tamanho, SHA-256 e `ffprobe`

```powershell
target\debug\savor-cli.exe download https://www.facebook.com/cnn/videos/10155529876156509/ -o <pasta_temporaria>\dash1080
```

Saída obtida (exit code `0`):

```text
5497919e-0354-4a13-af85-79c8604868b4: completed — Some(Object {"blake3": String("f9a322d72ea03cb82ed7ce4facc74a1fa2eb8db379a7e78923f90f098a13dc30"), "file": String("<pasta_temporaria>\\dash1080\\5497919e-0354-4a13-af85-79c8604868b4.mp4")})
```

Verificação do arquivo gravado (`Size`, `SHA-256` e `ffprobe`):

```text
FILE: 5497919e-0354-4a13-af85-79c8604868b4.mp4 | SIZE: 7725292 bytes | SHA256: 3a357ed0bf2b8a776ac3616a678e7978acec365866768b85d23e227e888f2421
```

```text
codec_name=vp9
codec_type=video
width=1080
height=1080
duration=44.144144
bit_rate=1347090
codec_name=aac
codec_type=audio
sample_rate=48000
duration=44.477417
bit_rate=47841
duration=44.477417
size=7725292
```

## 2. Reel DASH (`reel/1195289147628387`)

- **Data:** 2026-11-29
- **Endereço público usado:** `https://www.facebook.com/reel/1195289147628387` (buscado via `https://www.facebook.com/watch/?v=1195289147628387&_rdr`)

### 2.1 Inspeção via CLI

```powershell
target\debug\savor-cli.exe inspect https://www.facebook.com/reel/1195289147628387
```

Saída obtida (exit code `0`):

```text
Inspeção da URL
  Título: 9.9K views · 339 reactions | When your trying to help your partner out with an arrest and #FAAFO games begin. Let the “Slapathon” commence!! 👊👋 | Beast Camp Training
  URL Original: https://www.facebook.com/beastcamptraining/videos/1195289147628387/
  Extrator: facebook
  Formatos Encontrados: 5
```

### 2.2 Download real via CLI, tamanho, SHA-256 e `ffprobe`

```powershell
target\debug\savor-cli.exe download https://www.facebook.com/reel/1195289147628387 -o <pasta_temporaria>\reel
```

Saída obtida (exit code `0`):

```text
3dbd387d-93d9-47ef-a74c-e98fe181677e: completed — Some(Object {"blake3": String("2c6b9a216efee07785744dd1c85611d4cd45829a004f2ad54fb134089247f636"), "file": String("<pasta_temporaria>\\reel\\3dbd387d-93d9-47ef-a74c-e98fe181677e.mp4")})
```

Verificação do arquivo gravado (`Size`, `SHA-256` e `ffprobe`):

```text
FILE: 3dbd387d-93d9-47ef-a74c-e98fe181677e.mp4 | SIZE: 669110 bytes | SHA256: 1b1f50aba9b4891ac607d889611226ba72fefc353036a06de0d162aecb8e4401
```

```text
codec_name=vp9
codec_type=video
width=480
height=848
duration=9.566667
bit_rate=492511
codec_name=aac
codec_type=audio
sample_rate=48000
duration=9.536000
bit_rate=60907
duration=9.566667
size=669110
```

## 3. Vídeo só progressivo (`video.php?v=274175099429670`)

- **Data:** 2026-11-29
- **Endereço público usado:** `https://www.facebook.com/video.php?v=274175099429670`

### 3.1 Inspeção via CLI

```powershell
target\debug\savor-cli.exe inspect https://www.facebook.com/video.php?v=274175099429670
```

Saída obtida (exit code `0`):

```text
Inspeção da URL
  Título: 119 reactions · 1.4K shares | Asif Nawab Butt on Reels
  URL Original: https://www.facebook.com/video.php?v=274175099429670
  Extrator: facebook
  Formatos Encontrados: 1
```

### 3.2 Download real via CLI, tamanho, SHA-256 e `ffprobe`

```powershell
target\debug\savor-cli.exe download https://www.facebook.com/video.php?v=274175099429670 -o <pasta_temporaria>\prog
```

Saída obtida (exit code `0`):

```text
ec0151e0-4d78-4e88-af8f-7578b299f555: completed — Some(Object {"blake3": String("cbb6a662629f295ec91066cd883635dd3a2a016957b08ab34446f19680205a0b"), "file": String("<pasta_temporaria>\\prog\\ec0151e0-4d78-4e88-af8f-7578b299f555.mp4")})
```

Verificação do arquivo gravado (`Size`, `SHA-256` e `ffprobe`):

```text
FILE: ec0151e0-4d78-4e88-af8f-7578b299f555.mp4 | SIZE: 4472703 bytes | SHA256: 5e51fd6c36b9b2b631414e7fd2ca043534157bc056d0fff506be36923ecd81f0
```

```text
codec_name=h264
codec_type=video
width=400
height=300
duration=131.000000
bit_rate=267314
codec_name=aac
codec_type=audio
sample_rate=44100
duration=131.030204
bit_rate=3101
duration=131.030204
size=4472703
```

## 4. Recusas verificadas via CLI

### 4.1 Rota recusada: perfil/página (`UnsupportedUrl`, código `2`)

```powershell
target\debug\savor-cli.exe inspect https://www.facebook.com/meta
```

Saída obtida (exit code `2`):

```text
Erro: Erro ao resolver URL: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Extração de perfil ou página do Facebook ainda não suportado
```

### 4.2 Vídeo inexistente (`ExtractionFailed`, código `6`)

```powershell
target\debug\savor-cli.exe inspect https://www.facebook.com/watch/?v=99999999999999999
```

Saída obtida (exit code `6`):

```text
Erro: Erro ao resolver URL: [EXTRACT_FAILED] (EXTRACT) Nenhum vídeo encontrado nesta página do Facebook
```

## 5. Teste ao vivo reproduzível

```powershell
cargo test --workspace --locked -- --ignored facebook
```

Cobre em `crates/savor/tests/integration.rs`:
- `facebook_live_dash_1080p_video_download`: resolve e baixa `https://www.facebook.com/cnn/videos/10155529876156509/`, validando `JobState::Completed`, cabeçalho MP4 (`ftyp`), `1080x1080`, `vp9` e áudio `aac` via `ffprobe`.
- `facebook_live_reel_dash_download`: resolve e baixa `https://www.facebook.com/reel/1195289147628387`, validando `480x848`, `vp9` e áudio `aac`.
- `facebook_live_progressive_video_download`: resolve e baixa `https://www.facebook.com/video.php?v=274175099429670`, validando vídeo e áudio no MP4 progressivo.
- `facebook_live_fake_cookies_download`: cria arquivo Netscape temporário (fora do repositório) com `c_user`, `xs`, `datr` inventados para `.facebook.com` e `foreign_cookie` para `.example.org`; baixa `https://www.facebook.com/cnn/videos/10155529876156509/`, conferindo `1080x1080` (`vp9` + `aac`), tamanho (`7725292` bytes) e SHA-256 idênticos ao download sem cookies, e ausência de qualquer segredo em `MediaFormat.http_headers`, `DownloadPlan`, `DownloadPlan::redacted()` e no banco SQLite (e `-wal`/`-shm`).

---

## 6. Prova S0173 — Cookies Netscape inventados, Recusas Código 4 e Health `stable`

- **Data:** 2026-11-29
- **Escopo:** hardening do extrator do Facebook (`S0173`) com envio de cookies Netscape escopados apenas na página do Facebook, verificação de não vazamento em `fbcdn.net` / `DownloadPlan` / `--dry-run --json` / SQLite (`-wal`), comportamento real do Facebook com cookies inventados, recusas código `4` (`--cookies` inexistente e malformado) e publicação em `docs/extractors/health.json` como `stable` com `canary_url`.
- **Limitação declarada:** nenhuma conta, senha ou cookie real foi utilizado. Conteúdo privado, de grupo fechado ou restrito por idade continua recusando com código `4` (`AuthenticationRequired`) e não foi provado ao vivo.

### 6.1 Comportamento observado no Facebook com cookies inventados

Arquivo Netscape temporário usado (fora do repositório, em `<pasta_temporaria>\fb_fake_cookies.txt`, sem BOM UTF-8):

```text
# Netscape HTTP Cookie File
.facebook.com	TRUE	/	TRUE	1893456000	c_user	999000111222333
.facebook.com	TRUE	/	TRUE	1893456000	xs	fake_fb_xs_s0173_cli_secret
.facebook.com	TRUE	/	TRUE	1893456000	datr	fake_fb_datr_s0173_cli_secret
.example.org	TRUE	/	TRUE	1893456000	foreign_cookie	foreign_cookie_s0173_cli_secret
```

**O que o Facebook fez ao vivo:** ao receber `Cookie: c_user=999000111222333; xs=...; datr=...` na página pública `https://www.facebook.com/cnn/videos/10155529876156509/`, o servidor do Facebook **ignorou os cookies de sessão inventados** para o conteúdo público e respondeu `HTTP 200` com o HTML SSR completo e o manifesto DASH 1080p normalmente (não redirecionou para `/login`, não redirecionou para `/checkpoint` e não exibiu muro de login). Por isso, a nova tentativa sem cookies (`cookies_expired_warning`) **não precisou ser acionada** (`cookies_expired_warning=None`). O fluxo defensivo de 1 retry sem cookies fica garantido pela suíte offline em `crates/savor-testkit/tests/facebook_hardening_test.rs` para casos em que uma sessão vencida provoque `/login`, `/checkpoint`, `REDIRECT_LIMIT` ou muro de login.

### 6.2 `--dry-run --json` com cookies inventados (sem vazamento e sem headers no CDN)

```powershell
$env:SAVOR_STORAGE_URL = "<pasta_temporaria>\queue.db"
target\debug\savor-cli.exe download https://www.facebook.com/cnn/videos/10155529876156509/ --cookies <pasta_temporaria>\fb_fake_cookies.txt --dry-run --json
```

Saída obtida (exit code `0`, zero ocorrência dos valores inventados e `"http_headers":null` nos formatos `fbcdn.net`):

```text
{"dry_run":true,"plan":{"concurrency_policy":{"download_rate_limit_bytes_per_sec":null,"max_fragment_threads":4,"max_parallel_downloads":4},"effective_format_policy":"best_quality","id":"1387520b-9e86-4b96-aef5-21f3ab0b2ec1","output_dir":"~/Downloads/Savor","output_template":"%(title)s [%(id)s].%(ext)s","post_processing_steps":["merge_video_audio"],"request_id":"c609cc49-3902-4470-a66f-04e97684d433","resource_identity":{"content_id":"10155529876156509","extractor_id":"facebook","platform_id":"facebook"},"retry_policy":{"backoff_multiplier":2.0,"initial_backoff_ms":1000,"max_backoff_ms":30000,"max_retries":3,"retry_on_network_errors":true},"schema_version":1,"selected_formats":[{"acodec":null,"bitrate":1872083,"byte_count":null,"ext":"mp4","extra":null,"format_id":"dash-1080x1080-1740195457241843v","frame_rate":null,"http_headers":null,"media_kind":"video","protocol":"direct","quality_label":"1080x1080","quality_score":1080999,"resolution":{"height":1080,"width":1080},"url":"https://video.ffor50-1.fna.fbcdn.net/...","vcodec":"vp09.00.40.08.01.02.02.02.00"},{"acodec":"mp4a.40.29","bitrate":49237,"byte_count":null,"ext":"m4a","extra":null,"format_id":"dash-audio-1406037693452367a","frame_rate":null,"http_headers":null,"media_kind":"audio","protocol":"direct","quality_label":"49k","quality_score":49,"resolution":null,"url":"https://video.ffor50-1.fna.fbcdn.net/...","vcodec":null}]}}
```

### 6.3 Download real via CLI com cookies inventados, SHA-256, `ffprobe` e verificação SQLite

```powershell
$env:SAVOR_STORAGE_URL = "<pasta_temporaria>\queue.db"
target\debug\savor-cli.exe download https://www.facebook.com/cnn/videos/10155529876156509/ --cookies <pasta_temporaria>\fb_fake_cookies.txt -o <pasta_temporaria>\out
```

Saída obtida (exit code `0`):

```text
f11d5ae8-2972-4b83-9722-1f37194402fb: completed — Some(Object {"blake3": String("f9a322d72ea03cb82ed7ce4facc74a1fa2eb8db379a7e78923f90f098a13dc30"), "file": String("<pasta_temporaria>\\out\\f11d5ae8-2972-4b83-9722-1f37194402fb.mp4")})
```

Verificação do arquivo gravado (`Size`, `SHA-256`, `ffprobe` e SQLite):

```text
FILE: f11d5ae8-2972-4b83-9722-1f37194402fb.mp4 | SIZE: 7725292 bytes | SHA256: 3a357ed0bf2b8a776ac3616a678e7978acec365866768b85d23e227e888f2421
```

O tamanho (`7725292` bytes), BLAKE3 (`f9a322...dc30`) e SHA-256 (`3a357ed0bf2b8a776ac3616a678e7978acec365866768b85d23e227e888f2421`) são idênticos aos da seção 1.2 (download sem cookies).

```text
codec_name=vp9
codec_type=video
width=1080
height=1080
duration=44.144144
bit_rate=1347090
codec_name=aac
codec_type=audio
sample_rate=48000
duration=44.477417
bit_rate=47841
duration=44.477417
size=7725292
```

Inspeção do banco SQLite (`<pasta_temporaria>\queue.db`, `184320` bytes): **nenhum** valor de cookie inventado encontrado (`999000111222333`, `fake_fb_xs_s0173_cli_secret`, `fake_fb_datr_s0173_cli_secret`, `foreign_cookie_s0173_cli_secret`).

### 6.4 Recusas código `4` (`--cookies` inexistente e malformado)

#### Arquivo de cookies inexistente (`COOKIES_FILE_UNREADABLE`, código `4`)

```powershell
target\debug\savor-cli.exe download https://www.facebook.com/cnn/videos/10155529876156509/ --cookies <pasta_temporaria>\nao_existe.txt
```

Saída obtida (exit code `4`):

```text
Erro: [COOKIES_FILE_UNREADABLE] (AUTH) Falha ao ler arquivo de cookies Netscape: O sistema não pode encontrar o arquivo especificado. (os error 2)
```

#### Arquivo de cookies malformado (`COOKIES_FILE_INVALID`, código `4`, sem vazar segredo)

```powershell
target\debug\savor-cli.exe download https://www.facebook.com/cnn/videos/10155529876156509/ --cookies <pasta_temporaria>\fb_bad_cookies.txt
```

Saída obtida (exit code `4`, sem vazar `fake_fb_xs_s0173_cli_secret`):

```text
Erro: [COOKIES_FILE_INVALID] (AUTH) Arquivo de cookies Netscape inválido: [AUTH_NETSCAPE_INVALID_LINE] (AUTH) Linha 1: formato Netscape inválido. Esperados 7 campos separados por TAB, encontrados 5
```

### 6.5 Saída de `savor-cli extractor show facebook`

```powershell
target\debug\savor-cli.exe extractor show facebook
```

Saída obtida (exit code `0`):

```text
{"canary_url":"https://www.facebook.com/cnn/videos/10155529876156509/","id":"facebook","name":"Facebook Extractor","state":"stable","supported_hosts":["facebook.com","www.facebook.com","m.facebook.com","mbasic.facebook.com","web.facebook.com","fb.watch","fb.com"],"version":"1.0.0"}
```
