# Prova de Download Real — Vimeo (`S0188` e `S0189`)

- **Data:** 2026-11-30
- **Quem fez:** Claude, em sessão aberta pela sessão de auditoria dos motores, por ordem do dono do
  projeto (Pinterest, Twitch e Vimeo em paralelo).
- **Escopo:** download real pela CLI do Savor:
  - vídeo público na maior qualidade (1080p) com o áudio de outra lista HLS, juntado pelo
    `MergeVideoAudio`;
  - o mesmo vídeo pelo player embutido (`player.vimeo.com`);
  - vídeo não listado com código;
  - recusas: DRM, senha, inexistente, restrição do dono, verificação de conexão, canal.

  Cookies, matriz de erros, canary, `health.json` e o estado `stable` pertencem à `S0189`.
- **Extrator:** `vimeo`, ligado em `crates/savor-core/src/execution.rs`, em `resolve_resource` e em
  `online_descriptors`.
- **Motor:** a junção de vídeo HLS + áudio HLS separados entrou no commit
  `8c77871 feat(core): juntar video e audio HLS separados` (aprovado pelo dono do projeto).
- **Juiz:** `yt-dlp 2026.11.23` (`yt-dlp.exe`), usado só para comparar, fora do Savor.
- **ffmpeg/ffprobe:** 8.1 (`gyan.dev`).

## Condições de rede (registro obrigatório)

