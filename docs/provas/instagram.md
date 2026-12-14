# Prova de Download Real — Instagram (`S0160`)

- **Data:** 2026-11-26
- **Escopo:** download anônimo (sem login) de post público com foto, vídeo/reel (incluindo merge adaptativo vídeo DASH HD + áudio `m4a`) e carrossel. Stories, destaques e perfis recusam com erro tipado de autenticação (`ExtractError::AuthenticationRequired`) — escopo de cookies/login pertence à `S0161`.
- **Extrator:** `instagram` (fluxo anônimo via `GET https://www.instagram.com/` + `POST https://www.instagram.com/api/graphql` `PolarisLoggedOutDesktopWWWPostRootContentQuery` + parsing de `video_dash_manifest` via `savor_media::dash::parser::parse_mpd`, com reserva `GET https://www.instagram.com/p/<shortcode>/` via `<script data-sjs>` `RelayPrefetchedStreamCache`).

## Resumo das provas

| Caso | Conta pública | Endereço público usado | Resolução / Faixas (`ffprobe`) | Tamanho (bytes) | SHA-256 |
|---|---|---|---|---|---|
| Foto | `@iss` | `https://www.instagram.com/p/mf0PAYtPrg/` | Imagem JPEG original (`640x640`) | `101028` | `b220e95e0f243b1d6255175f673785a92270a66c2762c2ef76f0056ecede0b34` |
| Reel (`Chunk8-jurw`) | `@instagram` | `https://www.instagram.com/reel/Chunk8-jurw/` | `720x1280` (`h264`, 2867 kbps; Instagram envia `has_audio: false` / `should_mute_audio: true` neste shortcode) | `1949801` | `64c7d81d2251172ed0f9beaf3a753765adb7afdd8f93e86aee5aed3675f8e35e` |
| Reel (`CDUMkliABpa`) | `@instagram` | `https://www.instagram.com/reel/CDUMkliABpa/` | `720x1280` (`h264`, 1792 kbps) + áudio (`aac`, 128 kbps) | `3257606` | `8a93346d47dce268e3d4f6bc58f7b956c3b920e9001b2a7bc6ba9fec5adbdd26` |
| Reel recente (`DgLBIFYxY4O`) | `@instagram` | `https://www.instagram.com/reel/DgLBIFYxY4O/` | `720x1280` (`h264`, 1586 kbps) + áudio (`aac`, 78 kbps) | `5709423` | `4c2739638d9aed042973c7ebf6fa63e270b1e6e90fcbaa722058b37173630ad6` |
| Carrossel (item 1/3) | `@instagram` | `https://www.instagram.com/p/BQ0eAlwhDrw/` | Vídeo MP4 (`ftypisom`) | `39880` | `59d00f39425b4a5b9af126c7fc403bdf925890848880efce0edc5e24799d4a01` |
| Carrossel (item 2/3) | `@instagram` | `https://www.instagram.com/p/BQ0eAlwhDrw/` | Vídeo MP4 (`ftypisom`) | `2526477` | `766306e24a0bfb85161c8331075cd751dfd6945c103131ed32b43a49db4c7aed` |
| Carrossel (item 3/3) | `@instagram` | `https://www.instagram.com/p/BQ0eAlwhDrw/` | Vídeo MP4 (`ftypisom`) | `960036` | `55fec900fd37948ae3998159033729d3e5237cbce6f02819176e74688e08c760` |

## 1. Foto pública (`@iss` — `mf0PAYtPrg`)

- **Data:** 2026-11-26
- **Endereço público usado:** `https://www.instagram.com/p/mf0PAYtPrg/`

### 1.1 Inspeção via CLI

```powershell
.\target\debug\savor-cli.exe inspect https://www.instagram.com/p/mf0PAYtPrg/
```

Saída obtida (exit code `0`):

