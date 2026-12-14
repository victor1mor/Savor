# Prova de Download Real — Imgur (`S0294`)

- **Data:** 2026-11-30 (downloads às 23:10 UTC)
- **Quem fez:** Claude, numa sessão paralela aberta pela sessão principal, por ordem do dono do
  projeto (sessões paralelas matriz / Flickr / Imgur).
- **Escopo:** download real pela CLI do Savor de imagem original, GIF (como MP4), MP4 enviado,
  post da galeria com vários vídeos e álbuns (GIFs e imagens); recusas (perfil, tag); itens
  inexistentes; cookies inventados; `--cookies` inexistente/malformado.
- **Extrator:** `imgur`, ligado em `crates/savor-core/src/execution.rs`, em `resolve_resource` e em
  `online_descriptors`.
- **Juiz:** o extrator do `yt-dlp 2026.11.23` (`yt_dlp/extractor/imgur.py`, Unlicense) foi lido
  para estudo. O executável do juiz **não rodou**: o controle de permissões da sessão bloqueou a
  chamada (como nas sessões do Steam e do Kwai). A comparação foi feita baixando os mesmos arquivos
  com `curl` direto do CDN `i.imgur.com`.

## Decisão: sem a API e sem Client-ID

O yt-dlp usa a API `https://api.imgur.com/post/v1/...?client_id=<id fixo do Imgur>`, ou seja, se
apresenta como o cliente do site. Medido: sem o `client_id`, essa API responde HTTP 429.

O Savor **não usa a API nem esse Client-ID**. Tudo o que a prova baixa vem de páginas públicas
que o Imgur entrega a qualquer visitante:

| Caso | Página lida | O que ela traz |
|---|---|---|
| Item único | `https://imgur.com/<id>` | metatags `twitter:player:stream` (MP4), `og:video` (GIF), `og:image` (imagem original com `?fb`) |
| Post da galeria | `https://imgur.com/gallery/<id>` | `window.postDataJSON` (post inteiro, com `media[]` e o `url` de cada item) |
| Álbum | `https://imgur.com/a/<id>/embed?pub=true` | `var images = {...}` (o embed público que o oEmbed oficial do Imgur manda incorporar) |

Assim não houve o que perguntar ao dono sobre Client-ID, User-Agent de navegador, desafio
anti-robô ou conta: nada disso foi usado.

## Condições de rede (registro obrigatório)

1. **A partir do Brasil, sem login, sem cookie, `User-Agent: Savor/1.0`.** Todas as páginas
   abriram com HTTP 200. O Imgur bloqueia alguns países (por exemplo, o Reino Unido desde 2025);
   de lá nada disto abre.
2. **CDN `i.imgur.com`:** entrega o arquivo com `Accept: */*` (ou sem `Accept`). Com
   `Accept: text/html` responde `302` para a página `imgur.com/<id>`. Ignora a extensão do
   endereço (`2ixBxKK.jpg`, `.jpeg`, `.png` e `.jpeg?fb` dão os mesmos 505.832 bytes).
3. **Item inexistente:** `imgur.com/<id>` responde **200** com o esqueleto do site (sem
   `og:url`, `og:title` nem `<title>`); o embed do álbum responde 404; no CDN, `.jpg` apagado
   vira `302 removed.png` (503 bytes) e `.mp4` vira `301 imgur.com/`.
4. **`i.imgur.com/<id>.gifv`** responde 200 com uma página HTML (8.306 bytes), não com vídeo.
5. **Cookies inventados** (`accesstoken`, `IMGURSESSION`): a página da galeria volta idêntica,
   byte a byte; o embed do álbum também abre. O Imgur não recusa nem aceita de forma visível.
6. **Sem DRM** em nada medido.

## Resumo

