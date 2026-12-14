# Prova de Download Real — Flickr (`S0291`)

- **Data:** 2026-11-30 (downloads às 23:05 e 23:11 UTC)
- **Quem fez:** Claude, numa sessão paralela aberta pela sessão principal, por ordem do dono do
  projeto (sessões paralelas Matriz / Flickr / Imgur).
- **Escopo:** download real pela CLI do Savor de foto pública com original, foto sem original,
  vídeo público, link curto, recusas (álbum, perfil, grupo), foto privada, id inexistente, link
  curto inválido, cookies inventados e `--cookies` inexistente/malformado.
- **Extrator:** `flickr`, ligado em `crates/savor-core/src/execution.rs`, em `resolve_resource` e em
  `online_descriptors`.
- **Juiz:** `yt-dlp 2026.11.23` (fora do Savor, nunca chamado por ele). Ele usa a API REST do
  Flickr com a chave (`site_key`) do site web e **só baixa vídeo**: na foto do caso 1 responde
  `ERROR: [Flickr] 10626286664: not a video`. No vídeo do caso 3, o arquivo `1080p` do juiz tem o
  **mesmo SHA-256** do Savor.

## Condições de rede (registro obrigatório)

1. **Sem login, sem cookie, `User-Agent: Savor/1.0`.** As páginas públicas abrem (HTTP 200).
   Nenhum User-Agent de navegador, nenhum desafio anti-robô.
2. **Sem a API REST e sem a chave do site.** A página da foto traz os dados em `modelExport`
   (JSON). No vídeo, a página aponta o player público (`twitter:player` =
   `https://embedr.flickr.com/photos/<id>`), que lista as versões como links do próprio site
   (`/photos/<dono>/<id>/play/<tipo>/<segredo>/`). Nenhum JavaScript do site é executado.
3. **O link `/play/` responde 302** para o MP4 assinado em `live.staticflickr.com/video/...`. O CDN
   entrega imagem e vídeo sem cookie e sem `Referer`.
4. **O original só existe quando o dono permite.** Sem permissão, a página lista até o maior tamanho
   liberado (2K, 4K, 6K...), e o Savor baixa esse.
5. **Sem DRM.**

## Resumo

| Caso | Endereço público | Resultado (`ffprobe`) | Tamanho (bytes) | SHA-256 | Exit |
|---|---|---|---|---|---|
| 1. Foto com original | `https://www.flickr.com/photos/forestwander-nature-pictures/10626286664/` | JPEG `5616x3744` (original, CC BY-SA) | 6917843 | `4f33ae6e652cdfb5e27f65f0015aad24e81147e81d5716afaf46c2d8dacad427` | 0 |
| 2. Foto sem original | `https://www.flickr.com/photos/davelawler/55676805777/` | JPEG `2048x1363` (o maior liberado) | 179023 | `b358c53bd63ab0e4e7d905be42fc00b83bd023c1e5183fe6c7de895b12a90925` | 0 |
| 3. Vídeo | `https://www.flickr.com/photos/ian_d/21445515233/` | `1920x1080` `h264` 4.215 kbps + `aac` 44,1 kHz estéreo 131 kbps, 10,02 s (CC BY) | 5429312 | `c291978c93274e71b62f23f6e6cc2fe704079aa176dac5f464ec5f1a3ebd4ed7` | 0 |
| 4. Link curto | `https://flic.kr/p/2sQ3ssg` (vai à foto `55677639531`) | JPEG `4883x3255` (original) | 10447008 | `ed864a950934b2f58c40e0a340e91f60dbfd365989338f22c2dde3b0596e120a` | 0 |
| 5. Álbum | `https://www.flickr.com/photos/andreasfery/albums` | recusado | — | — | 2 |
| 6. Álbum por link curto | `https://flic.kr/s/aHsmP3x5Ux` | recusado | — | — | 2 |
| 7. Perfil | `https://www.flickr.com/photos/andreasfery/` | recusado | — | — | 2 |
| 8. Grupo | `https://www.flickr.com/groups/flickrfriday/` | recusado | — | — | 2 |
| 9. Foto privada por link curto | `https://flic.kr/p/2rWXxwD` | login exigido | — | — | 4 |
| 10. Id inexistente | `https://www.flickr.com/photos/andreasfery/99999999999/` | "não encontrada" (HTTP 404) | — | — | 6 |
| 11. Link curto inválido | `https://flic.kr/p/zzzzzzzzzzzz` | "Link curto" | — | — | 6 |