```text
Inspeção da URL
  Título: "Back on ISS, life is good." - Swanny

#nasa #iss #exp39 #cupola #international #space #station #soyuz #earth
  URL Original: https://www.instagram.com/p/mf0PAYtPrg/
  Extrator: instagram
  Formatos Encontrados: 5
```

### 1.2 Download real via CLI

```powershell
.\target\debug\savor-cli.exe download https://www.instagram.com/p/mf0PAYtPrg/ -o <diretorio_temporario>\photo
```

Saída obtida (exit code `0`):

```text
5cd7da91-cc71-44ad-9b80-f7463a6ce73c: completed — Some(Object {"blake3": String("d3e7af4f0da1752053da6cf53a2d9e42e405aaa56e745a836aa55b87e2dce08d"), "file": String("<diretorio_temporario>\\photo\\5cd7da91-cc71-44ad-9b80-f7463a6ce73c.jpg")})
```

Verificação do arquivo gravado:

```text
File: 5cd7da91-cc71-44ad-9b80-f7463a6ce73c.jpg | Size: 101028 bytes | SHA256: b220e95e0f243b1d6255175f673785a92270a66c2762c2ef76f0056ecede0b34 | Magic: ffd8ffe000104a4649460001
```

## 2. Reel público (`@instagram` — `Chunk8-jurw`)

- **Data:** 2026-11-26
- **Endereço público usado:** `https://www.instagram.com/reel/Chunk8-jurw/`
- **Observação de origem:** com o parsing do `video_dash_manifest`, o vídeo subiu de 480×854 (918 KB) para **720×1280** (1.95 MB, ~2867 kbps). Neste shortcode específico, o próprio Instagram retorna `has_audio: false` e `clips_metadata.music_info.music_consumption_info.should_mute_audio: true` (`"This song is currently unavailable."`), sem faixa de áudio no MPD; por isso o arquivo final contém apenas a faixa de vídeo em 720×1280. Reels com áudio disponível fazem o merge automático vídeo+áudio (comprovado em §3 e §4).

### 2.1 Inspeção via CLI

```powershell
.\target\debug\savor-cli.exe inspect https://www.instagram.com/reel/Chunk8-jurw/
```

Saída obtida (exit code `0`):

```text
Inspeção da URL
  Título: “Gingerton”

@august_thegingercat (August) loves dressing up and posing for the camera. “Most of her clothes are made by her grandmother, who designs all her outfits,” says Imlinenla, August’s human. “We always try to get inspiration from movies or actresses, even though the designs are not that accurate.” 😸

#WeeklyFluff

Reel by @august_thegingercat
Music by @amaria_bb
  URL Original: https://www.instagram.com/reel/Chunk8-jurw/
  Extrator: instagram
  Formatos Encontrados: 7
```

### 2.2 Download real via CLI e `ffprobe`

```powershell
.\target\debug\savor-cli.exe download https://www.instagram.com/reel/Chunk8-jurw/ -o <diretorio_temporario>\chunk8
```

Saída obtida (exit code `0`):

```text
04d1893c-f473-4cd4-955f-196784270f9b: completed — Some(Object {"blake3": String("f203075f91120786019c8c1464e68e3c20c62a028ce210294f2a876917280674"), "file": String("<diretorio_temporario>\\chunk8\\04d1893c-f473-4cd4-955f-196784270f9b.mp4")})
```

Verificação do arquivo gravado (`Size`, `SHA-256` e `ffprobe`):

```text
FILE: 04d1893c-f473-4cd4-955f-196784270f9b.mp4 | SIZE: 1949801 bytes | SHA256: 64c7d81d2251172ed0f9beaf3a753765adb7afdd8f93e86aee5aed3675f8e35e
```

```text
codec_name=h264
codec_type=video
width=720
height=1280
bit_rate=2866960
```

## 3. Reel público com áudio (`@instagram` — `CDUMkliABpa`)

- **Data:** 2026-11-26
- **Endereço público usado:** `https://www.instagram.com/reel/CDUMkliABpa/`

### 3.1 Inspeção via CLI

