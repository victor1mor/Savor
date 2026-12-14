# Prova de Download Real — X / Twitter (`S0168`)

## Verificação de 14/12/2026

O vídeo original, que retornara HTTP 500 em 07/12, continuava disponível. A resposta do CDN foi HTTP 200. O arquivo de 1.404.023 bytes teve o mesmo SHA-256 da prova anterior. O teste do Savor confirmou MP4 de 720 pixels de altura com áudio.

## Registro anterior


- **Data:** 2026-11-28
- **Escopo:** download real anônimo (sem login, sem cookies, sem API GraphQL/bearer/guest token) pela CLI do Savor via endpoint público de syndication (`GET https://cdn.syndication.twimg.com/tweet-result?id=<id>&token=<token>` usando `User-Agent: Savor/1.0`): vídeo MP4 progressivo de maior bitrate (com áudio), foto única em tamanho original (`name=orig`), galeria multi-mídia (`MediaKind::Gallery` expandida pela CLI), suporte a `/status/<id>/photo/<n>`, seguimento de link curto `t.co` e recusa tipada de rotas não suportadas (`UnsupportedUrl` código `2`) e tweets inexistentes/removidos/restritos. Cookies Netscape, `health.json` e estado `stable` pertencem à `S0169`.
- **Extrator:** `x-twitter` (ligado em `crates/savor-core/src/execution.rs::resolve_resource` ao lado de `youtube`, `instagram` e `tiktok`).

## Resumo das provas

| Caso | Conta pública | Endereço público usado | Resolução / Faixas (`ffprobe`) | Tamanho (bytes) | SHA-256 |
|---|---|---|---|---|---|
| Vídeo progressivo | `@historyinmemes` | `https://x.com/historyinmemes/status/1790637656616943991` | `728x720` (`h264` 589 kbps + áudio `aac` 128 kbps) | `1404023` | `a2caa263ef7a80576019b7d3f0914baddfe5aae27f66875c36b6cf4d4159803f` |
| Foto única (`name=orig`) | `@NASAWebb` | `https://x.com/NASAWebb/status/1546621080298835970` | Imagem JPEG (`1386x1415`, `mjpeg`) | `216152` | `c9e29641a33da37023dda5b0919a61868e4102941df0d67470046e2482efef97` |
| Galeria (item 1/2) | `@SpaceX` | `https://x.com/SpaceX/status/1845977050592723312` | Imagem JPEG (`2732x4096`, `mjpeg`) | `1033623` | `b25131f08d3f2249a42fe93347f00ac5c0e587e2680ecee3d724f834e11cbb46` |
| Galeria (item 2/2) | `@SpaceX` | `https://x.com/SpaceX/status/1845977050592723312` | Imagem JPEG (`4096x2304`, `mjpeg`) | `1512825` | `5c18a60b18c0a6551a6a22a5cbaaad4fc3ebd9b43481fd7b154abbfcf4ee3d9a` |

## 1. Vídeo público (`@historyinmemes` — `1790637656616943991`)

- **Data:** 2026-11-28
- **Endereço público usado:** `https://x.com/historyinmemes/status/1790637656616943991`

### 1.1 Inspeção via CLI

```powershell
.\target\debug\savor-cli.exe inspect https://x.com/historyinmemes/status/1790637656616943991
```

Saída obtida (exit code `0`):

```text
Inspeção da URL
  Título: One of the most intense moments in history https://t.co/Zgzhvix8ES
  URL Original: https://x.com/historyinmemes/status/1790637656616943991
  Extrator: x-twitter
  Formatos Encontrados: 3
```

### 1.2 Download real via CLI e `ffprobe`

```powershell
.\target\debug\savor-cli.exe download https://x.com/historyinmemes/status/1790637656616943991 -o <diretorio_temporario>\video
```

Saída obtida (exit code `0`):

```text
41d79a7b-bdea-4ac6-a01c-8f3b15a0e0de: completed — Some(Object {"blake3": String("2e38881bc7c52948819c11a344517eb634ae1681701ccaecddd98463d27afca7"), "file": String("<diretorio_temporario>\\video\\41d79a7b-bdea-4ac6-a01c-8f3b15a0e0de.mp4")})
```

Verificação do arquivo gravado (`Size`, `SHA-256` e `ffprobe`):

