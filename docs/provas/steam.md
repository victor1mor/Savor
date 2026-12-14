# Prova de Download Real — Steam (`S0246`)

- **Data:** 2026-11-30
- **Quem fez:** Claude, em sessão aberta pela sessão de auditoria dos motores, por ordem do dono do
  projeto (SoundCloud, Steam e Kwai em paralelo).
- **Escopo:** a caixa inteira (integração, autenticação e health):
  - trailer da página da loja na maior qualidade, com o áudio de outra lista HLS juntado pelo
    `MergeVideoAudio`;
  - página com vários trailers (galeria);
  - cookies inventados, `--cookies` inexistente/malformado;
  - recusas: verificação de idade, app inexistente, oficina/comunidade, ao vivo, outras rotas.
- **Extrator:** `steam`, ligado em `crates/savor-core/src/execution.rs`, em `resolve_resource` e em
  `online_descriptors`.
- **Motor:** a junção de vídeo HLS + áudio HLS separados é a do commit
  `8c77871 feat(core): juntar video e audio HLS separados` (Vimeo). Nada mudou no motor nesta caixa.
- **ffmpeg/ffprobe:** 8.1 (`gyan.dev`).
- **Juiz:** o `yt-dlp 2026.11.23` estava previsto, mas rodar o `yt-dlp.exe` foi **bloqueado pelo
  controle de permissões** desta sessão. No lugar dele, a referência foi o próprio ffmpeg baixando
  direto as mesmas listas HLS (seção "Comparação"). O fluxo do yt-dlp foi estudado lendo o
  `yt_dlp/extractor/steam.py` da tag `2026.11.23` (licença Unlicense).

## Condições de rede (registro obrigatório)

1. **Sem conta, sem cookie, `User-Agent: Savor/1.0`.** Nenhum pedido se passa por navegador, nenhuma
   chave de API, nenhum cookie inventado de idade.
2. **Página da loja.** `store.steampowered.com/app/<id>/` abre sem cookie. O carrossel
   `<div class="gamehighlight_desktopcarousel" data-props="...">` traz `appName` e `trailers[]`.
   Medido em 16 jogos: todos os trailers têm `hlsManifest` e dois `dashManifests` (H.264 e AV1).
3. **Sem MP4/WebM direto.** A master HLS aponta vídeo fMP4 H.264 até `1920x1080` e uma lista de
   áudio AAC separada. As listas HLS usam os **mesmos pedaços** do DASH H.264
   (`dash_h264/chunk-stream*.m4s`). O DASH AV1 tem a mesma resolução e a mesma taxa declarada.
   A master declara `FRAME-RATE=30`, mas o vídeo do caso 1 é 60 fps (o arquivo é o mesmo do DASH).
4. **Verificação de idade.** Só jogo adulto pediu (`339800`): `/app/339800/` → 302
   `/agecheck/app/339800/` → 302 `/login/?redir=...`. Não há caminho público sem conta. O yt-dlp manda
   cookies de data de nascimento inventados; o Savor recusa com código `4`. Jogos de classificação
   alta comuns abriram sem verificação: Red Dead Redemption 2 (`1174180`), The Witcher 3
   (`292030`), Cyberpunk 2077 (`1091500`), GTA V (`271590`), Resident Evil 4 (`2050650`).
5. **App inexistente.** `/app/9999999999/` → 302 para `https://store.steampowered.com/`.
6. **Sessão inventada.** Com `steamLoginSecure` inventado, a loja responde 200 com a página anônima
   (`data-userinfo` com `"logged_in":false`).
7. **Comunidade/oficina.** O vídeo de um item, quando há, é do YouTube (`rgMovieFlashvars`
   `YOUTUBE_VIDEO_ID` ou `<iframe class="movieFrame modal">`). Item inexistente responde HTTP 500.
   Depois das primeiras medições, a comunidade passou a responder HTTP 429 (sem `Retry-After`) ao
   Savor. Com o `curl`, no mesmo minuto: pedido **com** `Accept-Encoding` (`identity` ou `gzip`) →
   429; **sem** o cabeçalho → 200 (3 de 3). O cliente HTTP do Savor (`savor-net`) sempre manda
   `Accept-Encoding: identity`. Uma primeira versão do extrator lia a página e devolvia o link do
   YouTube; passou numa tentativa e tomou 429 nas seguintes (inclusive no teste ao vivo). Mudar o
   `savor-net` é proibido nesta caixa e tirar o cabeçalho seria contornar a proteção, então a versão
   final recusa o item com código `2` **sem acessar a rede**.
8. **Ao vivo.** `steamcommunity.com/broadcast/watch/76561199073851486` estava no ar.
   `/broadcast/getbroadcastmpd/?steamid=<id>` devolve, sem conta, um `hls_url` com vídeo e áudio em
   listas HLS separadas (e um `viewertoken`). O motor não grava as duas listas ao vivo juntas:
   recusado com código `2`, sem acessar a rede.