| Caso | Endereço público | Resultado (`ffprobe`) | Tamanho (bytes) | SHA-256 | Exit |
|---|---|---|---|---|---|
| 1. Imagem | `https://imgur.com/2ixBxKK` | JPEG `5120x2560` (original) | 505832 | `edeca6a969747538f780dfcfe91544d272775c001831524b004d2f066ae68745` | 0 |
| 2. GIF → MP4 | `https://imgur.com/A61SaA1` | `h264` `916x390`, 12,0 s, sem áudio | 2744289 | `d1d3c0b9be9ce95768a130b56bbef34f1864b1b02e3cb4ce9e10fb2fdb653f83` | 0 |
| 3. MP4 enviado | `https://imgur.com/zV03bd5` | `h264` `480x854` 1.810 kbps, 56,92 s, sem áudio na origem | 12881440 | `fcd68114d8ed8b3d50001066a536d15303451449ff31217d3b506290c88c5e19` | 0 |
| 4. Post da galeria (3 vídeos) | `https://imgur.com/gallery/6lAn9VQ` | 3 × `h264` `854x854` + `aac` | 5975387 / 5957457 / 3588257 | ver abaixo | 0 |
| 5. Álbum de 2 GIFs | `https://imgur.com/a/iX265HX` | 2 × `h264` `640x360` | 208420 / 573994 | ver abaixo | 0 |
| 6. GIF da galeria | `https://imgur.com/gallery/YcAQlkx` | `h264` `240x196`, 11,52 s | 366047 | `2c28609e677beed25130b928aa092e883ef6c47e303329db9f8e6872e480a5d2` | 0 |
| 7. Álbum de 12 imagens | `https://imgur.com/a/j6Orj` | 12 × JPEG original (de `990x495` a `5120x2560`) | 83172 a 1640998 | ver abaixo | 0 |
| 8. Item inexistente | `https://imgur.com/zzzzzzz` | "não encontrado" | — | — | 6 |
| 9. Perfil | `https://imgur.com/user/imgur` | recusado | — | — | 2 |
| 10. Tag | `https://imgur.com/t/funny` | recusado | — | — | 2 |
| 11. Álbum inexistente | `https://imgur.com/a/zzzzzzz` | "não encontrado" (embed 404) | — | — | 6 |
| 12. Galeria inexistente | `https://imgur.com/gallery/zzzzzzz` | "não encontrado" (3 páginas, sem laço) | — | — | 6 |
| 13. Cookies inventados | `https://imgur.com/A61SaA1` + `--cookies` | igual ao caso 2 | 2744289 | `d1d3c0b9be9ce95768a130b56bbef34f1864b1b02e3cb4ce9e10fb2fdb653f83` (igual) | 0 |
| 14. Cookies inventados, `--dry-run --json` | `https://imgur.com/gallery/6lAn9VQ` | plano sem nenhum valor de cookie | — | — | 0 |
| 15. `--cookies` inexistente | `https://imgur.com/A61SaA1` | `COOKIES_FILE_UNREADABLE` | — | — | 4 |
| 16. `--cookies` malformado | `https://imgur.com/A61SaA1` | `COOKIES_FILE_INVALID`, sem o valor na saída | — | — | 4 |

### Arquivos idênticos ao CDN

Os mesmos arquivos baixados com `curl -A "Savor/1.0" -H "Accept: */*" https://i.imgur.com/<arquivo>`
deram o mesmo tamanho e o mesmo SHA-256 do Savor:

| Arquivo no CDN | Bytes | SHA-256 | Caso |
|---|---|---|---|
| `2ixBxKK.jpg` | 505832 | `edeca6a969747538f780dfcfe91544d272775c001831524b004d2f066ae68745` | 1 e 7 |
| `A61SaA1.mp4` | 2744289 | `d1d3c0b9be9ce95768a130b56bbef34f1864b1b02e3cb4ce9e10fb2fdb653f83` | 2 e 13 |
| `zV03bd5.mp4` | 12881440 | `fcd68114d8ed8b3d50001066a536d15303451449ff31217d3b506290c88c5e19` | 3 |
| `3inf5ZW.mp4` | 5975387 | `9eed4138e627bd181e3aa68cd0221966cfede25a3ce2e7c9063891cb7eda9668` | 4 (1º item) |
| `Aa2IZ5m.mp4` | 208420 | `5ce5ac38b578b94b4349bf461b66aeed0d98c6fface9997d420a03d655f06d94` | 5 (1º item) |
| `YcAQlkx.mp4` | 366047 | `2c28609e677beed25130b928aa092e883ef6c47e303329db9f8e6872e480a5d2` | 6 |

Os tamanhos dos casos 4 e 7 batem com o campo `size` que a própria página informa para cada item.

### Caso 4 — ordem do autor

`--dry-run --json` mostra os três planos na ordem de `media[]` do post:
`i.imgur.com/3inf5ZW.mp4`, `i.imgur.com/ejQsvLp.mp4`, `i.imgur.com/3WRggtZ.mp4`.

| Item | Bytes | SHA-256 |
|---|---|---|
| `3inf5ZW` | 5975387 | `9eed4138e627bd181e3aa68cd0221966cfede25a3ce2e7c9063891cb7eda9668` |
| `ejQsvLp` | 5957457 | `9294878847283764cd8f2a38824c4921b786992085accf8975680461eab0ef23` |
| `3WRggtZ` | 3588257 | `8af51af79ad277bde6c223c358d1cc9e4474f08c038b0f603f7f8888be780aad` |