```text
FILE: 41d79a7b-bdea-4ac6-a01c-8f3b15a0e0de.mp4 | SIZE: 1404023 bytes | SHA256: a2caa263ef7a80576019b7d3f0914baddfe5aae27f66875c36b6cf4d4159803f
```

```text
codec_name=h264
codec_type=video
width=728
height=720
bit_rate=589421
codec_name=aac
codec_type=audio
bit_rate=128000
```

Observação: a melhor variante MP4 progressiva entregue pela CDN do X (`video_info.variants` com `bitrate: 2176000` nominal, `728x720`) tem exatamente `1.404.023` bytes (`Content-Length` confirmado no CDN `video.twimg.com`) e inclui vídeo `h264` e áudio `aac`.

## 2. Foto pública original (`@NASAWebb` — `1546621080298835970`)

- **Data:** 2026-11-28
- **Endereço público usado:** `https://x.com/NASAWebb/status/1546621080298835970`

### 2.1 Inspeção via CLI

```powershell
.\target\debug\savor-cli.exe inspect https://x.com/NASAWebb/status/1546621080298835970
```

Saída obtida (exit code `0`):

```text
Inspeção da URL
  Título: 👀 Sneak a peek at the deepest &amp; sharpest infrared image of the early universe ever taken — all in a day’s work for t...
  URL Original: https://x.com/NASAWebb/status/1546621080298835970
  Extrator: x-twitter
  Formatos Encontrados: 1
```

### 2.2 Download real via CLI e `ffprobe`

```powershell
.\target\debug\savor-cli.exe download https://x.com/NASAWebb/status/1546621080298835970 -o <diretorio_temporario>\photo
```

Saída obtida (exit code `0`):

```text
eee42613-e393-4e96-9232-ef77ed2863df: completed — Some(Object {"blake3": String("2aaf2d48f17d20eb714d6e621bde77bbb791faf747d16978b3c7476ec3478667"), "file": String("<diretorio_temporario>\\photo\\eee42613-e393-4e96-9232-ef77ed2863df.jpg")})
```

Verificação do arquivo gravado (`Size`, `SHA-256` e `ffprobe`):

```text
FILE: eee42613-e393-4e96-9232-ef77ed2863df.jpg | SIZE: 216152 bytes | SHA256: c9e29641a33da37023dda5b0919a61868e4102941df0d67470046e2482efef97
```

```text
codec_name=mjpeg
codec_type=video
width=1386
height=1415
bit_rate=N/A
```

Dimensões `1386x1415` conferem integralmente com `original_info` do tweet (versão `name=orig`).

## 3. Galeria multi-mídia (`@SpaceX` — `1845977050592723312`, 2 fotos)

- **Data:** 2026-11-28
- **Endereço público usado:** `https://x.com/SpaceX/status/1845977050592723312`

### 3.1 Inspeção via CLI

```powershell
.\target\debug\savor-cli.exe inspect https://x.com/SpaceX/status/1845977050592723312
```

Saída obtida (exit code `0`):

```text
Inspeção da URL
  Título: Liftoff and the final phases of booster catch as seen from the top of our second Starship launch and catch tower at Star...
  URL Original: https://x.com/SpaceX/status/1845977050592723312
  Extrator: x-twitter
  Formatos Encontrados: 0
  Itens no Carrossel: 2
```

### 3.2 Download real via CLI e `ffprobe`

```powershell
.\target\debug\savor-cli.exe download https://x.com/SpaceX/status/1845977050592723312 -o <diretorio_temporario>\gallery
```

Saída obtida (exit code `0`):

```text
3eab6cab-e22a-4737-9e6f-58bfb3191b06: completed — Some(Object {"blake3": String("6b3fa8bbd4dc92d545e960833f21fd379eb4344471095e8530253291f22fe53b"), "file": String("<diretorio_temporario>\\gallery\\3eab6cab-e22a-4737-9e6f-58bfb3191b06.jpg")})
35bfeb49-ebd2-477e-b27a-cda85d2376d2: completed — Some(Object {"blake3": String("94f09f767dc213840492215b373275c4fcb5d148815ef981122ea1d1cd8c623d"), "file": String("<diretorio_temporario>\\gallery\\35bfeb49-ebd2-477e-b27a-cda85d2376d2.jpg")})
```

Verificação dos arquivos gravados (`Size`, `SHA-256` e `ffprobe`):