9. **CDN e downloads simultâneos.** Em 30/11/2026, com o padrão da CLI (4 downloads ao mesmo
   tempo, 4 pedaços por download), o CDN `video.fastly.steamstatic.com` respondeu HTTP 503 em
   pedaços, e o baixador HLS não repetia pedaço. Medido 2 vezes (casos 2a e 2c). Com
   `--concurrency 1`, os 5 trailers do Terraria terminaram (caso 2b). Download de um trailer só nunca
   falhou (casos 1 e 3). **Corrigido em 03/12/2026 (S0246b, seção no fim):** o baixador HLS repete
   pedido com status transitório; a galeria baixa com o padrão.

## Resumo

| Caso | Endereço público | Resultado (`ffprobe`) | Duração | Tamanho (bytes) | SHA-256 |
|---|---|---|---|---|---|
| 1. Trailer único, maior qualidade | `https://store.steampowered.com/app/1817070/` | `1920x1080` `h264` High 60 fps 5.758 kbps + `aac` LC 48 kHz estéreo 195 kbps | 59,90 s | 44654318 | `8b1d81cf75c75dad897860557246a0f3623f8ebfaf6f6b2d0f86bd05a441a584` |
| 2a. Galeria, padrão (4 simultâneos), antes da S0246b | `https://store.steampowered.com/app/105600/` | 1 de 5 completo; 4 com HTTP 503 do CDN, código `6` (corrigido: ver S0246b) | — | — | — |
| 2b. Galeria, `--concurrency 1` | `https://store.steampowered.com/app/105600/` | 5 de 5 completos (tabela abaixo) | — | — | — |
| 2c. Outra galeria, padrão, antes da S0246b | `https://store.steampowered.com/app/1157390/` | 1 de 6 completo; 5 com HTTP 503 do CDN, código `6` (corrigido: ver S0246b) | — | — | — |
| 3. Cookies inventados | `https://store.steampowered.com/app/1817070/` | aviso + igual ao caso 1 | 59,90 s | 44654318 | `8b1d81cf75c75dad897860557246a0f3623f8ebfaf6f6b2d0f86bd05a441a584` |
| 4. Verificação de idade | `https://store.steampowered.com/app/339800/` | `AuthenticationRequired`, código `4` | — | — | — |
| 5. Verificação de idade com cookies inventados | `https://store.steampowered.com/app/339800/` | UMA nova tentativa sem cookies, depois código `4` | — | — | — |
| 6. App inexistente | `https://store.steampowered.com/app/9999999999/` | `ExtractionFailed` (não encontrado), código `6` | — | — | — |
| 7. Item da oficina | `https://steamcommunity.com/sharedfiles/filedetails/?id=2717708756` | `UnsupportedUrl`, código `2`, sem rede | — | — | — |
| 8. Ao vivo | `https://steamcommunity.com/broadcast/watch/76561199073851486` | `UnsupportedUrl`, código `2`, sem rede | — | — | — |
| 9. Pacote | `https://store.steampowered.com/sub/54029/` | `UnsupportedUrl`, código `2`, sem rede | — | — | — |
| 10. `--cookies` inexistente | `https://store.steampowered.com/app/1817070/` | `COOKIES_FILE_UNREADABLE`, código `4` | — | — | — |
| 11. `--cookies` malformado | `https://store.steampowered.com/app/1817070/` | `COOKIES_FILE_INVALID`, código `4`, sem o valor | — | — | — |

O arquivo 1 decodifica inteiro sem erro (`ffmpeg -v error -i <arquivo> -f null -` sem saída).

Caso 2b (Terraria, ordem da página; a ordem dos arquivos no disco é a do id do job):

| Trailer | `ffprobe` | Duração | Tamanho (bytes) | SHA-256 |
|---|---|---|---|---|
| 1 (`1114648825`) | `1920x1080` `h264` + `aac` | 81,77 s | 60323762 | `20c427613101d21602432c184a52e6f188ebd930f45994b9591ec54cc21e62a0` |
| 2 (`284912`) | `1920x1080` `h264` + `aac` | 88,19 s | 63213999 | `b0984262baef5e6727278df6ba108e772951ec799d9158625a7309c1be59d2d8` |
| 3 (`38483`) | `1920x1080` `h264` + `aac` | 183,84 s | 133800322 | `9fea72ac2bab2bfd62881aafb47a4006d1067d1cc6e798e56e66561b37d1c293` |
| 4 (`13929`) | `1920x1080` `h264` + `aac` | 116,93 s | 83765118 | `d14e211420d76a700515a4d2479dc2d2db79067fc7748314aad68ba60478fe18` |
| 5 (`6446`) | `940x528` `h264` + `aac` (máximo da origem: HLS, DASH H.264 e DASH AV1 param em 940x528) | 226,26 s | 74774629 | `941623206d0064ec6d820a8d77d203d60525b4426bea7d17422d58eb564e34fb` |

