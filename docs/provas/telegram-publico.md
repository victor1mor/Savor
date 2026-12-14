# Prova de Download Real — Telegram público (`S0363`)

- **Data:** 2026-12-02 (downloads às 15:40 UTC)
- **Quem fez:** Claude, numa sessão paralela aberta pela sessão principal, por ordem do dono do
  projeto (sessões paralelas Google Drive / Telegram).
- **Escopo:** download real pela CLI do Savor de posts públicos de canais públicos do Telegram
  (vídeo, foto, álbum de fotos, álbum de vídeos, um item do álbum), formatos de endereço
  (`t.me`, `t.me/s/`, `telegram.me`, `?single`), limites da versão web (vídeo grande, post sem
  mídia na web), erros reais (post e canal inexistentes), recusas (grupo, figurinha, canal
  privado, canal inteiro, convite), cookies inventados, `--cookies` inexistente/malformado.
- **Extrator:** `telegram_publico`, ligado em `crates/savor-core/src/execution.rs`, em
  `resolve_resource` e em `online_descriptors`. Nenhuma outra mudança no código comum.
- **Juiz:** `yt-dlp 2026.11.23` (`yt_dlp/extractor/telegram.py`, `TelegramEmbedIE`, Unlicense,
  lido para estudo). O executável rodou fora do Savor e baixou o vídeo e os 9 vídeos do álbum:
  **os SHA-256 são iguais aos do Savor**. O yt-dlp não baixa fotos do Telegram; as fotos foram
  comparadas com o arquivo baixado direto do CDN com `curl`.

## Decisão: sem conta, sem bot, sem API, sem chave

O yt-dlp abre a página de prévia ("embed") que o próprio Telegram serve a qualquer visitante,
`https://t.me/<canal>/<id>?embed=1`, e lê o `<video src>` de cada vídeo. O Savor faz o mesmo,
com `User-Agent: Savor/1.0`, e também lê as fotos (`background-image` de
`tgme_widget_message_photo_wrap`):

| Passo | Pedido | O que vem |
|---|---|---|
| 1. Página embed | `https://t.me/<canal>/<id>?embed=1` (mais `&single=1` com `?single`; com cookies, se houver) | o post: texto, canal, data, e cada foto/vídeo com o endereço no CDN |
| 2. Download | o motor baixa o endereço do CDN (`cdnN.telesco.pe/file/<nome>?token=...`), sem cookies | o arquivo |

Nada de número de telefone, conta, `api_id`/`api_hash`, bot, API MTProto, chave do site,
User-Agent de navegador ou desafio anti-robô: não houve o que perguntar ao dono. A página traz um
`api_hash` do widget de login e um pedido de contagem de visualização (`_rl=1`) no JavaScript; o
Savor não usa nem um nem outro (não roda o JavaScript).

## Condições de rede (registro obrigatório)

1. **A partir do Brasil, sem login, sem cookie, `User-Agent: Savor/1.0`.** Todas as páginas
   abriram com HTTP 200. Nenhum bloqueio de país ou de robô encontrado.
2. **Erros vêm com HTTP 200**, com o motivo em `tgme_widget_message_error`: `Post not found` e
   `Channel with username @x not found`. O endereço `t.me/c/...` (canal privado) é lido como
   nome de canal "c" pela página (`Channel with username @c not found`); o Savor o recusa antes,
   sem rede, com código 4.
3. **Limite da versão web:** vídeo grande vem sem `<video src>` e com `Media is too big`
   (medido em `durov/239`, `europa_press/19376`, `europa_press/18981`, `europa_press/18995`).
   Posts com conteúdo que a web não mostra trazem `Please open Telegram to view this post`
   (muitas vezes junto da foto ou do vídeo, que vêm normalmente; o Savor só falha quando não
   sobra mídia nenhuma).
4. **Foto:** no máximo 800 px no lado maior. A mesma foto na prévia do canal (`t.me/s/`) tem o
   mesmo tamanho, e o `og:image` da página normal do post é menor (240x320). O original do app
   não aparece em nenhuma página pública.
5. **Resolução declarada:** fora de álbum, o estilo `width:<L>px;padding-top:<P>%` bate com o
   arquivo (848x480, 1920x1920, 1920x1500, 600x800, 800x800 conferidos com `ffprobe`). Em álbum,
   o estilo é o do mosaico e não diz o tamanho: o Savor não informa resolução.
