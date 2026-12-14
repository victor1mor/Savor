# Prova de Download Real — Giphy (`S0318`)

- **Data:** 2026-12-01 (downloads às 14:48 UTC)
- **Quem fez:** Claude, numa sessão paralela aberta pela sessão principal, por ordem do dono do
  projeto (sessões paralelas Giphy / Tumblr / Dropbox público).
- **Escopo:** download real pela CLI do Savor de GIF, sticker e clipe (com som); link curto
  `gph.is`; embed; link direto do CDN; recusas (perfil, canal, busca, explorar); item
  inexistente; cookies inventados; `--cookies` inexistente/malformado.
- **Extrator:** `giphy`, ligado em `crates/savor-core/src/execution.rs`, em `resolve_resource` e em
  `online_descriptors` (só a linha de ligação; nenhum outro código comum mudou).
- **Juiz:** o `yt-dlp 2026.11.23` **não tem** extrator do Giphy (`yt_dlp/extractor/giphy.py` não
  existe na tag; o nome não aparece em `_extractors.py`). O executável do juiz rodou e caiu no
  extrator genérico, que falha (ver "Comparação com o juiz").

## Decisão: sem a API e sem `api_key`

A API pública do Giphy (`api.giphy.com/v1/...`) exige uma `api_key`; a dos clipes só com
aprovação do Giphy. O Savor **não usa a API nem chave nenhuma**. Lê só a página pública do item,
que o Giphy entrega a qualquer visitante:

| Caso | Página lida | O que ela traz |
|---|---|---|
| GIF, sticker, clipe, embed, CDN sem extensão | `https://giphy.com/gifs/<id>` | blocos `self.__next_f.push([1,"..."])` do Next.js com o objeto do item (`type`, `id`, `title`, `user`, `images` e, no clipe, `video.assets`) |
| Link curto | `https://gph.is/<código>` | `301` para a página do item |

Não houve o que perguntar ao dono sobre chave, User-Agent de navegador, desafio anti-robô ou
conta: nada disso foi usado (`User-Agent: Savor/1.0`, sem cookie).

## Decisão: qual arquivo é "o melhor"

O objeto do item lista várias versões. O Savor escolhe **o arquivo enviado pelo autor**
(`images.source`; no clipe, `video.assets.source`):

| Item | `source` (enviado) | `original` (gerado pelo Giphy) | MP4 do Giphy |
|---|---|---|---|
| GIF `zIopIEcaYlfRm` | GIF `490x245`, 991.169 bytes | GIF `480x240`, 970.073 bytes | `480x240`, 33.713 bytes, mudo |
| Sticker `1kh0QjVwEX3KMvtwwP` | GIF `618x618`, 354.784 bytes | GIF `480x480` | `480x480`, mudo, sem transparência |
| GIF `8RGjrot0ymGeMZJ9pM` | MP4 `1080x1080` H.264 + AAC, 38.557.868 bytes | GIF `480x480`, 17 MB | `hd` `1080x1080`, mudo |
| Clipe `QA7JVgKrT5x4NGl8z3` | MP4 `1080x1080` H.264 + AAC, 12.907.154 bytes | GIF `480x480` | `1080p` H.264 + AAC (+ legenda), 2.545.267 bytes |

Por quê: é o original, sem nova compressão, e o de maior resolução em todos os itens medidos. O
MP4 que o Giphy gera é menor em bytes, mas é uma cópia reduzida e perde a transparência do
sticker. As outras versões ficam listadas como formatos (`hd`, `original-mp4`, `original-gif`,
`clip-1080p`...).

## Condições de rede (registro obrigatório)

1. **A partir do Brasil, sem login, sem cookie, `User-Agent: Savor/1.0`.** Todas as páginas
   abriram com HTTP 200; nenhum bloqueio, desafio ou limite encontrado.
2. **Página do item:** `giphy.com/gifs/<id>` serve GIF, sticker e clipe (o clipe também abre por
   `/gifs/`). O título antes do id é opcional.
3. **Item inexistente:** `giphy.com/gifs/<id>` responde **404**.
4. **Link curto:** `gph.is/1MHIFSh` e `gph.is/g/EBOwWQK` respondem `301` para a página do item.
5. **CDN** (`media*.giphy.com/media/.../<arquivo>`, `i.giphy.com/<id>.<ext>`): com `Accept: */*`
   entrega o arquivo (`image/gif`, `image/webp`, `video/mp4`); com `Accept: text/html` entrega
   uma **página HTML** de ~60 KB; arquivo inexistente com `Accept: */*` responde **404**.