O trailer 1 saiu com o mesmo SHA-256 nos casos 2a e 2b.

## Comparação (referência: ffmpeg direto nas mesmas listas)

Referência do caso 1: o ffmpeg baixou a lista de vídeo `hls_264_0_video.m3u8` e a de áudio
`hls_264_4_audio.m3u8` do trailer `486856` (`-user_agent "Savor/1.0" -c copy`), fora do Savor.

| | Savor | Referência |
|---|---|---|
| Vídeo | `1920x1080` `h264` | `1920x1080` `h264` (43.144.649 bytes) |
| Áudio | `aac` estéreo | `aac` estéreo (1.469.255 bytes) |
| `streamhash` SHA-256 do vídeo | `10d56e5ca49f75ea4ba06cabe6decb358123e6bfc6da0dc8f08402ce983646b7` | igual |
| `streamhash` SHA-256 do áudio | `c9738f5a790425907cd6271175d9f36d94b6f0fe078a9fb9f45b3710ecb7fcba` | igual |

As trilhas são idênticas bit a bit (`ffmpeg -i <arquivo> -map 0 -c copy -f streamhash -hash sha256 -`).
O yt-dlp escolheria pela mesma página e pelas mesmas listas; sem rodá-lo, não afirmo qual variante
(DASH H.264, DASH AV1 ou HLS) ele escolheria.

## Comandos (Windows; a pasta de saída é temporária, fora do repositório)

```powershell
target\debug\savor-cli.exe inspect https://store.steampowered.com/app/1817070/
target\debug\savor-cli.exe formats https://store.steampowered.com/app/1817070/
target\debug\savor-cli.exe download https://store.steampowered.com/app/1817070/ -o <pasta temporária>\caso1
target\debug\savor-cli.exe download https://store.steampowered.com/app/105600/ -o <pasta temporária>\caso2a
target\debug\savor-cli.exe download https://store.steampowered.com/app/105600/ --concurrency 1 -o <pasta temporária>\caso2b
target\debug\savor-cli.exe download https://store.steampowered.com/app/1817070/ --cookies <pasta temporária>\cookies_inventados.txt -o <pasta temporária>\caso3
target\debug\savor-cli.exe download https://store.steampowered.com/app/1817070/ --cookies <pasta temporária>\cookies_inventados.txt --dry-run
target\debug\savor-cli.exe inspect <endereço das recusas>
```

`formats` (caso 1):

```text
ID: hls-1080p  | Ext: mp4  | Res: 1920x1080 | Bitrate: 5.80 Mbps  | VCodec: avc1.640029 | ACodec: -
ID: hls-720p   | Ext: mp4  | Res: 1280x720  | Bitrate: 2.60 Mbps  | VCodec: avc1.640029 | ACodec: -
ID: hls-480p   | Ext: mp4  | Res: 854x480   | Bitrate: 1.40 Mbps  | VCodec: avc1.640029 | ACodec: -
ID: hls-360p   | Ext: mp4  | Res: 640x360   | Bitrate: 1.00 Mbps  | VCodec: avc1.640029 | ACodec: -
ID: hls-audio-audio | Ext: m4a  | Res: N/A                         | VCodec: -           | ACodec: mp4a.40.2
Melhor Vídeo selecionado: ID hls-1080p
Melhor Áudio selecionado: ID hls-audio-audio
```

Saídas da CLI (o nome do arquivo é o id do job):

```text
1   exit 0  211dd60f-...: completed — {"blake3": "caaf9cf5550d3361e8fd2cd364cc48d0580d13893fb65bcb3b184f8a386a92fa", "file": "...\211dd60f-8fe7-40fc-bb14-98107f5ad4e6.mp4"}   (9 s)
2a  exit 6  1 completed; 4x failed — TRANSFER_FAILED: [HLS_SEGMENT_FETCH_FAILED] (NETWORK) Status HTTP 503 ao baixar fragmento HLS #22 na URL https://video.fastly.steamstatic.com/store_trailers/105600/284912/.../dash_h264/chunk-stream4-00022.m4s
2b  exit 0  5x completed (116 s)
2c  exit 6  1 completed; 5x failed — (mesmo HTTP 503 do CDN)
3   exit 0  Aviso: os cookies da Steam não foram aceitos (sessão vencida ou inválida); baixado sem login. Exporte os cookies de novo.
            f4e8655c-...: completed — {"blake3": "caaf9cf5550d3361e8fd2cd364cc48d0580d13893fb65bcb3b184f8a386a92fa", ...}
```

Recusas (stderr):