6. **`?single`:** só `single=1` funciona na página embed (`&single` sem valor devolve o álbum
   inteiro). Qualquer número de um álbum devolve o álbum inteiro.
7. **Mensagem de grupo público** (`ru_python/2000000`): o embed mostra o membro
   (`tgme_widget_message_author_name`) "in" o grupo. O Savor recusa (código 2) e não grava o nome
   do membro em lugar nenhum.
8. **Cookies inventados** (`stel_ssid`, `stel_token`): a página volta igual. O `t.me` responde com
   `Set-Cookie: stel_ssid`/`stel_on` a qualquer visitante, mas não tem login na página embed.
9. **Sem DRM** em nada medido. Álbum misto (foto + vídeo), canal restrito por lei, conteúdo pago
   e HTTP 429 não foram encontrados para medir.

Os posts usados são públicos e já estavam na internet (`europa_press/613` é o teste do próprio
yt-dlp). Nenhum arquivo foi enviado ao Telegram e nenhuma conta foi usada.

## Resumo

| Caso | Endereço público | Resultado (`ffprobe`) | Tamanho (bytes) | SHA-256 | Exit |
|---|---|---|---|---|---|
| 1. Vídeo | `https://t.me/europa_press/613` | `h264` `848x480` + `aac`, 61,1 s | 5796200 | `72fa238c563a61c14bea819a3b46f91bda5ee8216b3606ec63916b4e9afa8522` | 0 |
| 2. Foto (com aviso "Please open Telegram" no post) | `https://t.me/durov/562` | JPEG `600x800` | 74276 | `c2a3a1ac4f030f06b37f4db9c3810e9878f95f09965be12e93dc7d7a82dde15a` | 0 |
| 3. Foto quadrada | `https://t.me/telegram/452` | JPEG `800x800` | 93535 | `833ec3704da8d556087321a247ac2685799de02c07009d032f12142b4dcf5534` | 0 |
| 4. Álbum de 10 fotos | `https://t.me/durov/284` | 10 JPEG `600x800` (itens `durov/284` a `durov/293`) | 105638 a 231383 | 1º item `d8c2c5e3f898d55a49192493c61faa465ca8807825749110d3567c75f832dee1` | 0 |
| 5. Álbum de 9 vídeos | `https://t.me/durov/373` | 9 MP4 `h264` `464x848` (só 1 tem áudio `aac`, na origem) | 791484 a 2348495 | os 9 iguais aos do juiz (tabela abaixo) | 0 |
| 6. Um item do álbum | `https://t.me/durov/286?single` | JPEG `600x800` | 201201 | `d94a895ee28abb4a65306fa20ef03cf118d9b4646d7834847ad54aaf518b4e4a` | 0 |
| 7. `telegram.me` | `https://telegram.me/europa_press/613` | o mesmo do caso 1 | 5796200 | `72fa238c…afa8522` (igual) | 0 |
| 8. `t.me/s/` | `https://t.me/s/europa_press/613` | o mesmo do caso 1 | 5796200 | `72fa238c…afa8522` (igual) | 0 |
| 9. Vídeo grande | `https://t.me/durov/239` | "Media is too big" | — | — | 6 |
| 10. Só texto | `https://t.me/durov/559` | "Please open Telegram to view this post" | — | — | 6 |
| 11. Post inexistente | `https://t.me/durov/99999` | "Post not found" | — | — | 6 |
| 12. Canal inexistente | `https://t.me/naoexiste_canal_zz9/5` | "Channel with username @naoexiste_canal_zz9 not found" | — | — | 6 |
| 13. Mensagem de grupo | `https://t.me/ru_python/2000000` | recusado depois da página | — | — | 2 |
| 14. Figurinha | `https://t.me/durov/131` | recusado depois da página | — | — | 2 |
| 15. Canal privado | `https://t.me/c/1006503122/562` | recusado, sem rede | — | — | 4 |
| 16. Canal inteiro | `https://t.me/durov` | recusado, sem rede | — | — | 2 |
| 17. Convite `+` | `https://t.me/+AbCdEfGh123` | recusado, sem rede | — | — | 2 |
| 18. Convite `joinchat` | `https://t.me/joinchat/AbCdEfGh123` | recusado, sem rede | — | — | 2 |
| 19. Cookies inventados | caso 1 + `--cookies` | o mesmo do caso 1, sem aviso | 5796200 | `72fa238c…afa8522` (igual) | 0 |
| 20. Cookies inventados, `--dry-run --json` | caso 4 + `--cookies` | plano sem nenhum valor de cookie (`grep -c INVENTADO` = 0; os 10 formatos com `"http_headers":null`) | — | — | 0 |
| 21. `--cookies` inexistente | caso 1 | `COOKIES_FILE_UNREADABLE` | — | — | 4 |
| 22. `--cookies` malformado | caso 1 | `COOKIES_FILE_INVALID`, sem o valor na saída | — | — | 4 |