Conferências:

- Caso 1: mesmo SHA-256 do arquivo `https://live.staticflickr.com/7291/10626286664_5a05727a3b_o.jpg`
  baixado com `curl` direto do CDN.
- Caso 3: mesmo SHA-256 e tamanho do `yt-dlp -f 1080p` (5429312 bytes). O juiz lista as mesmas
  versões (`360p`, `720p`, `1080p`) mais uma lista HLS.
- Caso 4: mesmo tamanho do original no CDN (`55677639531_9b0af2d205_o.jpg`, 10447008 bytes).

## Comandos (Windows, Git Bash; mesma linha no PowerShell)

```powershell
target\debug\savor-cli.exe download <url> -o <pasta temporária>\<caso>
```

Saídas da CLI (o nome do arquivo é o id do job):

```text
1  39dc79b5-...: completed — {"blake3": "e7c564d6dfaf35f0129d90fc22dd3ecc3afb69acbcaf38b4132dde4d3a4388eb", "file": "...\39dc79b5-900f-4371-bf59-e8992542d726.jpg"}
2  2e300c4c-...: completed — {"blake3": "d62f61d0253e50a5da04c79b5ca0391d328705bea9ddcf451868ce67de3ddee0", "file": "...\2e300c4c-a8aa-407e-9e91-b77536216535.jpg"}
3  ab4d54a1-...: completed — {"blake3": "1210355c0b544be87eb4aeec7adec742e74980dec0e8288f5e4be46a5c2b26b2", "file": "...\ab4d54a1-a7d5-419a-ab0e-03a6a3594eca.mp4"}
4  153efd48-...: completed — {"blake3": "251df8df5f9d688d460df0d2becb22ea5dd079338558696d36cd83c312ad3809", "file": "...\153efd48-4af5-45c1-9e5b-a3dee73ac3a3.jpg"}
```

Recusas e erros (stderr):

```text
5  exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Álbum do Flickr ainda não suportado; use o endereço de uma foto ou vídeo
6  exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Álbum do Flickr ainda não suportado; use o endereço de uma foto ou vídeo
7  exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Perfil do Flickr ainda não suportado; use o endereço de uma foto ou vídeo
8  exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Grupo do Flickr ainda não suportado; use o endereço de uma foto ou vídeo
9  exit 4  Erro: [EXTRACT_AUTH_REQUIRED] (AUTH) Este link curto do Flickr leva a uma foto privada ou que exige login. Com --cookies, use o endereço completo da foto (www.flickr.com/photos/...)
10 exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) Foto do Flickr não encontrada (apagada, privada ou endereço errado)
11 exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) Link curto do Flickr inválido ou vencido (não leva a nenhuma foto)
```

## Como o site responde (medido em 30/11/2026, `curl` com `Savor/1.0`, sem cookie)

- `www.flickr.com/photos/<dono>/<id>/` (e `flickr.com`, `m.flickr.com`, com `/in/...` ou
  `/sizes/o/`): HTTP 200 com `modelExport: {...}` no `<script class='modelExport'>`. Em
  `photo-models[0].data`: `id`, `title`, `license`, `owner`, `sizes` (cada tamanho com `url`,
  `width`, `height`), `oWidth`/`oHeight`, `mediaType: "video"` nos vídeos. `root.auth =
  {"signedIn":false,...}` sem login.