```powershell
.\target\debug\savor-cli.exe inspect https://www.instagram.com/reel/CDUMkliABpa/
```

Saída obtida (exit code `0`):

```text
Inspeção da URL
  Título: I definitely need a mountain lake  close by to practice SUP 🏔😍

#standuppaddleboarding #damestravel #citizenfemme #nomadgirls #globelletravels #girlsvsglobe #finditliveit #agameoftones #letsgosomewhere #liveauthentic #theoutbound #speechlessplaces #meettheworld #cyclinggirl #surfgirl#mountainlake #darlingescapes #ladiesgoneglobal #outdoorwomen #journeysofgirls
  URL Original: https://www.instagram.com/reel/CDUMkliABpa/
  Extrator: instagram
  Formatos Encontrados: 7
```

### 3.2 Download real via CLI e `ffprobe`

```powershell
.\target\debug\savor-cli.exe download https://www.instagram.com/reel/CDUMkliABpa/ -o <diretorio_temporario>\cdum
```

Saída obtida (exit code `0`):

```text
10f9d015-a356-45f7-abb9-db86edc857d9: completed — Some(Object {"blake3": String("3fee6b3ab24281786e9e794502eab88bb26e796918732e7eda6dfae5b6cf4337"), "file": String("<diretorio_temporario>\\cdum\\10f9d015-a356-45f7-abb9-db86edc857d9.mp4")})
```

Verificação do arquivo gravado (`Size`, `SHA-256` e `ffprobe`):

```text
FILE: 10f9d015-a356-45f7-abb9-db86edc857d9.mp4 | SIZE: 3257606 bytes | SHA256: 8a93346d47dce268e3d4f6bc58f7b956c3b920e9001b2a7bc6ba9fec5adbdd26
```

```text
codec_name=h264
codec_type=video
width=720
height=1280
bit_rate=1792019
codec_name=aac
codec_type=audio
bit_rate=128332
```

## 4. Reel recente com áudio separado no MPD (`@instagram` — `DgLBIFYxY4O`)

- **Data:** 2026-11-26
- **Endereço público usado:** `https://www.instagram.com/reel/DgLBIFYxY4O/`

### 4.1 Inspeção via CLI

```powershell
.\target\debug\savor-cli.exe inspect https://www.instagram.com/reel/DgLBIFYxY4O/
```

Saída obtida (exit code `0`):

```text
Inspeção da URL
  Título: the teefies are teefying 🐶

#InTheMoment

Video by @nolatheiggy
  URL Original: https://www.instagram.com/reel/DgLBIFYxY4O/
  Extrator: instagram
  Formatos Encontrados: 4
```

### 4.2 Download real via CLI e `ffprobe`

```powershell
.\target\debug\savor-cli.exe download https://www.instagram.com/reel/DgLBIFYxY4O/ -o <diretorio_temporario>\dglb
```

Saída obtida (exit code `0`):

```text
6bbdd9ae-6652-4959-a777-dc8803397f92: completed — Some(Object {"blake3": String("f4206dcb9464bdca985dc47e12197adff145a9d19e86f9144711326d71d5114d"), "file": String("<diretorio_temporario>\\dglb\\6bbdd9ae-6652-4959-a777-dc8803397f92.mp4")})
```

Verificação do arquivo gravado (`Size`, `SHA-256` e `ffprobe`):

```text
FILE: 6bbdd9ae-6652-4959-a777-dc8803397f92.mp4 | SIZE: 5709423 bytes | SHA256: 4c2739638d9aed042973c7ebf6fa63e270b1e6e90fcbaa722058b37173630ad6
```

```text
codec_name=h264
codec_type=video
width=720
height=1280
bit_rate=1586197
codec_name=aac
codec_type=audio
bit_rate=77547
```

## 5. Carrossel público (`@instagram` — `BQ0eAlwhDrw`, 3 itens)

- **Data:** 2026-11-26
- **Endereço público usado:** `https://www.instagram.com/p/BQ0eAlwhDrw/`