6. **Cookies inventados** (`giphy_session`, `auth_token`): a página volta igual (mesmo tamanho,
   mesmo objeto). O Giphy não recusa nem aceita de forma visível.
7. **Sem DRM** e sem conteúdo público que exija login em nada medido.

## Resumo

| Caso | Endereço público | Resultado (`ffprobe`) | Tamanho (bytes) | SHA-256 | Exit |
|---|---|---|---|---|---|
| 1. GIF | `https://giphy.com/gifs/tvland-tv-land-betty-white-hot-in-cleveland-zIopIEcaYlfRm` | `gif` `490x245`, 1,32 s | 991169 | `4d6e35d24cb1479855aaf3c455117a9e5723636b8ef5c1844842303122b61808` | 0 |
| 2. Sticker | `https://giphy.com/stickers/1kh0QjVwEX3KMvtwwP` | `gif` `618x618`, 2,6 s | 354784 | `8eb7d8c5ee760e0217f47885847caafbc8f70de8bbaffc2f108cbfa70fd35534` | 0 |
| 3. Clipe | `https://giphy.com/clips/bobs-burgers-bob-bobs-burgers-belcher-QA7JVgKrT5x4NGl8z3` | `h264` `1080x1080` + `aac`, 26,61 s | 12907154 | `4ff8791bcbb8aad299b91488d26e41c5f2fdf4e689a5ab42baf841af96f0d4a5` | 0 |
| 4. GIF com `source.mp4` | `https://giphy.com/gifs/applemusic-christmas-holiday-apple-8RGjrot0ymGeMZJ9pM` | `h264` `1080x1080` + `aac`, 15,02 s | 38557868 | `26858921f814b4f4eb3f93573f6043d08f9a67ea28ebee757fbec3e8c2c027eb` | 0 |
| 5. Link curto | `http://gph.is/1MHIFSh` | igual ao caso 1 | 991169 | `4d6e35d2...b61808` (igual) | 0 |
| 6. Embed de clipe | `https://giphy.com/embed/QA7JVgKrT5x4NGl8z3/video` | igual ao caso 3 | 12907154 | `4ff8791b...5f0d4a5` (igual) | 0 |
| 7. CDN com extensão (`direct_url`) | `https://media.giphy.com/media/zIopIEcaYlfRm/giphy.gif` | `gif` `480x240` (a versão colada) | 970073 | `e308ceaa4277877d8a354db5025c18ce9da13568971f6aafd68845aa3245005c` | 0 |
| 8. Item inexistente | `https://giphy.com/gifs/ZZZZZZZZZZZZZZZZZZ` | "não encontrado" (404) | — | — | 6 |
| 9. Perfil | `https://giphy.com/tvlandclassic` | recusado | — | — | 2 |
| 10. Busca | `https://giphy.com/search/cat` | recusado | — | — | 2 |
| 11. Canal | `https://giphy.com/channel/tvlandclassic` | recusado | — | — | 2 |
| 12. Explorar | `https://giphy.com/explore/from-clips` | recusado | — | — | 2 |
| 13. CDN inexistente | `https://media.giphy.com/media/ZZZZZZZZZZZZZZZZZZ/giphy.gif` | HTTP 404, nada gravado como sucesso | — | — | 6 |
| 14. Cookies inventados | `https://giphy.com/gifs/zIopIEcaYlfRm` + `--cookies` | igual ao caso 1, sem aviso | 991169 | `4d6e35d2...b61808` (igual) | 0 |
| 15. Cookies inventados, `--dry-run --json` | `https://giphy.com/gifs/zIopIEcaYlfRm` | plano sem nenhum valor de cookie | — | — | 0 |
| 16. `--cookies` inexistente | `https://giphy.com/gifs/zIopIEcaYlfRm` | `COOKIES_FILE_UNREADABLE` | — | — | 4 |
| 17. `--cookies` malformado | `https://giphy.com/gifs/zIopIEcaYlfRm` | `COOKIES_FILE_INVALID`, sem o valor na saída | — | — | 4 |

### Arquivos idênticos ao CDN

Os mesmos arquivos baixados com `curl -A "Savor/1.0" https://media*.giphy.com/media/<id>/<arquivo>`
(sem `Accept`, isto é, `*/*`) deram o mesmo tamanho e o mesmo SHA-256 do Savor:

| Arquivo no CDN | Bytes | SHA-256 | Caso |
|---|---|---|---|
| `zIopIEcaYlfRm/source.gif` | 991169 | `4d6e35d24cb1479855aaf3c455117a9e5723636b8ef5c1844842303122b61808` | 1, 5, 14 |
| `1kh0QjVwEX3KMvtwwP/source.gif` | 354784 | `8eb7d8c5ee760e0217f47885847caafbc8f70de8bbaffc2f108cbfa70fd35534` | 2 |
| `QA7JVgKrT5x4NGl8z3/source.mp4?cc=en` | 12907154 | `4ff8791bcbb8aad299b91488d26e41c5f2fdf4e689a5ab42baf841af96f0d4a5` | 3, 6 |
| `8RGjrot0ymGeMZJ9pM/source.mp4` | 38557868 | `26858921f814b4f4eb3f93573f6043d08f9a67ea28ebee757fbec3e8c2c027eb` | 4 |
| `zIopIEcaYlfRm/giphy.gif` | 970073 | `e308ceaa4277877d8a354db5025c18ce9da13568971f6aafd68845aa3245005c` | 7 |

Os tamanhos dos casos 1 a 4 batem com o campo `size` que a própria página informa.

## Comandos (Windows, Git Bash; mesma linha no PowerShell)

```powershell
target\debug\savor-cli.exe download <url> -o <pasta temporária>\<caso>
target\debug\savor-cli.exe download https://giphy.com/gifs/zIopIEcaYlfRm --cookies <pasta>\cookies_inventados.txt -o <pasta>\k1
target\debug\savor-cli.exe download https://giphy.com/gifs/zIopIEcaYlfRm --cookies <pasta>\cookies_inventados.txt --dry-run --json -o <pasta>\k2
```

Saídas da CLI (o nome do arquivo é o id do job):

```text
1  8371ce15-...: completed — {"blake3": "1358f47bb1f79ae2bea7d8299b2eabe999dcc21108c062142dc3748d0436d6db", "file": "...\8371ce15-1efc-4ee1-a3b1-32c2ad2cf95b.gif"}
2  c75435ec-...: completed — {"blake3": "08d442539a499849229e8564caa88c260d7dcb70e7643a8afa5611f7312860f7", "file": "...\c75435ec-501d-40f4-9244-e3d9e75eeb9b.gif"}
3  eba49ebd-...: completed — {"blake3": "c27b56420dbcd427c605c61837f887a98e62623536f22234f2851150ee5badec", "file": "...\eba49ebd-9559-453b-9a4a-f57ea0873b13.mp4"}
4  7c20c0e8-...: completed — {"blake3": "d0c96e013e3fa434da0e255f12f9bc42c0857c6a0714c05e9192b5a128ba4454", "file": "...\7c20c0e8-6c3c-4d89-97e6-81b43e9c3002.mp4"}
5  8ae2a624-...: completed — {"blake3": "1358f47bb1f79ae2bea7d8299b2eabe999dcc21108c062142dc3748d0436d6db", "file": "...\8ae2a624-a12e-42eb-b5de-27b6716f0d9c.gif"}
6  9261c3f4-...: completed — {"blake3": "c27b56420dbcd427c605c61837f887a98e62623536f22234f2851150ee5badec", "file": "...\9261c3f4-dcfc-4025-9c1a-222e53730204.mp4"}
7  2dae0bd3-...: completed — {"blake3": "fbd806633b8cbeabb4fd817dadf85ea91053ed57516651176fb3e952813f348e", "file": "...\2dae0bd3-5f01-4751-8d7a-3121e5e54c86.gif"}
14 f54f0e82-...: completed — {"blake3": "1358f47bb1f79ae2bea7d8299b2eabe999dcc21108c062142dc3748d0436d6db", "file": "...\f54f0e82-8088-4787-b5e0-39f711b36c7c.gif"}
```

Recusas e erros (stderr):

```text
8  exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) Item do Giphy não encontrado (apagado, removido ou endereço errado)
9  exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Perfil, canal, busca, coleção ou lista do Giphy ainda não suportado; use o endereço de um GIF, sticker ou clipe
10 exit 2  (mesma mensagem)
11 exit 2  (mesma mensagem)
12 exit 2  (mesma mensagem)
13 exit 6  e0571181-...: failed — TRANSFER_FAILED: [HTTP_DOWNLOAD_FAILED] (NETWORK) Status HTTP de erro 404 ao baixar de https://media.giphy.com/media/ZZZZZZZZZZZZZZZZZZ/giphy.gif
16 exit 4  Erro: [COOKIES_FILE_UNREADABLE] (AUTH) Falha ao ler arquivo de cookies Netscape: O sistema não pode encontrar o arquivo especificado. (os error 2)
17 exit 4  Erro: [COOKIES_FILE_INVALID] (AUTH) Arquivo de cookies Netscape inválido: [AUTH_NETSCAPE_INVALID_LINE] (AUTH) Linha 1: formato Netscape inválido. Esperados 7 campos separados por TAB, encontrados 5
```

