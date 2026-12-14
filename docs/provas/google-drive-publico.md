# Prova de Download Real — Google Drive público (`S0462`)

- **Data:** 2026-12-02 (downloads entre 15:20 e 15:24 UTC)
- **Quem fez:** Claude, numa sessão paralela aberta pela sessão principal, por ordem do dono do
  projeto (sessões paralelas Google Drive / Telegram).
- **Escopo:** download real pela CLI do Savor do arquivo original de links públicos de arquivo do
  Google Drive (vídeo grande com página de aviso de vírus, áudio, imagem), formas de link
  (`/file/d/`, `open?id=`, `uc?id=`, `docs.google.com/uc`, `drive.usercontent.google.com`), erros
  reais (apagado, privado), recusas (PDF, pasta, Docs), cookies inventados, `--cookies`
  inexistente/malformado.
- **Extrator:** `google_drive_publico`, ligado em `crates/savor-core/src/execution.rs`, em
  `resolve_resource` e em `online_descriptors`. Nenhuma outra mudança no `execution.rs`: nenhum
  link do Google Drive tem extensão no caminho, então nenhum ia para o `direct_url`.
- **Juiz:** `yt-dlp 2026.11.23` (`yt_dlp/extractor/googledrive.py`, Unlicense, lido para estudo).
  O executável rodou fora do Savor (`-f source`) e baixou o vídeo e o áudio: **os SHA-256 são
  iguais aos do Savor**. Na imagem o juiz falha (`HTTP Error 400` na API que ele chama); a imagem
  foi comparada com um download direto feito com o `curl`.

## Decisão: sem API, sem chave, sem conta

O yt-dlp chama uma API do Google (`content-workspacevideo-pa.googleapis.com/v1/drive/media/<id>/
playback`) com uma **chave fixa do app web** para listar as versões convertidas do vídeo, e pega o
arquivo original ("source") em `drive.usercontent.google.com/download`, passando pelo formulário da
página de aviso de vírus. O Savor entrega só o **original**, e para isso não precisa da API nem da
chave: lê só o que o Google Drive mostra a qualquer visitante, com `User-Agent: Savor/1.0`.

| Passo | Pedido | O que vem |
|---|---|---|
| 1. Página do arquivo | `https://drive.google.com/file/d/<id>/view` (com cookies, se houver) | HTTP 200 com `itemJson: [...]`: nome (posição 1), tipo MIME (11), link de download (18), tamanho (25) |
| 2. Conferência | o link de download **da página** (`drive.usercontent.google.com/uc?id=<id>&export=download`), `Range: bytes=0-0`, **sem cookies** | `303` para `/download?id=<id>&export=download`; `206` com `Content-Range: bytes 0-0/<tamanho>` e `Content-Disposition: attachment` |
| 2b. Arquivo grande | o mesmo pedido | HTTP 200 com a página "Google Drive - Virus scan warning" e o formulário `download-form` (GET, campos `id`, `export`, `confirm=t`, `uuid`); o Savor monta o endereço SÓ com esses campos e confere de novo com 1 byte: `206` |
| 3. Download | o motor baixa o endereço conferido | o arquivo original |

Nada de API, chave, User-Agent de navegador, desafio anti-robô ou conta: não houve o que
perguntar ao dono. O endereço com `confirm=t&uuid=...` vem da página, não é inventado. Medido: o
mesmo endereço confirmado serve de novo minutos depois (o `uuid` não é conferido pelo Google).

## Condições de rede (registro obrigatório)

1. **A partir do Brasil, sem login, sem cookie, `User-Agent: Savor/1.0`.** Páginas de arquivo
   público abriram com HTTP 200. Nenhum bloqueio de país ou de robô encontrado.
2. **Arquivo apagado ou que nunca existiu:** HTTP 404 na página (título "Página não encontrada",
   em português, pelo país) e 404 no download. O Google não diz qual dos dois.