### 5.1 Inspeção via CLI

```powershell
.\target\debug\savor-cli.exe inspect https://www.instagram.com/p/BQ0eAlwhDrw/
```

Saída obtida (exit code `0`):

```text
Inspeção da URL
  Título: Surprise! 🎉 Swipe left on the post above to see more.
Starting today, you can share up to 10 photos and videos in one post on Instagram. With this update, you no longer have to choose the single best photo or video from an experience you want to remember.
When uploading to your feed, you’ll see a new icon to select multiple photos and videos. It’s easy to control exactly how your post will look. You can tap and hold to change the order, apply a filter to everything at once or edit one by one. These posts have a single caption and are square-only for now.
On a profile grid, you’ll notice the first photo or video of a post has a little icon, which means there’s more to see. And in feed, you’ll see blue dots at the bottom of these posts to let you know you can swipe to see more. You can like and comment on them just like a regular post.
This update is available as part of Instagram version 10.9 for iOS in the Apple App Store and for Android on Google Play. To learn more, check out help.instagram.com.
  URL Original: https://www.instagram.com/p/BQ0eAlwhDrw/
  Extrator: instagram
  Formatos Encontrados: 0
  Itens no Carrossel: 3
```

### 5.2 Download real via CLI

```powershell
.\target\debug\savor-cli.exe download https://www.instagram.com/p/BQ0eAlwhDrw/ -o <diretorio_temporario>\carousel
```

Saída obtida (exit code `0`, 3/3 itens `completed`):

```text
0b4519d3-f196-4b56-9ffd-9118c4ee3297: completed — Some(Object {"blake3": String("e9a0585ec2a98886c7b13fb0115c77769fb99aac4c099081c57565ad5eff95c5"), "file": String("<diretorio_temporario>\\carousel\\0b4519d3-f196-4b56-9ffd-9118c4ee3297.mp4")})
d8594f7f-28ca-4bee-a401-350385181b7f: completed — Some(Object {"blake3": String("0762a713378b7be0037cd974ce67029945ddc7b8f991eb4f26c65f559c441839"), "file": String("<diretorio_temporario>\\carousel\\d8594f7f-28ca-4bee-a401-350385181b7f.mp4")})
9aa0328f-1592-4e95-9c2a-723509f92d16: completed — Some(Object {"blake3": String("a2bcf2560c7543108fddfa73b3a5e97481b40ffc8b76f1f8de3abf474d589e76"), "file": String("<diretorio_temporario>\\carousel\\9aa0328f-1592-4e95-9c2a-723509f92d16.mp4")})
```

Verificação dos arquivos gravados:

```text
File: 0b4519d3-f196-4b56-9ffd-9118c4ee3297.mp4 | Size: 39880 bytes | SHA256: 59d00f39425b4a5b9af126c7fc403bdf925890848880efce0edc5e24799d4a01 | Magic: 000000206674797069736f6d
File: d8594f7f-28ca-4bee-a401-350385181b7f.mp4 | Size: 2526477 bytes | SHA256: 766306e24a0bfb85161c8331075cd751dfd6945c103131ed32b43a49db4c7aed | Magic: 000000206674797069736f6d
File: 9aa0328f-1592-4e95-9c2a-723509f92d16.mp4 | Size: 960036 bytes | SHA256: 55fec900fd37948ae3998159033729d3e5237cbce6f02819176e74688e08c760 | Magic: 000000206674797069736f6d
```

## 6. Posts não liberados pelo Instagram sem login

```powershell
.\target\debug\savor-cli.exe inspect https://www.instagram.com/tv/BkfuX9UB-eK/
.\target\debug\savor-cli.exe inspect https://www.instagram.com/marvelskies.fc/reel/CWqAgUZgCku/
```

Saída obtida (exit code `6`):

```text
Erro: Erro ao resolver URL: [EXTRACT_FAILED] (EXTRACT) O Instagram não liberou este post sem login (pode ser restrito, privado ou removido)
```

