# Prova de Download Real — TikTok (`S0164`)

- **Data:** 2026-11-27
- **Escopo:** download anônimo (sem login) de vídeo público na maior qualidade disponível sem marca d'água (`bitrateInfo[]` / `playAddr`, evitando `downloadAddr`), post em modo foto público (`MediaKind::Gallery` com imagens originais + trilha de música) e seguimento de redirecionamento de links curtos (`vm.tiktok.com` / `vt.tiktok.com`). Perfis, sons/músicas isolados, hashtags, coleções e lives recusam com erro tipado (`ExtractError::UnsupportedUrl` — "ainda não suportado"). Cookies do usuário, `health` e estado `stable` pertencem à `S0165`.
- **Extrator:** `tiktok` (resolução real via `ctx.http` na página SSR `https://www.tiktok.com/@<usuario>/video/<id>` extraindo `<script id="__UNIVERSAL_DATA_FOR_REHYDRATION__">` -> `__DEFAULT_SCOPE__["webapp.video-detail"].itemInfo.itemStruct`, com `MediaFormat.http_headers` enviando `Referer`, `User-Agent` e `Cookie` da página restrito ao host do formato).

## Resumo das provas

| Caso | Conta pública | Endereço público usado | Resolução / Faixas (`ffprobe`) | Tamanho (bytes) | SHA-256 |
|---|---|---|---|---|---|
| Vídeo comum | `@tiktok` | `https://www.tiktok.com/@tiktok/video/7106594312292453675` | `1080x1920` (`hevc` 1031 kbps + áudio `aac` 64 kbps) | `3360445` | `5d58665e5f1e9f82fe33e82591f0ebe719b9589858e8ef0a9caf3a00833112b2` |
| Modo foto (slide 1/2) | `@addisonre` | `https://www.tiktok.com/@addisonre/photo/7338943586698054958` | Imagem JPEG (`2160x2880`, `mjpeg`) | `1130045` | `2ccc4a4021c03c4cc1184c92fdc7330a9eb56bd2c2b529d4271909c34834ee03` |
| Modo foto (slide 2/2) | `@addisonre` | `https://www.tiktok.com/@addisonre/photo/7338943586698054958` | Imagem JPEG (`2160x2880`, `mjpeg`) | `1483589` | `aaa1ba011edf64a2232f2a1de41d18361519a4cd5b213664fbfd5c39d771ccc0` |
| Modo foto (música) | `@addisonre` | `https://www.tiktok.com/@addisonre/photo/7338943586698054958` | Áudio MP3 (`mp3`, `128000` bps) | `352829` | `dcb0f10f725277b7c1b101b4dbc5c8cde4f848949cabd1c4e9a22cbf299c5ef1` |

## 1. Vídeo público oficial (`@tiktok` — `7106594312292453675`)

- **Data:** 2026-11-27
- **Endereço público usado:** `https://www.tiktok.com/@tiktok/video/7106594312292453675`

### 1.1 Inspeção via CLI

```powershell
.\target\debug\savor-cli.exe inspect https://www.tiktok.com/@tiktok/video/7106594312292453675
```

Saída obtida (exit code `0`):

```text
Inspeção da URL
  Título: how many frogs did you find? 🐸 check out tiktok’s #Minecraft community today! @Gorillo
  URL Original: https://www.tiktok.com/@tiktok/video/7106594312292453675
  Extrator: tiktok
  Formatos Encontrados: 8
```

### 1.2 Download real via CLI e `ffprobe`

```powershell
.\target\debug\savor-cli.exe download https://www.tiktok.com/@tiktok/video/7106594312292453675 -o <diretorio_temporario>\video
```

Saída obtida (exit code `0`):

```text
6132b430-8f87-408e-9f8c-e0d4eeadf3f7: completed — Some(Object {"blake3": String("0c3158d5e59732260bb63345dd4d3ceffc80b491f4f7d575286827a18ddee4ce"), "file": String("<diretorio_temporario>\\video\\6132b430-8f87-408e-9f8c-e0d4eeadf3f7.mp4")})
```

Verificação do arquivo gravado (`Size`, `SHA-256` e `ffprobe`):

```text
FILE: 6132b430-8f87-408e-9f8c-e0d4eeadf3f7.mp4 | SIZE: 3360445 bytes | SHA256: 5d58665e5f1e9f82fe33e82591f0ebe719b9589858e8ef0a9caf3a00833112b2
```

```text
codec_name=hevc
codec_type=video
width=1080
height=1920
bit_rate=1030665
codec_name=aac
codec_type=audio
bit_rate=64007
```

### 1.3 Comparação de qualidade com `yt-dlp -F`

Comando executado no mesmo vídeo:

```powershell
python -m yt_dlp -F https://www.tiktok.com/@tiktok/video/7106594312292453675
```

Saída obtida (exit code `1`):