```text
FILE: 3eab6cab-e22a-4737-9e6f-58bfb3191b06.jpg | SIZE: 1033623 bytes | SHA256: b25131f08d3f2249a42fe93347f00ac5c0e587e2680ecee3d724f834e11cbb46
codec_name=mjpeg
codec_type=video
width=2732
height=4096
bit_rate=N/A

FILE: 35bfeb49-ebd2-477e-b27a-cda85d2376d2.jpg | SIZE: 1512825 bytes | SHA256: 5c18a60b18c0a6551a6a22a5cbaaad4fc3ebd9b43481fd7b154abbfcf4ee3d9a
codec_name=mjpeg
codec_type=video
width=4096
height=2304
bit_rate=N/A
```

## 4. Recusas verificadas via CLI

### 4.1 Perfil de usuário (`UnsupportedUrl`, código `2`)

```powershell
.\target\debug\savor-cli.exe inspect https://x.com/NASA
```

Saída obtida (exit code `2`):

```text
Erro: Erro ao resolver URL: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Extração de perfil do X/Twitter ainda não suportado
```

### 4.2 Tweet inexistente (`HTTP 404`, código `6`)

```powershell
.\target\debug\savor-cli.exe inspect https://x.com/NASA/status/1790637656616943999
```

Saída obtida (exit code `6`):

```text
Erro: Erro ao resolver URL: [EXTRACT_FAILED] (EXTRACT) Este tweet não está disponível ou não existe no X/Twitter (HTTP 404)
```

## Teste ao vivo reproduzível

```powershell
cargo test --workspace --locked -- --ignored x_twitter
```

Cobre em `crates/savor/tests/integration.rs`:
- `x_twitter_live_video_download`: resolve e baixa `https://x.com/historyinmemes/status/1790637656616943991`, validando `JobState::Completed`, cabeçalho MP4 (`ftyp`), altura `720` (`728x720`) e faixa de áudio via `ffprobe`.
- `x_twitter_live_photo_download`: resolve e baixa `https://x.com/NASAWebb/status/1546621080298835970`, validando JPEG (`ffd8ff`) na resolução original `1386x1415`.
- `x_twitter_live_gallery_download`: resolve e baixa `https://x.com/SpaceX/status/1845977050592723312`, validando `MediaKind::Gallery` com 2 fotos originais (`2732x4096` e `4096x2304`).

## Ajuste após a auditoria (28/11/2026)

As saídas de `inspect` acima foram gravadas antes do ajuste e mostram o título cru do X (`&amp;` e o link `t.co` no fim). Desde o commit `fix(x-twitter): lista de extratores, titulo e erro de idade`, o título sai limpo: `&` decodificado e sem `https://t.co/...`. Os arquivos baixados não mudam (mesmo tamanho e SHA-256).

---

# Hardening, GIF ao vivo, Cookies Netscape e Health `stable` (`S0169`)

- **Data:** 2026-11-28
- **Decisão de escopo:** login no X (API GraphQL + bearer token + `auth_token`/`ct0`) fica fora desta caixa. Nenhuma conta real nem cookie real foi usado.

## 5. GIF animado ao vivo (`@NASA` — `1383483430235557889`)

- **Endereço público usado:** `https://x.com/NASA/status/1383483430235557889` (`type: "animated_gif"`)

### 5.1 Inspeção e download via CLI

```powershell
.\target\debug\savor-cli.exe inspect https://x.com/NASA/status/1383483430235557889
```

Saída obtida (exit code `0`):

```text
Inspeção da URL
  Título: 🚁 #MarsHelicopter Update We're targeting as soon as Monday for the first controlled flight on Mars. Watch with the team ...
  URL Original: https://x.com/NASA/status/1383483430235557889
  Extrator: x-twitter
  Formatos Encontrados: 1
```

```powershell
.\target\debug\savor-cli.exe download https://x.com/NASA/status/1383483430235557889 -o <diretorio_temporario>\gif
```

Saída obtida (exit code `0`):

```text
392a0c75-246b-440c-8ced-c32bbeb71d03: completed — Some(Object {"blake3": String("82a885ba15ac413d928b42df34d8ff0138bfff0b09e0151c5016d581c3c37844"), "file": String("<diretorio_temporario>\\gif\\392a0c75-246b-440c-8ced-c32bbeb71d03.mp4")})
```

### 5.2 Tamanho, SHA-256 e `ffprobe` (MP4 sem faixa de áudio)

```text
FILE: 392a0c75-246b-440c-8ced-c32bbeb71d03.mp4 | SIZE: 195719 bytes | SHA256: 4fbabf723b0e0cacb75ba5bb2ed3c19e05d4e908626e431e8d2dd80780a4e6a7
```