### Caso 5 — GIF do álbum vira MP4

| Item | GIF original (bytes, da página) | MP4 baixado (bytes) | SHA-256 do MP4 |
|---|---|---|---|
| `Aa2IZ5m` | 7282047 | 208420 | `5ce5ac38b578b94b4349bf461b66aeed0d98c6fface9997d420a03d655f06d94` |
| `TO52EIJ` | 9920070 | 573994 | `ad8d6c41fe7bf6b60733b0ab3a07b88ac834ca862458964d0cdb78936f32002b` |

O GIF original continua listado como formato `gif` de cada item.

### Caso 7 — 12 imagens originais

12 arquivos JPEG, cada um com a largura, a altura e o tamanho que o embed informa (por exemplo
`2ixBxKK` 5120x2560 505.832 bytes, `cdqarj9` 2400x1201 199.051 bytes, `soPAph1` 990x495 91.611
bytes).

## Comandos (Windows, Git Bash; mesma linha no PowerShell)

```powershell
target\debug\savor-cli.exe download <url> -o <pasta temporária>\<caso>
target\debug\savor-cli.exe download https://imgur.com/gallery/6lAn9VQ --dry-run --json -o <pasta>
target\debug\savor-cli.exe download https://imgur.com/A61SaA1 --cookies <pasta>\cookies_inventados.txt -o <pasta>\c13
```

Saídas da CLI (o nome do arquivo é o id do job):

```text
1  5ea9ad04-...: completed — {"blake3": "fe217b743891171433c99a18bb1dda08d1095dad25a03e46b9c1f9066e99a6e2", "file": "...\5ea9ad04-e8ec-458e-9452-566ce5c8bdd8.jpg"}
2  266d91f9-...: completed — {"blake3": "ff7f363d0a29c0258459953414f932aadb5c8bf5a9048130de0245cc632c9d61", "file": "...\266d91f9-fb89-49f8-99bf-1d9aa0c0ef6a.mp4"}
3  ede8afcf-...: completed — {"blake3": "8729fe5472fc4273848b934c7708558c0c148c1819acfd72ad5897819e59b665", "file": "...\ede8afcf-8186-4821-b02a-74ae0875eae1.mp4"}
4  3 x completed (a68ecaef-..., ac7cea5a-..., da9b9ad3-...)
5  2 x completed (fa897112-..., a50c1aaa-...)
6  525187cb-...: completed — {"blake3": "31d8ca08baaa5c15ef54cae75f8c95a213ebb4a8a0761724df30659c921304f0", "file": "...\525187cb-ebe2-4744-9e1c-ed36e0ca5c89.mp4"}
7  12 x completed
13 f5b54a5c-...: completed — {"blake3": "ff7f363d0a29c0258459953414f932aadb5c8bf5a9048130de0245cc632c9d61", "file": "...\f5b54a5c-1158-4442-99ad-a0a57e570ce2.mp4"}
```

Recusas e erros (stderr):

```text
8  exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) Item do Imgur não encontrado (apagado, privado ou endereço errado)
9  exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Perfil do Imgur ainda não suportado; use o endereço de um post, álbum ou imagem
10 exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Lista de tag, tópico ou subreddit do Imgur ainda não suportada; use o endereço de um post
11 exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) Item do Imgur não encontrado (apagado, privado ou endereço errado)
12 exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) Item do Imgur não encontrado (apagado, privado ou endereço errado)
15 exit 4  Erro: [COOKIES_FILE_UNREADABLE] (AUTH) Falha ao ler arquivo de cookies Netscape: O sistema não pode encontrar o arquivo especificado. (os error 2)
16 exit 4  Erro: [COOKIES_FILE_INVALID] (AUTH) Arquivo de cookies Netscape inválido: [AUTH_NETSCAPE_INVALID_LINE] (AUTH) Linha 1: formato Netscape inválido. Esperados 7 campos separados por TAB, encontrados 5
```

Caso 14: `grep -c INVENTADO` no JSON do plano = 0.

## Link direto `i.imgur.com`: mudança no `resolve_resource`

**Antes:** o `resolve_resource` mandava todo endereço com extensão de arquivo para o `direct_url`,
antes dos extratores de site. Medido no CDN em 30/11/2026:

- `i.imgur.com/<id>.jpg`, `.png`, `.mp4`: o arquivo (funcionava);
- `i.imgur.com/A61SaA1.gifv`: uma página HTML de 8.306 bytes, que seria gravada como `.gifv`;
- item apagado (`i.imgur.com/zzzzzzz.jpg`): `302` para `removed.png` (503 bytes), gravado como
  download com sucesso.