### Comparação com o juiz (`yt-dlp 2026.11.23`)

| Post | Bytes (juiz) | SHA-256 (juiz) | Igual ao Savor |
|---|---|---|---|
| `europa_press/613` | 5796200 | `72fa238c563a61c14bea819a3b46f91bda5ee8216b3606ec63916b4e9afa8522` | sim (casos 1, 7, 8, 19) |
| `durov/373` | 1490482 | `7604ee6c47ae894ab68208386527abea4435881f012c901fb2a0ec4e03bfa981` | sim |
| `durov/374` | 1852107 | `6ac51a5e080846bec6618ffc4e26ae9e82b9f73457859e6531abc13e9cc01c59` | sim |
| `durov/375` | 1787042 | `737790951bda99323216f632b763643712a03340c31899d720eaa2cf50d632dd` | sim |
| `durov/376` | 1371861 | `6d16c82cf7331320338169692c863dcaffc719b5461cf7bdb3a0dc0810311eff` | sim |
| `durov/377` | 791484 | `612a32c98791bdffd3153a6c18f5b4a3bb8f36697d861c2a282bef02097b677c` | sim |
| `durov/378` | 2348495 | `04d3dc85dc3474fe347a3359e9eab6046a855d3a90b60258d89285dbd2685086` | sim |
| `durov/379` | 1486005 | `d18ed48c2311fb8d3c67e79d4cc0002e39533a1c84d3554f096970fa7cdf1536` | sim |
| `durov/380` | 2343892 | `9a728553d9d37796aedc04fc634b2835cd15fb505428d07b5aff3e6a2a1ab95a` | sim |
| `durov/381` | 1867073 | `9dbd6b22fd5b35b09bcd18f3ae066051eeeb355d8de25d1ec1cabd39c7f92f84` | sim |

O teste ao vivo `telegram_publico_live_video_album_same_as_judge` baixa os 9 itens na ordem do
álbum e confere cada um com o SHA-256 do juiz para aquele número: a ordem também bate.

Fotos (o juiz não baixa foto do Telegram), comparadas com o arquivo do CDN baixado com `curl`
da mesma página: `durov/562` `c2a3a1ac…` e `durov/286` (3º item do álbum) `d94a895e…` iguais.

## Comandos (Windows, Git Bash; mesma linha no PowerShell)

```powershell
target\debug\savor-cli.exe download <url> -o <pasta temporária>\<caso>
target\debug\savor-cli.exe download https://t.me/europa_press/613 --cookies <pasta>\cookies_inventados.txt -o <pasta>\c19
target\debug\savor-cli.exe download https://t.me/durov/284 --cookies <pasta>\cookies_inventados.txt --dry-run --json -o <pasta>\c20
```

Juiz (fora do Savor, nunca chamado por ele):

```powershell
yt-dlp.exe --no-config -o "<pasta>\%(id)s.%(ext)s" https://t.me/europa_press/613
yt-dlp.exe --no-config -o "<pasta>\%(id)s.%(ext)s" https://t.me/durov/373
```

Saídas da CLI (o nome do arquivo é o id do job; os álbuns dão uma linha por item):

```text
1  355216f8-...: completed — {"blake3": "c629b5b8e51b04ffbc7c244168827b53d3bf4283ddf66e5461fef82c4e88b5f2", "file": "...\355216f8-57ae-4027-b2e9-ae12388d59f5.mp4"}
2  ecdc75fd-...: completed — {"blake3": "2be44a3aaad15ecb18103cbad1f82918852552eb8e6a05be60481a848a8aafc8", "file": "...\ecdc75fd-d5fc-46a2-b71d-d08708c355e8.jpg"}
3  4660a01f-...: completed — {"blake3": "c4d48a55ccded851601ccf517da072a6b7da9bdfa5906af78b847b6451c463cb", "file": "...\4660a01f-0e6d-4808-9c6e-c8c2b22d54c7.jpg"}
4  10 linhas "completed" (10 JPEG)
5  9 linhas "completed" (9 MP4)
6  7de839ce-...: completed — {"blake3": "6c8ae5c07122117ed24fc63847516f06ba00af04acd109ef242286dd8d3ba487", "file": "...\7de839ce-5a64-4670-b685-ceaef3392471.jpg"}
7  b04c4aaf-...: completed — {"blake3": "c629b5b8e51b04ffbc7c244168827b53d3bf4283ddf66e5461fef82c4e88b5f2", "file": "...\b04c4aaf-9533-402d-8b35-109dfdebb149.mp4"}
8  5ca6a6c0-...: completed — {"blake3": "c629b5b8e51b04ffbc7c244168827b53d3bf4283ddf66e5461fef82c4e88b5f2", "file": "...\5ca6a6c0-8709-4f50-9339-b667e7d3f462.mp4"}
19 a930214b-...: completed — {"blake3": "c629b5b8e51b04ffbc7c244168827b53d3bf4283ddf66e5461fef82c4e88b5f2", "file": "...\a930214b-cf7c-4f64-bef7-b7eee7f5a724.mp4"}
```