1. **Sem cookie, sem conta, `User-Agent: Savor/1.0`.** Nenhum pedido se passa por navegador.
2. **`vimeo.com/<id>` não é usado.** Com o Savor, o `curl` e o Python, a página devolve um desafio do
   Cloudflare ("confirm that you're a human"). O próprio juiz falha nela sem login ("The web client
   only works when logged-in"). O Savor vai direto a `player.vimeo.com/video/<id>`.
3. **Verificação de conexão.** Alguns vídeos devolvem 401 "We couldn't verify the security of your
   connection" para clientes que não se parecem com um navegador (impressão TLS). O juiz passa
   porque se passa pelo Chrome (`curl_cffi`, alvo `chrome-152`). O Savor recusa com código `5` e não
   tenta de novo. Os vídeos públicos dos Staff Picks medidos (20 de 20) abriram sem essa barreira.
4. **Sem MP4 progressivo.** `request.files.progressive` veio vazio em todos os vídeos medidos. O
   vídeo e o áudio vêm em listas HLS fMP4 separadas (`EXT-X-MAP`, `EXT-X-MEDIA:TYPE=AUDIO`).
5. **DRM.** O vídeo oficial do Vimeo (`76979871`) vem cifrado com FairPlay
   (`#EXT-X-KEY:METHOD=SAMPLE-AES,URI="skd://drm"`). O juiz também recusa: "This format is DRM
   protected". O Savor recusa com código `5`, sem contorno.

## Resumo

| Caso | Endereço público | Resultado (`ffprobe`) | Duração | Tamanho (bytes) | SHA-256 |
|---|---|---|---|---|---|
| 1. Vídeo público, maior qualidade | `https://vimeo.com/1236237071` | `1920x1080` `h264` High 24 fps 5.292 kbps + `aac` LC 48 kHz estéreo 189 kbps | 90,35 s | 61955699 | `04909ca56196a24a5393917dcf9b94bca3a7163b49bd4e4cb1b00bb1f3400e6f` |
| 2. Player embutido | `https://player.vimeo.com/video/1236237071` | igual ao caso 1 | 90,35 s | 61955699 | `04909ca56196a24a5393917dcf9b94bca3a7163b49bd4e4cb1b00bb1f3400e6f` |
| 3. Não listado com código | `https://vimeo.com/392479337/a52724358e` | `1920x1080` `h264` High 24 fps, sem áudio (o original não tem trilha de áudio) | 33,21 s | 17756066 | `d0c4c879be410df302b90c3f084b5edd746617cbca3ccaa234ce4cba72a6c462` |
| 4. DRM | `https://vimeo.com/76979871` | `DrmProtected`, código `5` | — | — | — |
| 5. Senha | `https://vimeo.com/68375962` | `AuthenticationRequired`, código `4` | — | — | — |
| 6. Inexistente | `https://vimeo.com/1` | `ExtractionFailed` (404), código `6` | — | — | — |
| 7. Só toca no site do dono | `https://vimeo.com/581039021/9603038895` | `UnsupportedUrl`, código `2` | — | — | — |
| 8. Verificação de conexão | `https://vimeo.com/859028877` | `VIMEO_CONNECTION_CHECK`, código `5` | — | — | — |
| 9. Não listado sem o código | `https://vimeo.com/392479337` | `VIMEO_CONNECTION_CHECK`, código `5` | — | — | — |
| 10. Canal | `https://vimeo.com/channels/staffpicks` | `UnsupportedUrl`, código `2`, sem rede | — | — | — |

O arquivo 1 decodifica inteiro sem erro (`ffmpeg -v error -i <arquivo> -f null -` sem saída).

## Comparação com o juiz (`yt-dlp 2026.11.23`)

Caso 1, `yt-dlp -o "%(id)s.%(ext)s" https://player.vimeo.com/video/1236237071`: o juiz escolhe
`hls-fastly_skyfire-5484` + `hls-fastly_skyfire-audio-high-English` e junta num MP4.

| | Savor | Juiz |
|---|---|---|
| Tamanho | 61955699 | 61955699 |
| Vídeo | `1920x1080` `h264` | `1920x1080` `h264` |
| Áudio | `aac` estéreo | `aac` estéreo |
| `streamhash` SHA-256 do vídeo | `5410e92e8b0ddeb712c94da6fcd61aa4f99495357d7406216d1ae6d978768777` | igual |
| `streamhash` SHA-256 do áudio | `4379a651caba24b5275be2651c3b2506a686e9ff1738864c179cc8f6beedecfa` | igual |

As trilhas são idênticas bit a bit (`ffmpeg -i <arquivo> -map 0 -c copy -f streamhash -hash sha256 -`).
O SHA-256 do arquivo inteiro difere (juiz: `9c7bc65e...`) só pelos metadados do contêiner.

## Comandos (Windows; a pasta de saída é temporária, fora do repositório)

```powershell
target\debug\savor-cli.exe inspect https://vimeo.com/1236237071
target\debug\savor-cli.exe formats https://vimeo.com/1236237071
target\debug\savor-cli.exe download <url> -o <pasta temporária>\<caso>
```

`formats` (caso 1):

```text
ID: hls-1080p  | Ext: mp4  | Res: 1920x1080 | Bitrate: 5.48 Mbps  | VCodec: avc1.64002A | ACodec: -
ID: hls-720p   | Ext: mp4  | Res: 1280x720  | Bitrate: 2.90 Mbps  | VCodec: avc1.640020 | ACodec: -
ID: hls-360p   | Ext: mp4  | Res: 640x360   | Bitrate: 906 kbps   | VCodec: avc1.64001E | ACodec: -
ID: hls-240p   | Ext: mp4  | Res: 426x240   | Bitrate: 510 kbps   | VCodec: avc1.640015 | ACodec: -
ID: hls-audio-high | Ext: m4a  | Res: N/A                         | VCodec: -           | ACodec: mp4a.40.2
Melhor Vídeo selecionado: ID hls-1080p
Melhor Áudio selecionado: ID hls-audio-high
```

Saídas da CLI (exit code `0`; o nome do arquivo é o id do job):

```text
1  101126b3-...: completed — {"blake3": "2964f630a3ac7d36856cd81ae79b8b206355e323263c24f3daa2e91ebfc6afab", "file": "...\101126b3-eb7b-4d79-9a61-a7ca7380b7c6.mp4"}
2  04cf9baa-...: completed — {"blake3": "2964f630a3ac7d36856cd81ae79b8b206355e323263c24f3daa2e91ebfc6afab", ...}
3  2119c550-...: completed — {"blake3": "734e380130e76a21b5c2c9b2fca48d09e713b7c907e2e39987bfd7039...", ...}
```

Tempo do caso 1: 18,5 s.

Recusas (stderr):

```text
4  exit 5  Erro: [EXTRACT_DRM_PROTECTED] (DRM) Vídeo do Vimeo protegido por DRM (lista HLS cifrada com SAMPLE-AES/FairPlay); o Savor não contorna DRM
5  exit 4  Erro: [EXTRACT_AUTH_REQUIRED] (AUTH) Este vídeo do Vimeo é protegido por senha; o Savor ainda não envia senha de vídeo
6  exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) Vídeo do Vimeo não encontrado (HTTP 404)
7  exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Este vídeo do Vimeo só toca no site que o incorpora (restrição do dono); ainda não suportado
8  exit 5  Erro: [VIMEO_CONNECTION_CHECK] (EXTRACT) O Vimeo recusou a conexão (verificação de segurança que exige um navegador); o Savor não se passa por navegador. Se o vídeo for não listado, use o link completo com o código depois do número
9  exit 5  (mesma mensagem do caso 8)
10 exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Canal do Vimeo ainda não suportado; use o endereço de um vídeo
```

## Limitações conhecidas

- **Defeito do motor, não corrigido nesta sessão:** o caminho HLS "master" do `savor-download`
  (`download_master_playlist_with_format`) baixa o vídeo e depois o áudio no MESMO arquivo, com
  `truncate`: o arquivo final sai só com o áudio. Por isso o extrator entrega as listas de MÍDIA
  (vídeo e áudio separados) e o `savor-core` junta. Nenhum extrator ligado usa a master hoje.
- Vídeo que exige um cliente parecido com navegador (verificação de conexão) não baixa.
- Senha de vídeo, vídeo que só toca no site do dono, canal, showcase, grupo, perfil, evento ao vivo
  e On Demand não são suportados.
- Legendas (`text_tracks`) não são baixadas.
- O fluxo depende do `playerConfig` da página do player; o Vimeo pode mudá-lo sem aviso.

## Testes ao vivo

```powershell
cargo test --workspace --locked -- --ignored vimeo
```

`vimeo_live_public_1080_with_audio_download`, `vimeo_live_player_embed_resolve`,
`vimeo_live_unlisted_download`, `vimeo_live_drm_refused`, `vimeo_live_password_refused`.

## §S0189 — Cookies, erros tipados e estado `stable`

- **Data:** 2026-11-30.
- **Escopo:** cookies Netscape escopados só na página do player, aviso de cookie não aceito, nova
  tentativa única sem cookies, matriz de erros, canary, `health.json`, `HEALTH.md` e CLI.
- **Login real não foi provado:** nenhuma conta do Vimeo foi usada; só cookies inventados.

### Comportamento do Vimeo com cookies inventados

Arquivo Netscape temporário (fora do repositório, `<pasta temporária>\cookies_inventados.txt`):

```text
# Netscape HTTP Cookie File
.vimeo.com	TRUE	/	TRUE	1893456000	vimeo	inventado_vimeo_session_s0189_nao_vazar
.vimeo.com	TRUE	/	TRUE	1893456000	vuid	inventado_vuid_s0189_nao_vazar
```

Medido com `curl` e com o Savor: o player responde `200` com a página completa e
`"user":{"logged_in":0,...}`. O Vimeo **ignora** a sessão inventada (não redireciona para o login,
não recusa). O Savor detecta isso (sessão `vimeo` enviada e `logged_in` diferente de 1) e marca o
aviso, sem pedir a página de novo.

```powershell
target\debug\savor-cli.exe download https://vimeo.com/1236237071 --cookies <cookies_inventados.txt> --dry-run --json
target\debug\savor-cli.exe download https://vimeo.com/1236237071 --cookies <cookies_inventados.txt> -o <pasta temporária>\4_cookies_inventados
```

| Conferência | Resultado |
|---|---|
| Aviso na CLI | `Aviso: os cookies do Vimeo não foram aceitos (sessão vencida ou inválida); baixado sem login. Exporte os cookies de novo.` |
| `--dry-run --json` | plano `hls-1080p` + `hls-audio-high` + `merge_video_audio`; `http_headers: null` nos dois; o texto `inventado` não aparece (0 ocorrências) |
| Download | exit `0`, 61955699 bytes, SHA-256 `04909ca56196a24a5393917dcf9b94bca3a7163b49bd4e4cb1b00bb1f3400e6f` (igual ao sem cookies) |
| Recurso, plano, plano redigido, SQLite (`-wal`/`-shm`) | sem os valores inventados (`vimeo_live_fake_cookies_download`) |

### Matriz de erros (testes sem rede, `crates/savor-testkit/tests/vimeo_extractor_test.rs`)

| Situação | Erro | Código CLI | Pedidos à página |
|---|---|---|---|
| 404 real | `ExtractionFailed` (404) | `6` | 1 (também com cookies) |
| 429 + `Retry-After: 30` | `VIMEO_RATE_LIMITED`, "30 segundos" | `6` | 1 |
| 429 + `Retry-After` estranho | mensagem sem o texto | `6` | 1 |
| 500, 503 | `VIMEO_SERVER_ERROR` | `6` | 1 |
| 400, 403 sem texto | `ExtractionFailed` | `6` | 1 |
| 200 sem `playerConfig` | `ExtractionFailed` | `6` | 1 |
| CDN recusa a master | `VIMEO_CDN_ERROR` | `6` | 1 |
| 401 verificação de conexão (real) | `VIMEO_CONNECTION_CHECK` | `5` | 1 (também com cookies) |
| 403 restrição do dono (real) | `UnsupportedUrl` | `2` | 1 |
| senha `view == 4` (real) | `AuthenticationRequired` | `4` | 1, sem CDN |
| DRM (real, FairPlay) | `DrmProtected` | `5` | 1 |
| rotas de coleção | `UnsupportedUrl` | `2` | 0 |
| sessão ignorada (`logged_in: 0`) | abre com aviso | `0` | 1 |
| 403 com cookies, depois 200 sem | abre com aviso | `0` | 2 (o 2º sem cookie) |
| ida para `/log_in` com cookies | abre com aviso | `0` | 2 |
| 401 com cookies e 401 sem | `AuthenticationRequired` (cookies), sem o valor | `4` | 2 |

CLI (`crates/savor-cli/tests/cli_tests.rs`): `--cookies` inexistente → código `4`; malformado →
código `4` sem o segredo no stderr; `extractor health --json` e `extractor show vimeo` com
`"state":"stable"` e `canary_url` `https://vimeo.com/1236237071`.

### Testes ao vivo (S0188 + S0189)

```powershell
cargo test --workspace --locked -- --ignored vimeo
```

6 testes: os 5 da S0188 e `vimeo_live_fake_cookies_download` (não listado com cookies inventados:
aviso, download completo e nenhum segredo no recurso, plano ou SQLite).