3. **Arquivo privado** (achado num README público do GitHub): HTTP 401 na página ("Você precisa
   fazer login para acessar este conteúdo") e, no download, `302` para
   `accounts.google.com/ServiceLogin`. Com cookies inventados: 401 também.
4. **`open?id=`:** `307` para `/file/d/<id>/view`. **`uc?id=`** e **`docs.google.com/uc?id=`:**
   `303` para `drive.usercontent.google.com/download`.
5. **Cookies inventados** (`SID`, `HSID`, `SSID`, `__Secure-1PSID`): a página de arquivo público
   volta igual. O Google não recusa nem aceita de forma visível.
6. **Cota excedida** ("too many users have viewed or downloaded this file recently") e desafio
   anti-robô (`www.google.com/sorry/`) não apareceram; ficaram só com casos sintéticos.
7. **Sem DRM** em nada medido.
8. Dos arquivos de teste do yt-dlp, três respondem 404 hoje (`1IP0o8dHcQrIHGgVyp0Ofvx2cGfLzyO1x`,
   `1RAGWRgzn85TXCaCk4gxnwF6TGUaZatzE`, `1Prvv9-mtDDfN_gkJgtt1OFvIULK8c3Ev`).

Os arquivos usados já estavam na internet: o vídeo é o de teste do próprio yt-dlp; o áudio é o
exemplo da documentação da AssemblyAI; a imagem e o PDF são os exemplos do pacote `googledrive`
do R (tidyverse). Nenhum arquivo foi enviado ao Google Drive e nenhuma conta foi usada.

## Resumo

| Caso | Endereço público | Resultado (`ffprobe`) | Tamanho (bytes) | SHA-256 | Exit |
|---|---|---|---|---|---|
| 1. Áudio | `https://drive.google.com/file/d/1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S/view` | `mp3` 128 kbps 48 kHz 2 canais, 147,07 s | 2353876 | `37d851f5525c4b54b3c565f46fa47105f5c9533deed15eb7e6874f31b340659b` | 0 |
| 2. Vídeo grande (aviso de vírus) | `https://drive.google.com/file/d/0ByeS4oOUV-49Zzh4R1J6R09zazQ/edit?pli=1` | `h264` `1920x1078` + `aac` 44,1 kHz, 45,07 s | 185972864 | `d1202dc520e129b0d8ed0dd2094db95bf32be1019e6bb93f6fd2e1fb43ea2fa2` | 0 |
| 3. Imagem (`open?id=`) | `https://drive.google.com/open?id=1J4v-iyydf1Cad3GjDkGRrynauV9JFOyW` | JPEG `100x76` | 15985 | `7749a641da19f8752a1b5a07586afd1ae03af874c990aa57ef066eab6e844f82` | 0 |
| 4. `uc?id=` | `https://drive.google.com/uc?id=1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S&export=download` | o mesmo do caso 1 | 2353876 | `37d851f5…40659b` (igual) | 0 |
| 5. `docs.google.com/uc` | `https://docs.google.com/uc?export=download&id=1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S` | o mesmo do caso 1 | 2353876 | `37d851f5…40659b` (igual) | 0 |
| 6. Servidor de arquivos | `https://drive.usercontent.google.com/download?id=1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S&export=download` | o mesmo do caso 1 | 2353876 | `37d851f5…40659b` (igual) | 0 |
| 7. Apagado | `https://drive.google.com/uc?id=1IP0o8dHcQrIHGgVyp0Ofvx2cGfLzyO1x` | "não encontrado" (404) | — | — | 6 |
| 8. Privado | `https://drive.google.com/file/d/12Q4Vd-eN2-rNCBofm0dYQdozMhqTJg34/view` | "pediu login" (401) | — | — | 4 |
| 9. PDF | `https://drive.google.com/file/d/13OQcAo8hkh0Ja5Wxlmi4a8aNvPK7pDkO/view` | recusado depois da página (`application/pdf`) | — | — | 2 |
| 10. Pasta | `https://drive.google.com/drive/folders/1dQ4sx0-__Nvg65rxTSgQrl7VyW_FZ9QI` | recusado, sem rede | — | — | 2 |
| 11. Google Docs | `https://docs.google.com/document/d/1Lf5JQZ6s1uWmxH9rxbBVxeEwQRBf3rVWS9wVePtS7Hs/edit` | recusado, sem rede | — | — | 2 |
| 12. Cookies inventados | caso 1 + `--cookies` | o mesmo do caso 1, sem aviso | 2353876 | `37d851f5…40659b` (igual) | 0 |
| 13. Cookies inventados, `--dry-run --json` | caso 1 + `--cookies` | plano sem nenhum valor de cookie (`grep -c INVENTADO` = 0) | — | — | 0 |
| 14. `--cookies` inexistente | caso 1 | `COOKIES_FILE_UNREADABLE` | — | — | 4 |
| 15. `--cookies` malformado | caso 1 | `COOKIES_FILE_INVALID`, sem o valor na saída (`grep -c` = 0) | — | — | 4 |
| 16. `inspect` | `https://drive.google.com/file/d/0ByeS4oOUV-49Zzh4R1J6R09zazQ/view` | título "Big Buck Bunny", extrator `google_drive_publico`, 1 formato | — | — | 0 |

### Comparação com o juiz (`yt-dlp 2026.11.23 -f source`) e com o download direto

| Arquivo | Bytes | SHA-256 | Igual ao Savor |
|---|---|---|---|
| `1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S.mp3` (juiz) | 2353876 | `37d851f5525c4b54b3c565f46fa47105f5c9533deed15eb7e6874f31b340659b` | sim (casos 1, 4, 5, 6, 12) |
| `0ByeS4oOUV-49Zzh4R1J6R09zazQ.mp4` (juiz) | 185972864 | `d1202dc520e129b0d8ed0dd2094db95bf32be1019e6bb93f6fd2e1fb43ea2fa2` | sim (caso 2) |
| `r_logo.jpg` (`curl -L` no link de download; o juiz falha com HTTP 400) | 15985 | `7749a641da19f8752a1b5a07586afd1ae03af874c990aa57ef066eab6e844f82` | sim (caso 3) |

`ffprobe` (arquivos do Savor, iguais byte a byte aos de referência):

```text
caso 2  h264 1920x1078 32,7 Mbps | aac 44100 Hz 2 canais 315 kbps | mp4 45,070 s
caso 1  mp3 48000 Hz 2 canais 128 kbps | 147,072 s
caso 3  mjpeg 100x76
```

## Comandos (Windows, Git Bash; mesma linha no PowerShell)

```powershell
target\debug\savor-cli.exe download <url> -o <pasta temporária>\<caso>
target\debug\savor-cli.exe download <url do caso 1> --cookies <pasta>\cookies_inventados.txt -o <pasta>\c12
target\debug\savor-cli.exe download <url do caso 1> --cookies <pasta>\cookies_inventados.txt --dry-run --json -o <pasta>\c13
target\debug\savor-cli.exe inspect <url do caso 16>
```

Juiz (fora do Savor, nunca chamado por ele) e referência da imagem:

```powershell
yt-dlp.exe --no-config -f source -o "<pasta>\%(id)s.%(ext)s" <url>
curl.exe -sS -L -o r_logo_curl.jpg "https://drive.usercontent.google.com/download?id=1J4v-iyydf1Cad3GjDkGRrynauV9JFOyW&export=download"
```

Saídas da CLI (o nome do arquivo é o id do job):

```text
1  366362b2-...: completed — {"blake3": "4234d1fb6df647a7516b823fa6abf3f286d35f1b6dac7f6a95003b418d51baed", "file": "...\366362b2-8996-4159-89f1-5c82003ba721.mp3"}
2  1018fa0d-...: completed — {"blake3": "30f4beac812d206e06e6699211ffa82032e81615acb0ba46e7887a80f7e515ea", "file": "...\1018fa0d-8642-4fce-9071-bc3bcef7b09f.mp4"}
3  40473034-...: completed — {"blake3": "ab86edf37953f1a3fe770b9b7ad7bc6bce76a4b940bcd45633b7e3291d69d403", "file": "...\40473034-fb60-4472-b963-39b443dd0bd2.jpg"}
4  2722bd9a-...: completed — {"blake3": "4234d1fb6df647a7516b823fa6abf3f286d35f1b6dac7f6a95003b418d51baed", "file": "...\2722bd9a-2e43-4f02-a807-2d994acc775a.mp3"}
5  f821c4fa-...: completed — {"blake3": "4234d1fb6df647a7516b823fa6abf3f286d35f1b6dac7f6a95003b418d51baed", "file": "...\f821c4fa-8807-44c8-9933-2330e2a37796.mp3"}
6  939e3b46-...: completed — {"blake3": "4234d1fb6df647a7516b823fa6abf3f286d35f1b6dac7f6a95003b418d51baed", "file": "...\939e3b46-1c13-4675-aadd-5e191e535e4c.mp3"}
12 12e06f3c-...: completed — {"blake3": "4234d1fb6df647a7516b823fa6abf3f286d35f1b6dac7f6a95003b418d51baed", "file": "...\12e06f3c-4b82-4abd-b24c-9100e97e2a58.mp3"}
```

Recusas e erros (stderr):

```text
7  exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) Arquivo do Google Drive não encontrado: o arquivo foi apagado ou o link está errado (o Google responde 404 e não diz qual dos dois)
8  exit 4  Erro: [EXTRACT_AUTH_REQUIRED] (AUTH) O Google Drive pediu login para abrir este arquivo (ele não está compartilhado com "qualquer pessoa com o link"). O Savor não contorna; peça ao dono para liberar o link
9  exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Arquivo do Google Drive ainda não suportado: "chicken.pdf" não é vídeo, áudio nem imagem
10 exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Pasta do Google Drive ainda não suportada; use o link de um arquivo
11 exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Documento do Google (Docs, Planilhas, Apresentações, Formulários ou Desenhos) ainda não suportado; o Savor baixa arquivos de vídeo, áudio e imagem do Google Drive
14 exit 4  Erro: [COOKIES_FILE_UNREADABLE] (AUTH) Falha ao ler arquivo de cookies Netscape: O sistema não pode encontrar o arquivo especificado. (os error 2)
15 exit 4  Erro: [COOKIES_FILE_INVALID] (AUTH) Arquivo de cookies Netscape inválido: [AUTH_NETSCAPE_INVALID_LINE] (AUTH) Linha 1: formato Netscape inválido. Esperados 7 campos separados por TAB, encontrados 5
```

Caso 13: o plano tem o formato `original`, `url` = o link de download da página
(`https://drive.usercontent.google.com/uc?id=1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S&export=download`),
`byte_count` 2353876, `http_headers: null`, e nenhum valor de cookie (`grep -c INVENTADO` = 0).

## Testes

- Sem rede: `crates/savor-testkit/tests/google_drive_publico_extractor_test.rs` (23 testes), com
  as fixtures reais enxutas em `fixtures/extractors/google_drive_publico/` (4 páginas de arquivo
  com só `<title>`, `og:*` e `itemJson`, sem o e-mail do dono e sem os links de prévia; a página
  de aviso de vírus inteira; o título da página 404; o bloco de login da página 401).
- Ao vivo (`#[ignore]`): `cargo test --workspace --locked -- --ignored google_drive` — 6 testes em
  `crates/savor/tests/integration.rs` (`google_drive_live_*`), incluindo o vídeo de 177 MB e
  cookies inventados com conferência de vazamento no recurso, plano, plano redigido e SQLite.
- CLI: `crates/savor-cli/tests/cli_tests.rs` (`extractor list/health/show`, rotas recusadas
  código 2, `--cookies` inexistente/malformado código 4 sem vazar).

## Não provado / limitações

- Login com conta real (nenhuma conta usada); cookies só inventados. Arquivo que só abre com
  login dá código 4: o download não leva cookie.
- Cota de download excedida, desafio anti-robô e DRM (`.m4p`, `.aa`, `.aax`): só casos
  sintéticos.
- Pasta, Docs/Planilhas/Apresentações e arquivos que não são mídia: recusados (código 2), não
  baixados.
- Só o arquivo original; as versões convertidas do player não são oferecidas (exigiriam a API com
  a chave do app web).
- Os metadados trazem só o nome, o tipo MIME e o tamanho (sem resolução, duração ou codec).
- As três fixtures inventadas antigas (`fixtures/extractors/google_drive_publico/*.json`) ficaram
  no disco sem uso: apagar arquivo precisa da aprovação do dono, e o controle de permissões
  bloqueou nesta sessão.
- Prova feita a partir do Brasil.