Recusas e erros (stderr):

```text
9  exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) O Telegram não entrega a mídia deste post na versão web pública (Media is too big). Só o app, com conta, abre; o Savor não usa conta
10 exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) Este post do Telegram não tem foto nem vídeo que a versão web mostre (a página diz: Please open Telegram to view this post)
11 exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) Post do Telegram não encontrado (apagado ou inexistente): a página diz: Post not found
12 exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) Post do Telegram não encontrado (apagado ou inexistente): a página diz: Channel with username @naoexiste_canal_zz9 not found
13 exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Mensagem de grupo do Telegram ainda não suportada (o Savor baixa posts de canais públicos)
14 exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Post do Telegram com figurinha ainda não suportado (o Savor baixa foto e vídeo)
15 exit 4  Erro: [EXTRACT_AUTH_REQUIRED] (AUTH) Este é um post de canal privado (t.me/c/...): só abre no app, com uma conta que participe do canal. O Savor não usa conta do Telegram
16 exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Canal inteiro, usuário ou bot do Telegram ainda não suportado; use o link de um post (t.me/<canal>/<número>)
17 exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Link de convite do Telegram ainda não suportado (abre grupo ou canal, não um post público)
18 exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Link de convite do Telegram ainda não suportado (abre grupo ou canal, não um post público)
21 exit 4  Erro: [COOKIES_FILE_UNREADABLE] (AUTH) Falha ao ler arquivo de cookies Netscape: O sistema não pode encontrar o arquivo especificado. (os error 2)
22 exit 4  Erro: [COOKIES_FILE_INVALID] (AUTH) Arquivo de cookies Netscape inválido: [AUTH_NETSCAPE_INVALID_LINE] (AUTH) Linha 1: formato Netscape inválido. Esperados 7 campos separados por TAB, encontrados 5
```

## Testes

- Sem rede: `crates/savor-testkit/tests/telegram_publico_extractor_test.rs` (24 testes) com 11
  fixtures reais enxutas (ver `docs/extractors/telegram-publico.md` §9) e casos sintéticos
  marcados (DRM código 5, canal privado/restrito código 4, item grande dentro de álbum, CDN
  estranho, matriz HTTP 404/410/429/5xx/4xx/401/403, cookies recusados com UMA nova tentativa).
- CLI: `test_cli_extractor_list_includes_telegram_publico`,
  `test_cli_telegram_refused_routes_fail_closed`,
  `test_cli_extractor_health_and_show_include_telegram_publico`,
  `test_cli_exit_code_4_cookies_file_telegram`.
- Ao vivo (`cargo test --workspace --locked -- --ignored telegram_publico`, 7 testes, todos
  passaram em 02/12/2026): vídeo, fotos, álbum de fotos na ordem, álbum de vídeos igual ao juiz,
  `?single` e outros endereços, erros tipados, cookies inventados sem vazamento em recurso, plano,
  plano redigido e SQLite.

## O que não foi provado

- Login: nenhum. O `t.me` não tem login na página embed; cookies são aceitos e ignorados.
- Álbum misto (foto + vídeo): nenhum encontrado nos canais medidos (`telegram`, `durov`,
  `europa_press`, `bloomberg` e outros); a ordem foi provada nos álbuns de fotos e de vídeos.
- Canal restrito (por lei ou por violação), conteúdo pago com estrelas, HTTP 429 e DRM: só com
  casos sintéticos.
- Foto maior que 800 px e vídeo grande: a versão web pública não entrega; só o app com conta.
