# Prova de Download Real — Dropbox público (`S0465`)

- **Data:** 2026-12-01 (downloads às 15:35 UTC)
- **Quem fez:** Claude, numa sessão paralela aberta pela sessão principal, por ordem do dono do
  projeto (sessões paralelas Giphy / Tumblr / Dropbox).
- **Escopo:** download real pela CLI do Savor do arquivo original de links públicos de arquivo do
  Dropbox (vídeo, áudio, imagem), formatos de link (`/scl/fi/`, `/s/` antigo, sem nome, `st`),
  erros reais (apagado, vencido, inválido, senha, login), recusas (pasta, link temporário, arquivo
  que não é mídia), cookies inventados, `--cookies` inexistente/malformado.
- **Extrator:** `dropbox_publico`, ligado em `crates/savor-core/src/execution.rs`, em
  `resolve_resource` e em `online_descriptors`.
- **Juiz:** `yt-dlp 2026.11.23` (`yt_dlp/extractor/dropbox.py`, Unlicense, lido para estudo).
  O executável rodou fora do Savor (`-f original`) e baixou os três arquivos: **os SHA-256 são
  iguais aos do Savor**.

## Decisão: sem API, sem chave, sem conta

O yt-dlp abre a página do link e, quando o download anônimo está liberado, usa o próprio link com
`dl=1` como formato "original" (e lista também o HLS de prévia do Dropbox). O Savor faz o mesmo,
só com o que o Dropbox entrega a qualquer visitante, com `User-Agent: Savor/1.0`:

| Passo | Pedido | O que vem |
|---|---|---|
| 1. Página do link | `https://www.dropbox.com/scl/fi/<id>/<nome>?rlkey=<chave>[&st=<x>]&dl=0` (com cookies, se houver) | `og:title` (nome do arquivo) e `og:url` (o link) |
| 2. Conferência | o mesmo link com `dl=1`, `Range: bytes=0-0`, **sem cookies** | `302` para `uc<hex>.dl.dropboxusercontent.com/cd/0/get/<token>/file`; `206` com `Content-Range: bytes 0-0/<tamanho>` |
| 3. Download | o motor baixa o link `dl=1` (segue o `302`) | o arquivo original |

O formato guarda o link `dl=1`, não o endereço do CDN: o token do CDN é temporário, e o link
`dl=1` gera um novo a cada download. Nada de API, chave, Client-ID, User-Agent de navegador,
desafio anti-robô ou conta: não houve o que perguntar ao dono.

## Condições de rede (registro obrigatório)

1. **A partir do Brasil, sem login, sem cookie, `User-Agent: Savor/1.0`.** Todas as páginas
   abriram com HTTP 200. Nenhum bloqueio de país ou de robô encontrado.
2. **Erros vêm com HTTP 200** e sem `og:title`/`og:url`; o `<title>` diz o motivo, em inglês
   (o Savor não manda `Accept-Language`): `File Deleted`, `Link Expired`, `Invalid Link`, `Error`
   (link antigo removido). Com `Accept-Language: pt-BR` o título vem traduzido
   (`Arquivo excluído`); aí o Savor dá o erro genérico, ainda código 6.
3. **Link sem `rlkey`:** HTTP 200 com `<title>Log in to Dropbox</title>`.
4. **Link com senha:** `302` para `/sm/password?cont=...` (`Password Required`).
5. **Link antigo `/s/<id>/<nome>`:** `302` para o `/scl/fi/` com `rlkey`. **`/sh/`** (pasta
   antiga): `302` para `/scl/fo/`.
6. **`dl.dropbox.com/...`:** `302` para `dl.dropboxusercontent.com/...`, que entrega o arquivo
   (`206 video/mp4` com `Range`) e responde **404** quando o link não existe.
7. **Cookies inventados** (`t`, `jar`, `lid`, `blid`): a página volta igual (mesmo `og:title`).
   O Dropbox não recusa nem aceita de forma visível.
8. **Sem DRM** em nada medido. Link suspenso por tráfego não foi encontrado para medir (a ajuda
   oficial do Dropbox fala em "Error 429 / Link temporarily disabled").

Os links usados já estavam na internet: o vídeo é o de teste do próprio yt-dlp; os outros foram
achados em repositórios públicos do GitHub (busca de código). Nenhum arquivo foi enviado ao
Dropbox e nenhuma conta foi usada.

## Resumo