```text
4   exit 4  Erro: Erro ao resolver URL: [EXTRACT_AUTH_REQUIRED] (AUTH) este jogo da Steam tem verificação de idade, e a Steam só libera a página com uma conta conectada; o Savor não preenche data de nascimento inventada. Use --cookies com o cookies.txt de uma conta da Steam
5   exit 4  Erro: [EXTRACT_AUTH_REQUIRED] (AUTH) a Steam pediu login ou verificação de idade mesmo com os cookies (sessão vencida, ou a conta ainda não confirmou a idade neste jogo) e também sem login; exporte de novo o cookies.txt de uma conta da Steam
6   exit 6  Erro: Erro ao resolver URL: [EXTRACT_FAILED] (EXTRACT) App da Steam não encontrado (a loja mandou para outra página)
7   exit 2  Erro: Erro ao resolver URL: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Item da comunidade/oficina da Steam ainda não suportado. Quando tem vídeo, ele é do YouTube: abra a página e baixe o endereço do YouTube. Imagens, capturas de tela e arquivos não são baixados
8   exit 2  Erro: Erro ao resolver URL: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Transmissão ao vivo da Steam ainda não suportada: o vídeo e o áudio ao vivo vêm em listas separadas e o Savor ainda não junta os dois durante a gravação
9   exit 2  Erro: Erro ao resolver URL: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Página da Steam do tipo 'sub' ainda não suportada; use o endereço de um jogo na loja (store.steampowered.com/app/<id>)
10  exit 4  Erro: [COOKIES_FILE_UNREADABLE] (AUTH) Falha ao ler arquivo de cookies Netscape: O sistema não pode encontrar o arquivo especificado. (os error 2)
11  exit 4  Erro: [COOKIES_FILE_INVALID] (AUTH) Arquivo de cookies Netscape inválido: [AUTH_NETSCAPE_INVALID_LINE] (AUTH) Linha 1: formato Netscape inválido. Esperados 7 campos separados por TAB, encontrados 5
```

Primeira versão (lia a página da comunidade), antes da decisão do item 7 das condições de rede:

```text
exit 2  Erro: Erro ao resolver URL: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Este item da comunidade da Steam é um vídeo do YouTube; baixe o endereço original: https://www.youtube.com/watch?v=39Sp2mB1Ly8
exit 6  Erro: Erro ao resolver URL: [STEAM_RATE_LIMITED] (RATE_LIMIT) A Steam limitou os pedidos (HTTP 429). Tente de novo mais tarde
```

## Cookies (inventados; nenhuma conta real)

Arquivo usado nos casos 3 e 5 (valores inventados, fora do repositório):

```text
# Netscape HTTP Cookie File
store.steampowered.com	FALSE	/	TRUE	1893456000	steamLoginSecure	76561197960287930%7C%7Cinventado_steam_s0246_nao_vazar
store.steampowered.com	FALSE	/	TRUE	1893456000	sessionid	inventado_sessionid_s0246_nao_vazar
```

- Caso 3: a Steam ignorou a sessão (`logged_in:false`). O Savor avisou, não repetiu o pedido e baixou
  o mesmo arquivo do caso 1 (mesmo SHA-256).
- `--dry-run` com esses cookies: nenhuma ocorrência de `inventado` no plano impresso.
- Caso 5: com os cookies, a loja mandou para o login; o Savor tentou UMA vez sem cookies, foi de novo
  para o login e parou com código 4. A saída não tem o valor dos cookies.
- O teste ao vivo `steam_live_fake_cookies_download` confere que os valores não aparecem no recurso,
  no plano, no plano redigido nem no SQLite (`queue.db`, `-wal`, `-shm`).

## Testes

- Sem rede: `crates/savor-testkit/tests/steam_extractor_test.rs` (fixtures reais em
  `fixtures/extractors/steam/`), `crates/savor-cli/tests/cli_tests.rs` (4 testes da Steam) e o teste
  de `published_state` em `crates/savor-cli/src/commands/extractor.rs`.
- Ao vivo (`#[ignore]`): `cargo test --workspace --locked -- --ignored steam` roda os 5
  `steam_live_*` de `crates/savor/tests/integration.rs`.

## Não provado / limitações

- Login real (nenhuma conta usada). Jogo adulto só com conta.
- ~~Galeria com o padrão de 4 downloads simultâneos falha com HTTP 503 do CDN; use
  `--concurrency 1`.~~ Corrigido em 03/12/2026 (S0246b, seção no fim): o baixador HLS repete o
  pedaço; `--concurrency 1` não é mais preciso.
- Ao vivo, capturas de tela da loja e da comunidade, itens da oficina: não baixam (código 2). A
  comunidade responde 429 a clientes com `Accept-Encoding`, que o `savor-net` sempre manda.
- Comparação com o yt-dlp: não rodada (bloqueada); comparação feita com o ffmpeg direto.

## Juiz `yt-dlp 2026.11.23` (rodado na junção dos ramos, 30/11/2026)