## 7. Cookies com `sessionid` vencido ou falso (`S0161`)

- **Data:** 2026-11-27
- **Endereço público usado:** `https://www.instagram.com/p/mf0PAYtPrg/`
- **Arquivo de cookies temporário (`<diretorio_temporario>\cookies_falso.txt`):**
  ```text
  .instagram.com	TRUE	/	TRUE	1893456000	sessionid	sessao_falsa_vencida_123
  ```

### 7.1 Download de post público com `sessionid` vencido (avisa, descarta `sessionid` e baixa sem login)

```powershell
.\target\debug\savor-cli.exe download https://www.instagram.com/p/mf0PAYtPrg/ --cookies <diretorio_temporario>\cookies_falso.txt -o <diretorio_temporario>\out
```

Saída obtida (exit code `0`):

```text
Aviso: os cookies do Instagram não valem mais (sessão vencida); baixado sem login. Exporte os cookies de novo.
bc37d40c-4587-4cf9-b13b-8b34f6035668: completed — Some(Object {"blake3": String("d3e7af4f0da1752053da6cf53a2d9e42e405aaa56e745a836aa55b87e2dce08d"), "file": String("<diretorio_temporario>\\out\\bc37d40c-4587-4cf9-b13b-8b34f6035668.jpg")})
```

Verificação do arquivo gravado (tamanho e SHA-256 idênticos à §1):

```text
File: bc37d40c-4587-4cf9-b13b-8b34f6035668.jpg | Size: 101028 bytes | SHA256: b220e95e0f243b1d6255175f673785a92270a66c2762c2ef76f0056ecede0b34
```

### 7.2 Conteúdo que exige login com `sessionid` vencido

```powershell
.\target\debug\savor-cli.exe download https://www.instagram.com/stories/instagram/ --cookies <diretorio_temporario>\cookies_falso.txt -o <diretorio_temporario>\out
```

Saída obtida (exit code `4`):

```text
Erro: [EXTRACT_AUTH_REQUIRED] (AUTH) os cookies do Instagram não valem mais (sessão vencida); exporte de novo
```

## Teste ao vivo reproduzível

```powershell
cargo test --workspace --locked -- --ignored instagram
```

Cobre em `crates/savor/tests/integration.rs`:
- `instagram_live_photo_download`: resolve e baixa `https://www.instagram.com/p/mf0PAYtPrg/`, validando `JobState::Completed` e cabeçalho JPEG (`ffd8ff`).
- `instagram_live_reel_download`: resolve e baixa `https://www.instagram.com/reel/DgLBIFYxY4O/` (merge DASH vídeo HD + áudio `m4a`), validando `JobState::Completed`, cabeçalho MP4 (`ftyp`), altura `>= 720` e faixa de áudio via `ffprobe`.
- `instagram_live_reel_cdumkliabpa_download`: resolve e baixa `https://www.instagram.com/reel/CDUMkliABpa/`, validando `JobState::Completed`, `ftyp`, altura `>= 720` e faixa de áudio via `ffprobe`.
- `instagram_live_reel_chunk8_jurw_hd_download`: resolve e baixa `https://www.instagram.com/reel/Chunk8-jurw/`, validando `JobState::Completed`, `ftyp` e altura `>= 720` via `ffprobe`.
- `instagram_live_carousel_download`: resolve e baixa os 3 itens de `https://www.instagram.com/p/BQ0eAlwhDrw/`, validando `JobState::Completed` e cabeçalho MP4 (`ftyp`) em cada item.
- `instagram_live_expired_sessionid_fallback_download`: cria arquivo Netscape temporário com `sessionid` falso (`sessao_falsa_vencida_123`), resolve e baixa `https://www.instagram.com/p/mf0PAYtPrg/`, validando o aviso de cookies vencidos em `extra_metadata`, ausência de vazamento do cookie, `JobState::Completed` e cabeçalho JPEG (`ffd8ff`).