| Caso | Endereço público | Resultado (`ffprobe`) | Tamanho (bytes) | SHA-256 | Exit |
|---|---|---|---|---|---|
| 1. Vídeo | `https://www.dropbox.com/scl/fi/cttkzvl75vuqwn2o5ctx0/youtube-dl-test-video-BaW_jenozKc.mp4?rlkey=zae0yts5dh5e6hh4jduo25w7v&dl=0` | `h264` `1280x720` + `aac` 44,1 kHz, 9,85 s | 1601434 | `3032fddf3508d3dd54309b4c17545adf9645e2c0a7f7f2c9d64a4e066f5244b4` | 0 |
| 2. Link antigo `/s/` | `https://www.dropbox.com/s/nelirfsxnmcfbfh/youtube-dl%20test%20video%20%27%C3%A4%22BaW_jenozKc.mp4?dl=0` | o mesmo do caso 1 | 1601434 | `3032fddf…5244b4` (igual) | 0 |
| 3. Áudio | `https://www.dropbox.com/scl/fi/pq2ocwtkt950yxvgzbkxv/introduction.mp3?rlkey=6naw9lptsojpecigsmka33je2&dl=0` | `mp3` 64 kbps 44,1 kHz, 113,0 s (capa PNG embutida) | 1012612 | `358a979419c8aca055d7221e5ef3b958003e8347d395c626ac9a1460e7683135` | 0 |
| 4. Imagem (link com `st`) | `https://www.dropbox.com/scl/fi/fiv13iwlppctow3ocjppy/settings_GoProLabs.JPG?rlkey=76fbpjrr68iau1sbsm6czf334&st=4fuixxwq&dl=0` | JPEG `1200x164` | 48061 | `dad2a47c44da87ece2c28d9b2c571eb48f2f4da28fcd6246aea4404bd68e7d96` | 0 |
| 5. Apagado | `https://www.dropbox.com/scl/fi/t5wihrpqm7rntkbjic2z3/video_02.mp4?rlkey=phxn6l4bojpmlr3hjeqi87np4&dl=0` | "o dono apagou o arquivo" | — | — | 6 |
| 6. Vencido | `https://www.dropbox.com/s/nzbjbn9dzeu3yp7/Dom%C3%ADnguez%20Delm%C3%A1s%20et%20al_Dendro%20and%20Palaeography%20coffins.mp4?dl=0` | "o link venceu" | — | — | 6 |
| 7. Inválido | `https://www.dropbox.com/scl/fi/zzzzzzzzzzzzzzzzzzzzz/naoexiste.mp4?rlkey=zzzzzzzzzzzzzzzzzzzzzzzzz&dl=0` | "link inválido" | — | — | 6 |
| 8. Com senha | `https://www.dropbox.com/scl/fi/sdqpval8kwoj4w9m4w8wj/Lecture-1.mp4?rlkey=1qal1e8r7j7qpu16hyiyun69y&dl=0` | "protegido por senha; o Savor não envia senhas" | — | — | 4 |
| 9. Sem `rlkey` (login) | `https://www.dropbox.com/scl/fi/cttkzvl75vuqwn2o5ctx0/youtube-dl-test-video-BaW_jenozKc.mp4?dl=0` | "o Dropbox pediu login" | — | — | 4 |
| 10. Pasta `/scl/fo/` | `https://www.dropbox.com/scl/fo/zjfqse5txqfd7twa8iewj/AOfZzSYWUSKle2HD7XF7kzQ/A-BEAT%20C.mp4?rlkey=6tg3jkp4tv6a5vt58a6dag0mm&dl=0` | recusado, sem rede | — | — | 2 |
| 11. Pasta `/sh/` | `https://www.dropbox.com/sh/2mgpiuq7kv8nqdf/AABy-fW4dkydT4GmWi2mdOUDa?dl=0&preview=Drone+Shot.mp4` | recusado, sem rede | — | — | 2 |
| 12. Arquivo que não é mídia | `https://www.dropbox.com/scl/fi/fcjwlalz1zq19a05tdw0f/elenapan-dotfiles-fonts.zip?rlkey=uljkjoyi5qipi6hc9ju9ibk4o&st=zwqrvroc&dl=0` | recusado depois da página (`.zip`) | — | — | 2 |
| 13. Link temporário do CDN | `https://uc27b85db5caebee34ffe08b3d39.dl.dropboxusercontent.com/cd/0/get/TOKEN_VENCIDO/file?dl=1` | recusado, sem rede | — | — | 2 |
| 14. `dl.dropbox.com` (pelo `direct_url`) | `https://dl.dropbox.com/scl/fi/cttkzvl75vuqwn2o5ctx0/youtube-dl-test-video-BaW_jenozKc.mp4?rlkey=zae0yts5dh5e6hh4jduo25w7v` | o mesmo do caso 1 | 1601434 | `3032fddf…5244b4` (igual) | 0 |
| 15. `dl.dropboxusercontent.com` (pelo `direct_url`) | `https://dl.dropboxusercontent.com/s/nelirfsxnmcfbfh/youtube-dl%20test%20video%20%27%C3%A4%22BaW_jenozKc.mp4` | o mesmo do caso 1 | 1601434 | `3032fddf…5244b4` (igual) | 0 |
| 16. Cookies inventados | caso 1 + `--cookies` | o mesmo do caso 1, sem aviso | 1601434 | `3032fddf…5244b4` (igual) | 0 |
| 17. Cookies inventados, `--dry-run --json` | caso 1 + `--cookies` | plano sem nenhum valor de cookie (`grep -c INVENTADO` = 0) | — | — | 0 |
| 18. `--cookies` inexistente | caso 1 | `COOKIES_FILE_UNREADABLE` | — | — | 4 |
| 19. `--cookies` malformado | caso 1 | `COOKIES_FILE_INVALID`, sem o valor na saída | — | — | 4 |