Na sessão da Steam, o juiz não rodou: o controle de permissões bloqueou. Ele foi rodado depois, na
sessão que juntou os ramos, fora do Savor, sem cookies, com `--print` do formato escolhido:

| Endereço | Juiz | Savor (esta prova) |
|---|---|---|
| `https://store.steampowered.com/app/1817070/` | 1 trailer, `hls-5800+dash-4-1`, `1920x1080` `avc1.640029` + `mp4a.40.2` | 1 trailer `1920x1080` `h264` + `aac` |
| `https://store.steampowered.com/app/105600/` | 5 trailers: 4 em `1920x1080` + 1 em `940x528`, todos com `mp4a.40.2` | 5 trailers: 4 em `1920x1080` + 1 em `940x528` (§2b), todos com `aac` |

Mesma quantidade de trailers e mesma resolução máxima em cada um.

## S0246b — galeria com a concorrência padrão (HTTP 503 do CDN), 03/12/2026

- **Quem fez:** Claude, em subsessão aberta pela sessão mãe do Savor.
- **Causa:** o baixador HLS (`crates/savor-download/src/hls.rs`) pedia cada pedaço uma vez só; um
  HTTP 503 do CDN virava erro do pedaço e derrubava o trailer.
- **Correção (motor comum, vale para todo site que usa HLS):** `crates/savor-download/src/retry.rs`.
  Manifest, chave AES-128 e pedaço com status transitório (`408`, `425`, `429`, `500`, `502`, `503`,
  `504`) são repetidos até 5 vezes (6 tentativas), com espera de 0,5 s dobrando até 30 s e variação
  de ±25%. `Retry-After` é respeitado até 60 s; acima disso, erro claro na hora, sem esperar. O
  pedaço segura a vaga de simultaneidade enquanto espera (repetir não abre mais conexões). Se um
  pedaço falha de vez, os outros pedaços do mesmo download são cancelados (antes continuavam
  pedindo ao CDN depois de o job já ter falhado). Erro de rede sem status não é repetido por esta
  camada (como antes). `HlsDownloader::with_retry_policy(RetryPolicy::disabled())` volta ao
  comportamento antigo.
- **Testes sem rede** (`crates/savor-download/tests/hls_retry_test.rs`, 7 testes): 503 seguido de
  sucesso baixa o arquivo inteiro com o padrão de produção; 503 que nunca passa termina com
  `HLS_SEGMENT_FETCH_FAILED` "Status HTTP 503 … depois de 6 tentativas", com esperas de 0,5, 1, 2, 4
  e 8 s; `Retry-After: 7` e `Retry-After: 2` viram esperas de 7 s e 2 s; `Retry-After: 3600` desiste
  na hora ("esperar 3600 s … acima do limite de 60 s"), sem esperar; 404 não é repetido; 503 no
  manifest é repetido; a repetição pode ser desligada.
- **Portões:** `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D
  warnings`, `cargo test --workspace --locked` (1141 ok, 0 falhas, 112 ignorados).

### Prova ao vivo (CLI, sem conta, `Savor/1.0`, concorrência padrão, base `d63510b` + esta correção)

| Caso | Endereço | Resultado | Tempo |
|---|---|---|---|
| 1b. Trailer único | `https://store.steampowered.com/app/1817070/` | código `0`; `1920x1080` `h264` + `aac`, 59,90 s, 44654318 bytes, SHA-256 `8b1d81cf75c75dad897860557246a0f3623f8ebfaf6f6b2d0f86bd05a441a584` (**igual ao caso 1**) | 10 s |
| 2d. Galeria, padrão (4 simultâneos) | `https://store.steampowered.com/app/105600/` | código `0`; **5 de 5 completos**, os 5 com tamanho e SHA-256 **iguais aos do caso 2b** (tabela abaixo) | 35 s (o caso 2b, com `--concurrency 1`, levou 116 s) |
| 2e. Outra galeria, padrão | `https://store.steampowered.com/app/1157390/` | código `0`; **6 de 6 completos**, todos `1920x1080` `h264` + `aac` (antes: 1 de 6, caso 2c) | 133 s |

Caso 2d (ordem do caso 2b):

| Trailer | `ffprobe` | Duração | Tamanho (bytes) | SHA-256 (= caso 2b) |
|---|---|---|---|---|
| 1 (`1114648825`) | `1920x1080` `h264` + `aac` | 81,77 s | 60323762 | `20c427613101d21602432c184a52e6f188ebd930f45994b9591ec54cc21e62a0` |
| 2 (`284912`) | `1920x1080` `h264` + `aac` | 88,19 s | 63213999 | `b0984262baef5e6727278df6ba108e772951ec799d9158625a7309c1be59d2d8` |
| 3 (`38483`) | `1920x1080` `h264` + `aac` | 183,84 s | 133800322 | `9fea72ac2bab2bfd62881aafb47a4006d1067d1cc6e798e56e66561b37d1c293` |
| 4 (`13929`) | `1920x1080` `h264` + `aac` | 116,93 s | 83765118 | `d14e211420d76a700515a4d2479dc2d2db79067fc7748314aad68ba60478fe18` |
| 5 (`6446`) | `940x528` `h264` + `aac` | 226,26 s | 74774629 | `941623206d0064ec6d820a8d77d203d60525b4426bea7d17422d58eb564e34fb` |