- O tamanho `o` (original) só aparece em `sizes` quando o dono permite baixar. Foto
  `55676805777`: `sizes` para em `k` (2048) e `upgradeSizes` traz `h, k, 3k, 4k, o`; a página
  anuncia `oWidth 4117` mas não entrega o arquivo. O player embutido mostra a mesma coisa.
- Vídeo: a página não traz o arquivo. `twitter:player` aponta `https://embedr.flickr.com/photos/<id>`,
  cujo `var photoSizes = [[...]]` lista as versões: `1080p`/`720p`/`360p`/`288p` (com largura e
  altura) nos vídeos novos; `appletv`/`700`/`iphone_wifi` (sem medidas) no vídeo de 2011
  `5645318632`. Nenhum dos 5 vídeos medidos listou `orig`.
- `/play/<tipo>/<segredo>/` → 302 para `live.staticflickr.com/video/<id>/<segredo>/<arquivo>.mp4?s=...`
  (assinatura com validade de ~22 h). `/play/orig/` → 404 quando não listado.
- `flic.kr/p/<código>` → 302 `photo.gne?short=` → 302 `photo.gne?rb=1&short=` → 302 página da foto.
  Código inválido → `/photos///` (página de explorar). Foto privada → `identity.flickr.com/login`.
  `flic.kr/s/<código>` → `short_urls.gne?photoset=` (álbum).
- Id inexistente na página: HTTP 404. Por `photo.gne?id=`: 200 em `/photos///`.
- O site grava cookies anônimos (`xb`, `ccc`, `localization`, `flrb*`, `flrtags`). O Savor não guarda
  nem devolve esses cookies.

## Cookies, erros tipados, canary e estado `stable`

### CLI com cookies INVENTADOS

Arquivo Netscape temporário, fora do repositório, com `cookie_session` e `cookie_accid` inventados
(valores começando com `inventado_`).

**Achado:** com essa sessão inválida, o Flickr responde 302 para `/siteauth/?redirect_url=<foto>`, e
o `/siteauth/` responde 302 de volta para a foto, sem fim (medido com `curl`, 4 saltos). O Savor não
guarda cookies entre saltos, então a primeira versão parou com `[REDIRECT_LIMIT] Too many redirects`
(código 6). Corrigido: com cookies, esse laço conta como recusa dos cookies → UMA nova tentativa sem
cookies e o aviso. Sem cookies, o mesmo laço continua sendo erro de rede, sem nova tentativa.

```powershell
target\debug\savor-cli.exe download https://www.flickr.com/photos/forestwander-nature-pictures/10626286664/ --cookies <cookies inventados> -o <pasta temporária>\c5
```

```text
exit 0
Aviso: os cookies do Flickr foram recusados (sessão vencida ou inválida); baixado sem login. Exporte os cookies de novo.
6d14b0df-...: completed — {"blake3": "e7c564d6dfaf35f0129d90fc22dd3ecc3afb69acbcaf38b4132dde4d3a4388eb", ...}
```

- Arquivo: SHA-256 `4f33ae6e652cdfb5e27f65f0015aad24e81147e81d5716afaf46c2d8dacad427` (igual ao
  caso 1 sem cookies). O vídeo do caso 3 com os mesmos cookies: mesmo SHA-256 do caso 3.
- Valores `inventado_` na pasta de saída: **0**.

```powershell
target\debug\savor-cli.exe download https://www.flickr.com/photos/ian_d/21445515233/ --cookies <cookies inventados> --dry-run --json
```

- `exit 0`, mesmo aviso no stderr; valores `inventado_` no JSON do plano: **0**; o formato escolhido
  é `https://www.flickr.com/photos/ian_d/21445515233/play/1080p/865c64b496/`, sem cabeçalho.

A recusa por 401/403 e pela página de login com cookies só foi provada nos testes sem rede (nenhuma
conta real foi usada).

### `--cookies` inexistente e malformado