### Comparação com o juiz (`yt-dlp 2026.11.23 -f original`)

| Arquivo | Bytes (juiz) | SHA-256 (juiz) | Igual ao Savor |
|---|---|---|---|
| `nelirfsxnmcfbfh.mp4` | 1601434 | `3032fddf3508d3dd54309b4c17545adf9645e2c0a7f7f2c9d64a4e066f5244b4` | sim (casos 1, 2, 14, 15, 16) |
| `pq2ocwtkt950yxvgzbkxv.mp3` | 1012612 | `358a979419c8aca055d7221e5ef3b958003e8347d395c626ac9a1460e7683135` | sim (caso 3) |
| `fiv13iwlppctow3ocjppy.jpg` | 48061 | `dad2a47c44da87ece2c28d9b2c571eb48f2f4da28fcd6246aea4404bd68e7d96` | sim (caso 4) |

`ffprobe` (arquivos do juiz, iguais byte a byte aos do Savor):

```text
nelirfsxnmcfbfh.mp4        h264 1280x720 1106 kbps | aac 44100 Hz 2 canais 192 kbps | mp4 9,845 s
pq2ocwtkt950yxvgzbkxv.mp3  mp3 44100 Hz 2 canais 64 kbps | png 1400x1400 (capa) | 113,006 s
fiv13iwlppctow3ocjppy.jpg  mjpeg 1200x164
```

## Comandos (Windows, Git Bash; mesma linha no PowerShell)

```powershell
target\debug\savor-cli.exe download <url> -o <pasta temporária>\<caso>
target\debug\savor-cli.exe download <url do caso 1> --cookies <pasta>\cookies_inventados.txt -o <pasta>\c16
target\debug\savor-cli.exe download <url do caso 1> --cookies <pasta>\cookies_inventados.txt --dry-run --json -o <pasta>\c17
```

Juiz (fora do Savor, nunca chamado por ele):

```powershell
yt-dlp.exe --no-config -f original -o "<pasta>\%(id)s.%(ext)s" <url>
```

Saídas da CLI (o nome do arquivo é o id do job):

```text
1  cd5e6b5f-...: completed — {"blake3": "42a41fc12dfe6e4e9b7388c9e7fc1788580fdede37a1168d782d0ab5e3093b70", "file": "...\cd5e6b5f-65f7-4b3d-bf51-5e16169c3c77.mp4"}
2  e406f84f-...: completed — {"blake3": "42a41fc12dfe6e4e9b7388c9e7fc1788580fdede37a1168d782d0ab5e3093b70", "file": "...\e406f84f-4c4b-47d2-88c2-ae1420bf4bd9.mp4"}
3  b9b8de97-...: completed — {"blake3": "ce5346265603138b8d84f0b4a59bc3a5bc22d49cd1269ba489d736e654296e22", "file": "...\b9b8de97-8d6c-4bde-958e-9ddb01e26f90.mp3"}
4  f0eedc0b-...: completed — {"blake3": "323b0cc35c28d2bb7aa7e5ffe9c0e5e609fb723875f960f9c8cf0129d6d6560c", "file": "...\f0eedc0b-6552-4359-9f92-31164c274c3b.jpg"}
14 74cbae5b-...: completed — {"blake3": "42a41fc12dfe6e4e9b7388c9e7fc1788580fdede37a1168d782d0ab5e3093b70", "file": "...\74cbae5b-6ad6-46a6-b928-0e61d8f0bbcb.mp4"}
15 90aa8e86-...: completed — {"blake3": "42a41fc12dfe6e4e9b7388c9e7fc1788580fdede37a1168d782d0ab5e3093b70", "file": "...\90aa8e86-af9b-4473-b9f9-543db2841b49.mp4"}
16 323fd26d-...: completed — {"blake3": "42a41fc12dfe6e4e9b7388c9e7fc1788580fdede37a1168d782d0ab5e3093b70", "file": "...\323fd26d-3b74-4072-90d7-977b01f05e0e.mp4"}
```