Caso 2e (ordem do id do job):

| `ffprobe` | Duração | Tamanho (bytes) | SHA-256 |
|---|---|---|---|
| `1920x1080` `h264` + `aac` | 175,04 s | 127029994 | `69e004b0157029517b8063c3f03d870f9e92e2751cc10cf888df0ed1ecb4c193` |
| `1920x1080` `h264` + `aac` | 231,62 s | 169270609 | `109cde977b5bdd87a7306fd417831065480ab77574058a0374c0b88301c80de9` |
| `1920x1080` `h264` + `aac` | 164,12 s | 119499727 | `0eaf8564885c53c3e80f015e47ef1cd52172f63659e63713a2ac4ce5e7bd8f10` |
| `1920x1080` `h264` + `aac` | 221,33 s | 159015478 | `f84a22ced5d91cd0282ed0d84f9ba702e05f2574a1d968989389065ca4e587de` |
| `1920x1080` `h264` + `aac` | 60,01 s | 44342240 | `31f90381ea32a74c0c83c3220ef1108d7b322620e53bbdfb249c6f129d773040` |
| `1920x1080` `h264` + `aac` | 207,91 s | 150906352 | `9d9ba5dd451ffd2b6063184111f8b350d5fcb5152da9378f8e6ba85d36644c9b` |

Os 12 arquivos decodificam inteiros sem erro (`ffmpeg -v error -i <arquivo> -f null -` sem saída).

```powershell
target\debug\savor-cli.exe download https://store.steampowered.com/app/1817070/ -o <pasta temporária>\caso1b
target\debug\savor-cli.exe download https://store.steampowered.com/app/105600/ -o <pasta temporária>\caso2d
target\debug\savor-cli.exe download https://store.steampowered.com/app/1157390/ -o <pasta temporária>\caso2e
```

Cada comando rodou com `SAVOR_STORAGE_URL` apontando para um banco SQLite na pasta temporária, para
não misturar com a fila de outras sessões.

### O que NÃO foi provado ao vivo

- **Que a repetição disparou nestes downloads.** A CLI não liga log (`tracing`), então os avisos de
  repetição não aparecem. E, no mesmo dia, o CDN não reproduziu o 503: 64 pedidos de pedaço de 4
  trailers do Terraria, 16 ao mesmo tempo (a carga do padrão da CLI), com `curl -A "Savor/1.0"`,
  deram **64 × HTTP 200**, sem `Retry-After`. O caminho da repetição está provado pelos testes sem
  rede acima; ao vivo, está provado que a galeria baixa com o padrão hoje, com os mesmos bytes do
  caso 2b. O CDN não foi provocado com mais carga para forçar o 503.

## S0246b, parte 2 — DASH, download direto, erro de rede e configuração, 03/12/2026

Base da verificação desta etapa:
`58e46f4` (wip com a parte 1 já juntada).

### O que mudou

- **Regra comum** em `crates/savor-download/src/retry.rs`, agora usada pelos três baixadores
  (HLS, DASH e download direto). Detalhe em `12_REDE_PROXY_RETRY_RATE_LIMIT.md`, seção "Como está
  no código".
- **Erro de rede sem status também é repetido**, mas só o transitório: `HTTP_TRANSPORT` (conexão
  recusada ou caída, tempo esgotado, corpo interrompido) e `DNS_TIMEOUT`. Redirecionamento inseguro
  ou em excesso, corpo acima do limite, DNS sem endereço e bloqueio SSRF continuam falhando na hora.
- **DASH:** manifesto e pedaços com a mesma repetição. E passou a pedir até
  `fragment_concurrency` pedaços ao mesmo tempo, gravados na ordem do manifesto (antes ignorava a
  concorrência e baixava um por vez).
- **Download direto:** pedido repetido; queda no meio do corpo, ou corpo mais curto que o
  `Content-Length`, vira nova tentativa que pede só o resto com `Range` (sem `Range` aceito,
  recomeça do byte 0). No modo em blocos (`googlevideo.com`), a queda no meio de um bloco retoma do
  byte onde parou; e um `200` no lugar de `206` depois do primeiro bloco vira erro (antes gravaria o
  arquivo de novo no meio).
- **Configuração ligada ao código:** `download.retries` (padrão `8`, `0` desliga) vale para os três
  baixadores; `download.fragment_concurrency` (padrão `4`) para HLS e DASH. As duas existiam e não
  eram lidas por ninguém. Com isso o padrão de repetições do HLS passou de 5 (parte 1) para 8: o
  erro final agora diz "depois de 9 tentativas".