```text
exit 4  Erro: [COOKIES_FILE_UNREADABLE] (AUTH) Falha ao ler arquivo de cookies Netscape: O sistema não pode encontrar o arquivo especificado. (os error 2)
exit 4  Erro: [COOKIES_FILE_INVALID] (AUTH) Arquivo de cookies Netscape inválido: [AUTH_NETSCAPE_INVALID_LINE] (AUTH) Linha 1: formato Netscape inválido. Esperados 7 campos separados por TAB, encontrados 5
```

O valor do cookie malformado (`SEGREDO_...`) não aparece na saída (0 ocorrências).

### Canary e health

```text
savor-cli extractor show flickr
{"canary_url":"https://www.flickr.com/photos/forestwander-nature-pictures/10626286664/","id":"flickr","name":"Flickr Extractor","state":"stable","supported_hosts":["flickr.com","www.flickr.com","m.flickr.com","flic.kr"],"version":"1.0.0"}

savor-cli extractor health
  flickr: stable (verificado em 2026-11-30)
```

## Testes

- Sem rede (`crates/savor-testkit/tests/flickr_extractor_test.rs`, 28 testes): rotas, leitor do
  `modelExport` e do `root.auth`, foto com original (escolhe `o`), foto sem original (escolhe o
  maior), vídeo (escolhe `1080p` do player), endereço do player lido da página, links `/play/` de
  outro host/id/esquema/com consulta ignorados, vídeo antigo sem medidas (`appletv` vence), outro id
  e página sem dados, DRM sintético código 5, URL fora do CDN ignorada, resolução (um pedido para
  foto, dois para vídeo), erros do player, link curto (segue os 302; inválido, privado → código 4,
  álbum, fora do Flickr, 404, 429), matriz de erros (`404`, `410`, `/photos///`, `429` com
  `Retry-After` em segundos, em data e com texto inseguro, `500/502/503`, `418`, `401/403`/login sem
  cookies, corpo vazio, foto ausente), rotas recusadas sem rede, e cookies (só nas páginas, nunca no
  link curto; sessão ignorada com aviso e sem novo pedido, player sem cookie; cookies anônimos do
  site sem aviso; recusa explícita com UMA nova tentativa sem cookies; laço `/siteauth/` com cookies
  → UMA nova tentativa; laço sem cookies → erro de rede sem repetição; recusa dupla código 4 sem
  segredo; recusa seguida de 429 mantém o 429).
- CLI (`crates/savor-cli/tests/cli_tests.rs`): `extractor list/health/show` com `flickr`, rotas
  recusadas código 2, `--cookies` inexistente/malformado código 4 sem vazar.
- Ao vivo (`cargo test --workspace --locked -- --ignored flickr`), 5 testes, todos `ok`:
  1. `flickr_live_photo_original_download` (caso 1, mesmo SHA-256);
  2. `flickr_live_photo_without_original_download` (caso 2, `2048x1363`);
  3. `flickr_live_video_1080p_download` (caso 3, mesmo SHA-256);
  4. `flickr_live_short_link_refused_routes_and_errors` (casos 4 a 11);
  5. `flickr_live_fake_cookies_download` (cookies inventados do Flickr e de outro site: aviso
     presente, mesmo arquivo, nenhum valor no recurso, no plano, no plano redigido nem no
     SQLite/`-wal`/`-shm`).

## O que não foi provado

- Login com conta real (nenhuma conta usada). Atenção: o laço `/siteauth/` medido com cookies
  inventados pode acontecer também com uma sessão real, porque o Savor não guarda os cookies que o
  Flickr grava no meio dos saltos. Se acontecer, o Savor baixa sem login, com o aviso.
- A versão `orig` de vídeo (nunca listada nos 5 vídeos medidos).
- Álbum, galeria, perfil, favoritos e grupo: recusados com código 2.
- Link curto de foto privada com `--cookies`: continua código 4 (o cookie não vai para `flic.kr`).