```text
codec_name=h264
codec_type=video
width=600
height=332
bit_rate=427890
```

## 6. Cookies Netscape inventados (`--cookies`) com isolamento completo

- **Premissa:** arquivo Netscape temporário fora do repositório contendo valores inventados (`auth_token` e `ct0` para `.x.com`/`.twitter.com`, além de `foreign_cookie` para `.example.org`).
- **Comportamento:** o Savor valida o arquivo Netscape, mas nunca envia cookies do usuário à syndication (`cdn.syndication.twimg.com`), a `t.co` nem às CDNs (`video.twimg.com`, `pbs.twimg.com`), e nunca grava esses valores em `MediaFormat.http_headers`, no `--dry-run` nem no SQLite.

### 6.1 `--dry-run --json` com `--cookies`

```powershell
.\target\debug\savor-cli.exe download https://x.com/historyinmemes/status/1790637656616943991 --cookies <diretorio_temporario>\cookies_falso.txt --dry-run --json
```

Verificado (exit code `0`): `http_headers: null` e nenhum dos valores inventados aparece na saída JSON.

### 6.2 Download real com `--cookies` e verificação no SQLite

```powershell
.\target\debug\savor-cli.exe download https://x.com/historyinmemes/status/1790637656616943991 --cookies <diretorio_temporario>\cookies_falso.txt -o <diretorio_temporario>\cookies_video
```

Saída obtida (exit code `0`):

```text
8ddc3655-4b55-4840-9f61-cafc8b3885d2: completed — Some(Object {"blake3": String("2e38881bc7c52948819c11a344517eb634ae1681701ccaecddd98463d27afca7"), "file": String("<diretorio_temporario>\\cookies_video\\8ddc3655-4b55-4840-9f61-cafc8b3885d2.mp4")})
```

Comparação com a §1:
- **Tamanho:** `1404023` bytes (idêntico).
- **SHA-256:** `a2caa263ef7a80576019b7d3f0914baddfe5aae27f66875c36b6cf4d4159803f` (idêntico ao da §1).
- **Banco SQLite (`s0169.db`, `184320` bytes):** nenhum dos valores inventados aparece no arquivo do banco.

## 7. Recusas verificadas com código `4` (`AUTH_REQUIRED`)

### 7.1 Arquivo de cookies inexistente

```powershell
.\target\debug\savor-cli.exe download https://x.com/historyinmemes/status/1790637656616943991 --cookies <diretorio_temporario>\nao_existe.txt
```

Saída obtida (exit code `4`):

```text
Erro: [COOKIES_FILE_UNREADABLE] (AUTH) Falha ao ler arquivo de cookies Netscape: O sistema não pode encontrar o arquivo especificado. (os error 2)
```

### 7.2 Tweet que exige login (tombstone restrito/sensível)

```powershell
.\target\debug\savor-cli.exe inspect https://x.com/freethenipple/status/643211948184596480
```

Saída obtida (exit code `4`):

```text
Erro: Erro ao resolver URL: [EXTRACT_AUTH_REQUIRED] (AUTH) Este tweet do X/Twitter é protegido ou sensível e exige login; o Savor ainda não baixa do X/Twitter com login (enviar cookies não libera este tweet)
```

## 8. Testes ao vivo reproduzíveis (`S0168` + `S0169`)

```powershell
cargo test --workspace --locked -- --ignored x_twitter
```

Cobre em `crates/savor/tests/integration.rs`:
- `x_twitter_live_video_download`: vídeo MP4 progressivo `728x720` (`h264` + `aac`).
- `x_twitter_live_photo_download`: foto original `1386x1415` (`name=orig`).
- `x_twitter_live_gallery_download`: galeria com 2 fotos originais (`2732x4096` e `4096x2304`).
- `x_twitter_live_gif_download`: GIF animado institucional (`@NASA/1383483430235557889`), MP4 `600x332` sem faixa de áudio (`195719` bytes, SHA-256 `4fbabf723b0e0cacb75ba5bb2ed3c19e05d4e908626e431e8d2dd80780a4e6a7`).
- `x_twitter_live_fake_cookies_download`: cookies inventados em arquivo Netscape temporário, SHA-256 idêntico ao da §1 e zero vazamento em `MediaFormat.http_headers`, `DownloadPlan` e SQLite.