### Testes sem rede

- `crates/savor-download/tests/download_retry_test.rs` (13 testes): DASH com 503 e queda de conexão
  repetidos, arquivo inteiro e na ordem; DASH com 503 eterno para em "depois de 4 tentativas" com
  esperas 0,5, 1 e 2 s; `Retry-After` no DASH; DASH com concorrência 3 tem 3 pedidos em curso ao
  mesmo tempo e grava na ordem; DASH padrão continua 1 por vez; direto com 503 e depois 200; direto
  com `HTTP_TRANSPORT` e `DNS_TIMEOUT` antes da resposta; direto com queda no meio do corpo retoma
  com `Range: bytes=5-`; direto em blocos retoma no meio do bloco; direto com queda eterna para em
  "desistiu depois de 3 tentativas"; `INSECURE_REDIRECT` não é repetido; `Retry-After` de 4 s
  respeitado e de 7200 s recusado na hora; HLS com queda de conexão repetida.
- `crates/savor-core/src/execution.rs` (3 testes): `retries` e `fragment_concurrency` da
  configuração chegam aos três baixadores; padrão 8 e 4; `retries = 0` desliga.
- `crates/savor-cli/tests/cli_tests.rs`: `test_cli_download_retries_503_then_succeeds` (servidor
  local responde 503 e depois 200; a CLI baixa o arquivo).
- `crates/savor-download/src/retry.rs`: quais erros de rede são repetidos.
- Três testes antigos cujo servidor de teste responde uma vez só passaram a desligar a repetição
  (`retries = 0` ou `RetryPolicy::disabled()`), porque testam outra coisa:
  `test_cli_exit_code_6_network_and_rate_limit`, `failures_never_publish_output` e o caso 2 de
  `tiktok_download_integration_test`.

### Sabotagem (cada mutação aplicada sozinha, depois desfeita)

| Mutação | Resultado |
|---|---|
| Status transitório não repete | código 101; 5 testes falham |
| Erro de rede não repete | código 101; 6 testes falham |
| DASH com `buffered(1)` | código 101; `dash_fragment_concurrency_is_used_and_order_is_kept` falha |
| Queda no meio do corpo vira erro final | código 101; `direct_connection_drop_mid_body_resumes_with_range` falha |
| `download.retries` ignorado (8 fixo) | código 101; 2 testes da configuração falham |
| `Retry-After` ignorado | código 101; 2 testes falham |

### Portões

`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`,
`cargo test --workspace --locked` (**1197 ok, 0 falhas, 121 ignorados**). Os tempos dos binários de
teste mais lentos ficaram iguais aos da parte 1 (nenhum teste passou a esperar repetição à toa).

### Prova ao vivo

| Caso | Como | Resultado |
|---|---|---|
| DASH | `cargo test -p savor-download --locked --test dash_live_test -- --ignored` (baixador DASH com concorrência 4 e repetição padrão, fluxo público de referência `https://dash.akamaized.net/akamai/bbb_30fps/bbb_30fps.mpd`, até 180p) | ok; 36941445 bytes em 50,9 s; `h264` 320x180; SHA-256 `d5b2be2bccfff48011f3daccacab58b7c463e5d857831bc4748c51d15ceba44b`. Os primeiros **24886976 bytes são idênticos** (`cmp`) aos mesmos pedaços baixados um a um com `curl -A "Savor/1.0"` na ordem do manifesto (SHA-256 do trecho `0da234dcb992b396418ba5850c2d72d5a646fdd1a6213633fa946dc08f7ba56f` nos dois) |
| Download direto | `savor-cli download https://media.giphy.com/media/zIopIEcaYlfRm/giphy.gif` | código `0`; 970073 bytes; SHA-256 `e308ceaa4277877d8a354db5025c18ce9da13568971f6aafd68845aa3245005c` (**igual** ao do teste ao vivo `giphy_live_cdn_link_uses_direct_url`) |
| HLS (não regrediu) | `savor-cli download https://store.steampowered.com/app/1817070/` | código `0`; 44654318 bytes; SHA-256 `8b1d81cf…a441a584` (**igual** ao caso 1) |

### O que NÃO foi provado

- **Nenhum site provado chega ao baixador DASH pela CLI.** O plano prefere arquivo direto, depois
  HLS, e só por último DASH; o Facebook só entrega a URL do manifesto quando não tem os formatos
  DASH já separados, e o YouTube só em transmissão ao vivo (e com HLS junto, que ganha). Por isso a
  prova do DASH chamou o baixador direto, com um fluxo público de referência.
- **A referência do DASH ficou parcial:** o `curl` pedaço por pedaço foi interrompido em
  24886976 bytes (cerca de dois terços); a comparação é desse trecho.