```text
[TikTok] Extracting URL: https://www.tiktok.com/@tiktok/video/7106594312292453675
[TikTok] 7106594312292453675: Downloading webpage
WARNING: [TikTok] The extractor is attempting impersonation, but no impersonate target is available. If you encounter errors, then see  https://github.com/yt-dlp/yt-dlp#impersonation  for information on installing the required dependencies
ERROR: [TikTok] 7106594312292453675: Unexpected response from webpage request; please report this issue on  https://github.com/yt-dlp/yt-dlp/issues?q= , filling out the appropriate issue template. Confirm you are on the latest version using  yt-dlp -U
```

Como o `yt-dlp` instalado nesta máquina (`2026.05.16.233954`) não possui alvo `impersonate` disponível, comparamos diretamente contra todas as variantes publicadas pelo TikTok no `itemStruct.video.bitrateInfo[]` / `playAddr` / `downloadAddr` do próprio vídeo:

| Variante (`GearName` / origem) | Resolução | Codec | Bitrate | Tamanho (`DataSize`) | Marca d'água |
|---|---|---|---|---|---|
| **`adapt_lowest_1080_1` (escolhida pelo Savor)** | **`1080x1920`** | **`h265_hvc1` (`hevc`)** | **`1094429`** | **`3360445`** | **Não** |
| `adapt_lower_720_1` | `720x1280` | `h265_hvc1` (`hevc`) | `640712` | `1967308` | Não |
| `normal_540_0` / `playAddr` | `576x1024` | `h264` | `1071120` | `3288875` | Não |
| `adapt_540_1` | `576x1024` | `h265_hvc1` (`hevc`) | `555965` | `1707091` | Não |
| `lower_540_0` | `576x1024` | `h264` | `547575` | `1681331` | Não |
| `lowest_540_0` | `576x1024` | `h264` | `377700` | `1159730` | Não |
| `downloadAddr` | `576x1024` | `h264` | — | — | Sim |

**Conclusão:** sim, o arquivo baixado pelo Savor (`1080x1920`, `3360445` bytes, `hevc` + `aac`) é a **maior qualidade disponível sem marca d'água**.

## 2. Modo foto público (`@addisonre` — `7338943586698054958`, 2 fotos + música)

- **Data:** 2026-11-27
- **Endereço público usado:** `https://www.tiktok.com/@addisonre/photo/7338943586698054958`
- **Observação:** a página `/photo/<id>` não embute `webapp.video-detail`; o extrator consulta `/@<usuario>/video/<id>` e obtém `imagePost.images[]` e `music.playUrl`.

### 2.1 Inspeção via CLI

```powershell
.\target\debug\savor-cli.exe inspect https://www.tiktok.com/@addisonre/photo/7338943586698054958
```

Saída obtida (exit code `0`):

```text
Inspeção da URL
  Título: TikTok 7338943586698054958
  URL Original: https://www.tiktok.com/@addisonre/photo/7338943586698054958
  Extrator: tiktok
  Formatos Encontrados: 1
  Itens no Carrossel: 2
```

### 2.2 Download real via CLI e `ffprobe`

```powershell
.\target\debug\savor-cli.exe download https://www.tiktok.com/@addisonre/photo/7338943586698054958 -o <diretorio_temporario>\photo
```

Saída obtida (exit code `0`, 2 imagens + 1 faixa de áudio `completed`):

```text
e2ae4cc8-a809-404f-9f20-6bfe72499740: completed — Some(Object {"blake3": String("01464d5446a35d4bc375b750dbf5d565799e9425228c0cf9672a76fb50123086"), "file": String("<diretorio_temporario>\\photo\\e2ae4cc8-a809-404f-9f20-6bfe72499740.jpg")})
62d44ef4-5e50-4e55-a9fa-589ba0eab486: completed — Some(Object {"blake3": String("56175fba0d4a019050550b5a147fb5bb187c1fb9586fa5fcab13aa4477e7b91e"), "file": String("<diretorio_temporario>\\photo\\62d44ef4-5e50-4e55-a9fa-589ba0eab486.jpg")})
b91efe5d-40bc-4618-9c1d-40321a7644e5: completed — Some(Object {"blake3": String("86fc9521ee09a412258a8fb47c0e6ecd6afb136d972e93dfe887560f15925ab7"), "file": String("<diretorio_temporario>\\photo\\b91efe5d-40bc-4618-9c1d-40321a7644e5.mp3")})
```

Verificação dos arquivos gravados (`Size`, `SHA-256` e `ffprobe`):

```text
FILE: e2ae4cc8-a809-404f-9f20-6bfe72499740.jpg | SIZE: 1130045 bytes | SHA256: 2ccc4a4021c03c4cc1184c92fdc7330a9eb56bd2c2b529d4271909c34834ee03
codec_name=mjpeg
codec_type=video
width=2160
height=2880
bit_rate=N/A

FILE: 62d44ef4-5e50-4e55-a9fa-589ba0eab486.jpg | SIZE: 1483589 bytes | SHA256: aaa1ba011edf64a2232f2a1de41d18361519a4cd5b213664fbfd5c39d771ccc0
codec_name=mjpeg
codec_type=video
width=2160
height=2880
bit_rate=N/A

FILE: b91efe5d-40bc-4618-9c1d-40321a7644e5.mp3 | SIZE: 352829 bytes | SHA256: dcb0f10f725277b7c1b101b4dbc5c8cde4f848949cabd1c4e9a22cbf299c5ef1
codec_name=mp3
codec_type=audio
bit_rate=128000
```