Recusas e erros (stderr):

```text
5  exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) Arquivo do Dropbox não encontrado: o dono apagou o arquivo
6  exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) Arquivo do Dropbox não encontrado: o link venceu
7  exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) Arquivo do Dropbox não encontrado: link inválido (endereço ou rlkey errado)
8  exit 4  Erro: [EXTRACT_AUTH_REQUIRED] (AUTH) Este link do Dropbox é protegido por senha; o Savor não envia senhas. Peça ao dono um link sem senha
9  exit 4  Erro: [EXTRACT_AUTH_REQUIRED] (AUTH) O Dropbox pediu login para abrir este link (link restrito a pessoas ou equipes, ou incompleto: links /scl/fi/ precisam do rlkey). Use --cookies com um arquivo Netscape de uma conta com acesso
10 exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Pasta compartilhada do Dropbox ainda não suportada; use o link de um arquivo
11 exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Pasta compartilhada do Dropbox ainda não suportada; use o link de um arquivo
12 exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Arquivo do Dropbox ainda não suportado: "elenapan-dotfiles-fonts.zip" não é vídeo, áudio nem imagem
13 exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Link temporário do servidor de arquivos do Dropbox ainda não suportado (ele vence em poucas horas); use o link de compartilhamento www.dropbox.com/scl/fi/...
18 exit 4  Erro: [COOKIES_FILE_UNREADABLE] (AUTH) Falha ao ler arquivo de cookies Netscape: O sistema não pode encontrar o arquivo especificado. (os error 2)
19 exit 4  Erro: [COOKIES_FILE_INVALID] (AUTH) Arquivo de cookies Netscape inválido: [AUTH_NETSCAPE_INVALID_LINE] (AUTH) Linha 1: formato Netscape inválido. Esperados 7 campos separados por TAB, encontrados 5
```

Caso 17: o plano tem o formato `original`, `url` = o link com `dl=1`, `byte_count` 1601434,
`http_headers: null`, e nenhum valor de cookie (`grep -c INVENTADO` = 0).

## Link de compartilhamento com extensão: mudança no `resolve_resource`

**Antes** (medido pela CLI em 01/12/2026, 15:18 UTC): o link normal do Dropbox termina com o nome
do arquivo (`/scl/fi/<id>/video.mp4?rlkey=...&dl=0`). O `resolve_resource` o mandava para o
`direct_url`, que recebia a página HTML do visualizador e falhava:

```text
exit 6  d3c42e5c-...: failed — TRANSFER_FAILED: [NOT_DIRECT_MEDIA] (UNSUPPORTED) URL returned a page or manifest instead of direct media
```

**Mudança** (commit separado `d752ff0 fix(core)`, só em `execution.rs`, aprovada pela sessão de
integração): só os hosts exatos `dropbox.com` e `www.dropbox.com` deixam de ir para o
`direct_url` (`is_dropbox_share_url`, ao lado do `is_imgur_cdn_url`). `dl.dropbox.com` e
`dl.dropboxusercontent.com` entregam o arquivo de verdade e continuam no `direct_url` (casos 14 e
15). Teste `dropbox_share_links_go_to_the_dropbox_extractor_not_direct_url` em `execution.rs`.

**Depois:** casos 1 a 12 e 16 acima.

## Testes

- Sem rede: `crates/savor-testkit/tests/dropbox_publico_extractor_test.rs` (26 testes), com as
  fixtures reais enxutas em `fixtures/extractors/dropbox_publico/` (9 páginas: título e metatags
  `og:*`/`twitter:*`, sem scripts). As fixtures inventadas antigas (`*.json`) foram apagadas.
- Ao vivo (`#[ignore]`): `cargo test --workspace --locked -- --ignored dropbox` — 5 testes em
  `crates/savor/tests/integration.rs` (`dropbox_live_*`), incluindo cookies inventados com
  conferência de vazamento no recurso, plano, plano redigido e SQLite.
- CLI: `crates/savor-cli/tests/cli_tests.rs` (`extractor list/health/show`, rotas recusadas
  código 2, `--cookies` inexistente/malformado código 4 sem vazar).

## Não provado / limitações

- Login com conta real (nenhuma conta usada); cookies só inventados.
- Link suspenso por excesso de tráfego (HTTP 429) e DRM (`.m4p`, `.aa`, `.aax`): só casos
  sintéticos.
- Pasta compartilhada: recusada (código 2), não baixada.
- Os metadados trazem só o nome e o tamanho (sem resolução, duração ou codec).
- Prova feita a partir do Brasil.