- **Que a repetição disparou ao vivo:** como na parte 1, a CLI não tem log e nenhum servidor falhou
  durante as provas. A repetição e a retomada estão provadas pelos testes sem rede e pela sabotagem.
- O DASH junta vídeo e áudio no mesmo arquivo, um depois do outro (comportamento anterior, não
  mexido aqui).

## S0246b, parte 3 — DASH com vídeo e áudio juntos e erro de montagem do pedido, 03/12/2026


### O que mudou

- **DASH com vídeo e áudio:** cada faixa é baixada para o seu próprio arquivo (o segmento de
  inicialização e os pedaços dela, na ordem). Com as duas, o `ffmpeg` junta sem reencodar
  (`MergeVideoAudio`, a mesma operação que junta o vídeo e o áudio HLS do Steam), no contêiner do
  arquivo final (`.mpd` vira `.mp4`). Faixa única não passa pelo `ffmpeg`. Antes, os pedaços das
  duas faixas iam um depois do outro para o mesmo arquivo (o player via um vídeo e um áudio
  colados, não um vídeo com som). Sem `ffmpeg`/`ffprobe` no `PATH`, DASH com as duas faixas falha
  com `DASH_MERGE_UNAVAILABLE`; junção que falha dá `DASH_MERGE_FAILED`. Nos dois casos nada é
  publicado. Código: `crates/savor-download/src/dash.rs` (`finish_tracks`).
- **Erro de montagem do pedido:** quando o `reqwest` recusa montar o pedido (cabeçalho com
  caractere proibido, endereço que não vira URI), o `savor-net` devolve `HTTP_REQUEST_INVALID`,
  categoria de entrada, sem repetição. Antes saía como `HTTP_TRANSPORT` (`builder error`) e era
  repetido 8 vezes à toa. Código: `crates/savor-net/src/native_client.rs` (`network_error`).

### Testes sem rede

- `crates/savor-download/tests/dash_tracks_test.rs` (4 testes): vídeo e áudio vão cada um inteiro
  e só ele para o seu arquivo, e a junção recebe os dois com saída `.mp4`; junção que falha não
  publica nada; faixa única não chama a junção; **com o `ffmpeg` de verdade**, o próprio `ffmpeg`
  gera um DASH de 2 s com vídeo e áudio em faixas separadas, o Savor baixa por um cliente local e o
  `ffprobe` do arquivo final mostra 2 faixas, vídeo e áudio (sem `ffmpeg` no `PATH`, o teste avisa
  e não roda).
- `crates/savor-net/src/native_client.rs`: cabeçalho com quebra de linha vira
  `HTTP_REQUEST_INVALID`, categoria de entrada, não repetível, sem o endereço na mensagem.
- `crates/savor-download/tests/dash_live_test.rs` passou a exigir 2 faixas no `ffprobe`.

### Sabotagem (cada mutação aplicada sozinha, depois desfeita)

| Mutação | Resultado |
|---|---|
| DASH não junta (só uma faixa vai para o destino) | código 101; 3 testes falham, entre eles o do `ffmpeg` de verdade |
| Áudio gravado no arquivo do vídeo (volta a colar as faixas) | código 101; os mesmos 3 testes falham |
| Erro de montagem volta a sair como `HTTP_TRANSPORT` | código 101; `builder_error_is_not_a_retryable_network_error` falha |

O teste com o `ffmpeg` de verdade falhou nas duas primeiras: ele rodou, não foi pulado.

### Portões

`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`,
`cargo test --workspace --locked` (**1202 ok, 0 falhas, 121 ignorados**).

### Prova ao vivo

| Caso | Como | Resultado |
|---|---|---|
| DASH de referência | `cargo test -p savor-download --locked --test dash_live_test -- --ignored` (`https://dash.akamaized.net/akamai/bbb_30fps/bbb_30fps.mpd`, até 180p, concorrência 4) | ok em 9,9 s; 36839517 bytes; SHA-256 `6059a6a78a3f07e94e360ac71e7c6aaad268c82ce84b09e9537a8ee47e32243d`; `ffprobe`: **faixa 0 `h264` 320x180, faixa 1 `aac` 48 kHz estéreo**, duração 634,57 s (o filme inteiro) |

Na parte 2, o mesmo fluxo saía como um arquivo de 36941445 bytes com uma faixa só (`h264`); o
áudio estava colado depois do vídeo.

### O que NÃO foi provado

- **DASH pela CLI.** Continua sem site provado que chegue ao DASH. Pela leitura do código (não
  testado), há outro defeito no caminho: o baixador DASH já move o arquivo pronto para o destino,
  e a CLI, depois, procura o arquivo na pasta de staging (o HLS deixa lá; o DASH não). Registrado
  como Nova demanda, não mexido.
- **DASH sem `ffmpeg`:** o erro `DASH_MERGE_UNAVAILABLE` não tem teste (esta máquina tem `ffmpeg`
  no `PATH`).