**Mudança** (commit separado `fix(core): i.imgur.com vai para o extrator do Imgur antes do link
direto`, aprovado pela sessão de integração): só o host exato `i.imgur.com` deixa de ir para o
`direct_url` e passa pelo extrator do Imgur, que lê a página `imgur.com/<id>`. O `direct_url` e o
`is_direct_file_url` não mudaram; qualquer outro host com extensão de arquivo continua no
`direct_url` (teste `imgur_cdn_goes_to_the_imgur_extractor_not_direct_url` em `execution.rs`).

**Depois** (pela CLI):

| Caso | Endereço | Resultado | Tamanho (bytes) | SHA-256 | Exit |
|---|---|---|---|---|---|
| 17. Imagem no CDN | `https://i.imgur.com/2ixBxKK.jpg` | JPEG original `5120x2560` | 505832 | `edeca6a969747538f780dfcfe91544d272775c001831524b004d2f066ae68745` | 0 |
| 18. `.gifv` | `https://i.imgur.com/A61SaA1.gifv` | MP4 `h264` `916x390` (não a página HTML) | 2744289 | `d1d3c0b9be9ce95768a130b56bbef34f1864b1b02e3cb4ce9e10fb2fdb653f83` | 0 |
| 19. Apagado | `https://i.imgur.com/zzzzzzz.jpg` | "não encontrado" (não grava `removed.png`) | — | — | 6 |

Custo: um pedido à página `imgur.com/<id>` antes do CDN.

Saídas da CLI (30/11/2026, 23:40 UTC, já com a mudança):

```text
17 06e61b0d-...: completed — {"blake3": "fe217b743891171433c99a18bb1dda08d1095dad25a03e46b9c1f9066e99a6e2", "file": "...\06e61b0d-23d5-4cb8-9f53-44afbfa7d97b.jpg"}
18 05cbcdba-...: completed — {"blake3": "ff7f363d0a29c0258459953414f932aadb5c8bf5a9048130de0245cc632c9d61", "file": "...\05cbcdba-848d-485d-a34b-2f448158f1ae.mp4"}
19 exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) Item do Imgur não encontrado (apagado, privado ou endereço errado)
```

## Testes

- Sem rede (`crates/savor-testkit/tests/imgur_extractor_test.rs`, 36 testes): rotas, metatags,
  `postDataJSON`, embed do álbum, ordem do autor, GIF → MP4 + GIF, imagem original sem `?fb`,
  esqueleto de item inexistente, mídia fora do CDN recusada, DRM sintético código 5, adulto
  sintético código 4, matriz HTTP (404, 410, 429 com `Retry-After` em segundos, em data e
  inseguro, 500, 503, 418, 401, 403, `/signin`), galeria → álbum → item (no máximo 3 páginas),
  cookies só em `imgur.com`, recusa com cookies → UMA nova tentativa sem cookies e aviso, cookies
  recusados não voltam na mesma resolução, nada de segredo no recurso, link `i.imgur.com` de
  imagem que existe sai no original e de imagem apagada dá código 6.
- CLI (`crates/savor-cli/tests/cli_tests.rs`): `extractor list/health/show` com `imgur`, perfil e
  tags código 2, `--cookies` inexistente/malformado código 4 sem vazar.
- Ao vivo (`cargo test --workspace --locked -- --ignored imgur`), 7 testes:
  `imgur_live_image_original_download`, `imgur_live_gif_as_mp4_download`,
  `imgur_live_gallery_post_download`, `imgur_live_album_embed_download`,
  `imgur_live_refused_routes_and_not_found`, `imgur_live_cdn_links_go_through_the_extractor`
  (casos 17 a 19) e `imgur_live_fake_cookies_download` (cookies
  inventados do Imgur e de outro site: mesmo arquivo, nenhum valor no recurso, no plano, no
  plano redigido nem no SQLite/`-wal`/`-shm`).

## O que não foi provado

- Login com conta real (nenhuma conta usada); cookies só inventados.
- Conteúdo adulto que exige login e DRM: só com casos sintéticos (nada medido ao vivo).
- Largura e altura da imagem avulsa nos metadados (a página não traz; o arquivo baixado é o original).
- Álbum grande: o embed trouxe todos os itens nos álbuns medidos (2 e 12). Se o embed listar
  menos itens que o `count`, o recurso sai com o aviso `album_incomplete_warning`.
- Perfil e listas de tag/tópico/subreddit (recusados com código 2).
- Comparação com o executável do juiz `yt-dlp` (bloqueado); a comparação foi com o CDN direto.