## 3. Rotas ainda não suportadas na `S0164`

```powershell
.\target\debug\savor-cli.exe inspect https://www.tiktok.com/@tiktok
```

Saída obtida (exit code `2`):

```text
Erro: Erro ao resolver URL: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Extração de perfil do TikTok ainda não suportado na S0164
```

## 4. Redação de `Cookie` no `--dry-run`

```powershell
.\target\debug\savor-cli.exe download https://www.tiktok.com/@tiktok/video/7106594312292453675 --dry-run --json
```

Verificado: o campo `http_headers.Cookie` sai integralmente mascarado como `"[REDIGIDO]"` e nenhum valor de cookie (`tt_chain_token=...`) aparece na saída.

## 5. Cookies Netscape com sessão falsa/vencida e health `stable` (`S0165`)

- **Data:** 2026-11-27
- **Premissa:** nenhuma conta real do TikTok foi usada; arquivo Netscape gerado em `<diretorio_temporario>\cookies.txt` contendo `.tiktok.com` + `sessionid` inventado (`sessao_falsa_vencida_s0165`).
- **Comportamento observado ao vivo no TikTok:** diferente do Instagram (que entrava em laço 302), o TikTok **ignora silenciosamente** o cookie de sessão falso em conteúdo público: retorna HTTP `200`, `statusCode: 0`, `webapp.app-context.user: null`, `itemStruct` completo e `Set-Cookie` anônimos (`ttwid`, `tt_csrf_token`, `tt_chain_token`, `msToken`), sem redirecionar para `/login`. Por isso, o Savor conclui o download normalmente e **não inventa aviso** de sessão vencida nesse cenário (reservando o aviso e o retry anônimo para rejeições reais por `/login` ou `REDIRECT_LIMIT`, validados offline).

### 5.1 Plano (`--dry-run --json`) e redação com `--cookies`

```powershell
.\target\debug\savor-cli.exe download https://www.tiktok.com/@tiktok/video/7106594312292453675 --cookies <diretorio_temporario>\cookies.txt --dry-run --json
```

Verificado (exit code `0`):
- O `sessionid` do usuário (`sessao_falsa_vencida_s0165`) **não** aparece em `MediaFormat.http_headers` nem no `DownloadPlan` serializado.
- `http_headers` do formato selecionado contém apenas `Referer`, `User-Agent` e o `Cookie` da página mascarado como `"[REDIGIDO]"`.

### 5.2 Download real via CLI com `--cookies`

```powershell
.\target\debug\savor-cli.exe download https://www.tiktok.com/@tiktok/video/7106594312292453675 --cookies <diretorio_temporario>\cookies.txt -o <diretorio_temporario>\out
```

Saída obtida (exit code `0`):

```text
44f2c60c-829a-4d1f-9f68-aa5aab29d3e3: completed — Some(Object {"blake3": String("0c3158d5e59732260bb63345dd4d3ceffc80b491f4f7d575286827a18ddee4ce"), "file": String("<diretorio_temporario>\\out\\44f2c60c-829a-4d1f-9f68-aa5aab29d3e3.mp4")})
```

Comparação do arquivo gravado com a §1:

```text
FILE: 44f2c60c-829a-4d1f-9f68-aa5aab29d3e3.mp4 | SIZE: 3360445 bytes | SHA256: 5d58665e5f1e9f82fe33e82591f0ebe719b9589858e8ef0a9caf3a00833112b2
```

**SHA-256 idêntico** ao da §1 (`5d58665e5f1e9f82fe33e82591f0ebe719b9589858e8ef0a9caf3a00833112b2`).

### 5.3 Health publicado na CLI

```powershell
.\target\debug\savor-cli.exe extractor health --json
```

Verificado (exit code `0`): `tiktok` publicado com `"state": "stable"`, `"verified_at": "2026-11-27"` e `"canary_command": "cargo test --workspace --locked -- --ignored tiktok"`.

## Teste ao vivo reproduzível

```powershell
cargo test --workspace --locked -- --ignored tiktok
```

Cobre em `crates/savor/tests/integration.rs`:
- `tiktok_live_video_download`: resolve e baixa `https://www.tiktok.com/@tiktok/video/7106594312292453675`, validando `JobState::Completed`, cabeçalho MP4 (`ftyp`), seleção sem marca d'água, altura `>= 1080` e faixa de áudio via `ffprobe`.
- `tiktok_live_photo_mode_download`: resolve e baixa `https://www.tiktok.com/@addisonre/photo/7338943586698054958`, validando `MediaKind::Gallery`, as imagens (`ffd8ff` / `RIFF...WEBP`) e a trilha de áudio via `ffprobe`.
- `tiktok_live_fake_sessionid_cookies_download`: cria arquivo Netscape temporário com `sessionid` inventado, valida ausência absoluta do cookie do usuário em `MediaFormat.http_headers` / `DownloadPlan` e conclui o download (`1080p` + áudio via `ffprobe`) sem inventar aviso quando o TikTok ignora a sessão falsa.