Caso 15: `grep -c INVENTADO` no JSON do plano = 0. Caso 17: `grep -c SEGREDO` na saída e no
stderr = 0.

## Link direto do CDN: fica com o `direct_url` (sem mudança no `execution.rs`)

O `resolve_resource` manda todo endereço com extensão de arquivo para o `direct_url` antes dos
extratores de site. Foi medido se isso estraga o download, como estragava no `i.imgur.com`:

- o download do Savor pede com `Accept: */*` (padrão do `reqwest`), e o CDN do Giphy entrega o
  arquivo de verdade (caso 7: GIF `480x240`, SHA-256 igual ao do CDN);
- arquivo inexistente responde 404 e o job falha (caso 13), sem gravar nada como sucesso;
- só com `Accept: text/html` o CDN responde uma página HTML.

**Decisão:** o link direto com extensão continua no `direct_url` e baixa exatamente a versão que
o usuário colou. Nenhuma mudança em código comum. O extrator do Giphy trata o endereço do CDN
**sem** extensão (e, se chamado direto, resolve o item pela página).

## Comparação com o juiz (`yt-dlp 2026.11.23`)

O juiz não tem extrator do Giphy e cai no genérico:

```text
[generic] tvland-tv-land-betty-white-hot-in-cleveland-zIopIEcaYlfRm: Downloading webpage
WARNING: [generic] Falling back on generic information extractor
ID EXT RESOLUTION | PROTO | VCODEC  ACODEC
0  mp4 unknown    | https | unknown unknown
```

Ele escolhe o `og:video` (`.../giphy.mp4`, 480x240, mudo) e pede o arquivo com os cabeçalhos de
navegador (`Accept: text/html,application/xhtml+xml,...`). O CDN responde a página HTML, e o juiz
grava essa página como `.mp4`:

| Endereço | O que o juiz gravou | Bytes | Começa com |
|---|---|---|---|
| GIF do caso 1 | `giphy_Betty White GIF by TV Land Cla.mp4` | 59932 | `<!DOCTYPE html>` |
| Clipe do caso 3 | `bobs-burgers-...-1_Bob Sings to Popcorn ....mp4` | 64677 | `<!DOCTYPE html>` |

O `ffprobe` não abre nenhum dos dois ("moov atom not found"). Por isso a comparação de bytes foi
feita com o CDN direto (tabela "Arquivos idênticos ao CDN").

## Testes

- Sem rede (`crates/savor-testkit/tests/giphy_extractor_test.rs`, 18 testes): rotas (GIF,
  sticker, clipe, embed, CDN, `gph.is`, recusas), leitura dos blocos do Next.js com o objeto
  dividido em dois, escolha do `source` (GIF, MP4 enviado, sticker, clipe com som), versões mudas
  do clipe fora, 404 e página sem o item, removido/DRM/arquivo fora do CDN sintéticos, matriz
  HTTP (404, 410, 429 com `Retry-After` em segundos, em data e inseguro, 500, 503, 418, 401, 403,
  `/login`, página sem dados), link curto sem cookies e com cookies só na página, recusas sem
  rede, cookies só em `giphy.com`, recusa com cookies → UMA nova tentativa sem cookies e aviso,
  nada de segredo no recurso.
- CLI (`crates/savor-cli/tests/cli_tests.rs`): `extractor list/health/show` com `giphy`, perfil,
  canal, busca, explorar e lista código 2, `--cookies` inexistente/malformado código 4 sem vazar.
- Ao vivo (`cargo test --workspace --locked -- --ignored giphy`), 7 testes:
  `giphy_live_gif_source_download`, `giphy_live_sticker_download`,
  `giphy_live_clip_with_sound_download`, `giphy_live_short_link_and_embed`,
  `giphy_live_cdn_link_uses_direct_url`, `giphy_live_refused_routes_and_not_found` e
  `giphy_live_fake_cookies_download` (cookies inventados do Giphy e de outro site: mesmo arquivo,
  nenhum valor no recurso, no plano, no plano redigido nem no SQLite/`-wal`/`-shm`).

## O que não foi provado

- Login com conta real (nenhuma conta usada); cookies só inventados.
- Conteúdo que exige login e DRM: o Giphy não tem nenhum dos dois em conteúdo público; só casos
  sintéticos.
- Item com versão `4k`: nenhum medido (o formato é lido se aparecer).
- Perfil, canal, busca, explorar e coleções (recusados com código 2).
- Codec do arquivo enviado em MP4 (`source.mp4` de GIF): fica sem `vcodec` declarado; nos dois
  medidos era H.264 (+ AAC).
