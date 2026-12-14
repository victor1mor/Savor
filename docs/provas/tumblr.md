# Prova de Download Real — Tumblr (`S0324`)

## Verificação de 14/12/2026

A conexão das três páginas de referência foi encerrada antes da resposta HTTP com a negociação padrão.
Com TLS 1.3 no host `www.tumblr.com`, as três páginas redirecionaram uma vez e responderam HTTP 200.
Os seis testes ao vivo passaram, incluindo vídeo, imagem, galerias e recusas.
A validação de certificados, a validação de destino por redirecionamento e o agente do Savor permanecem ativos.

## Registro anterior


- **Data:** 2026-12-01 (downloads pela CLI às 15:01 UTC).
- **Quem fez:** Claude, numa sessão paralela aberta pela sessão principal, por ordem do dono do
  projeto (sessões paralelas Giphy / Tumblr / Dropbox).
- **Escopo:** download real pela CLI do Savor de vídeo, imagem, post com várias mídias e reblog;
  endereço do blog (`<blog>.tumblr.com/post/<id>`) e endereço novo (`www.tumblr.com/<blog>/<id>`);
  vídeo de outro site; post e blog inexistentes; blog só com conta; rotas recusadas; cookies
  inventados; `--cookies` inexistente/malformado.
- **Extrator:** `tumblr`, ligado em `crates/savor-core/src/execution.rs`, em `resolve_resource` e
  em `online_descriptors`.
- **Juiz:** o extrator do `yt-dlp 2026.11.23` (`yt_dlp/extractor/tumblr.py`, Unlicense) foi lido para
  estudo. O executável do juiz **rodou e falhou**: `HTTP Error 403: Forbidden` nos dois formatos de
  endereço (ele sempre pede `http://<blog>.tumblr.com/post/<id>`, que agora tem desafio anti-robô).
  A comparação foi feita baixando os mesmos arquivos com `curl` direto do CDN.

## Decisão: sem a API, sem chave, sem User-Agent de navegador

O yt-dlp pede a página de login para ler o `API_TOKEN` do app web e chama
`/api/v2/blog/<blog>/posts/<id>/permalink` com ele (se apresenta como o cliente do site); a página
do post ele pede com o `User-Agent` do WhatsApp.

O Savor **não usa nada disso**. Lê só a página pública do post, que o Tumblr entrega a qualquer
visitante com `User-Agent: Savor/1.0`:

| Página lida | O que ela traz |
|---|---|
| `https://www.tumblr.com/<blog>/<id>` | `<script type="application/json" id="___INITIAL_STATE___">`: o post no formato NPF (`content`, `trail`, `layout`), `isLoggedIn`, `postPermalinkIsMissing` |

Não houve o que perguntar ao dono sobre chave, User-Agent de navegador ou conta: nada disso foi usado.

**Ponto para o dono saber (desafio anti-robô):** o endereço do blog `<blog>.tumblr.com/post/<id>`
responde 403 com um desafio em JavaScript ("Checking your browser", prova de trabalho). O Savor
**não resolve** o desafio e **não pede** essa página. Lê o mesmo post em `www.tumblr.com/<blog>/<id>`,
que é o endereço canônico que o próprio Tumblr declara no post (`canonicalUrl` e `og:url`) e que abre
sem desafio. Se um dia a página canônica também vier com o desafio, o Savor para com erro.

## Condições de rede (registro obrigatório)

1. **A partir do Brasil, sem login, sem cookie, `User-Agent: Savor/1.0`.**
2. **`<blog>.tumblr.com/post/<id>`:** 403 com o desafio (1.762 bytes), também com o `User-Agent` do
   WhatsApp do yt-dlp. `tmblr.co/<código>` leva para esse endereço.
3. **`www.tumblr.com/<blog>/<id>`:** 200 (ou 301 para o endereço com o título, depois 200), ~120 KB.
4. **Post inexistente** (`/nasa/1`): 200 com `PeeprRoute.postPermalinkIsMissing: true`.
   **Blog inexistente:** 404. **Blog só com conta** (`bartlebyshop`): 302 para
   `/login_required/bartlebyshop`. **Painel:** 302 para `/login`.
5. **CDN `*.media.tumblr.com`:** com `Accept: */*` (ou sem `Accept`) entrega `.pnj` como JPEG e `.gifv`
   como GIF; com `Accept: text/html` entrega uma página HTML.
6. **Qualidade:** o NPF traz a medida do envio, não a do arquivo (vídeo da prova: NPF `1920x1080`,
   arquivo `_720.mp4` com `1280x720`). O CDN tem um arquivo maior sem sufixo
   (`tumblr_qfbsolGm3H1r8hd26.mp4`, `1920x1080`, 2.913.103 bytes) e o `.png` original das imagens
   `.pnj`, mas **nenhuma página pública aponta** esses endereços (o player embutido diz
   `"hdUrl": false`). O Savor não os monta.
7. **Cookies inventados** (`sid`, `pfg`): a página volta pública, com `isLoggedIn: false`.
8. **Sem DRM** e **nenhum post sensível** em nada medido (81 posts vistos, todos `classification:
   "clean"`).

## Resumo

| Caso | Endereço público | Resultado (`ffprobe`) | Tamanho (bytes) | SHA-256 | Exit |
|---|---|---|---|---|---|
| 1. Vídeo (endereço do blog) | `https://maskofthedragon.tumblr.com/post/626907179849564160` | `h264` `1280x720` + `aac` | 1428784 | `ae58a62d37c36c4129eb00e6186c098cbd174a4f9b6399510e89dba11b23ff75` | 0 |
| 2. Imagem | `https://www.tumblr.com/nasa/828471464226406400` | JPEG `2048x2048` | 2628845 | `ad32a49a33513460274323351708fb35a9efe7999e663c571dc76dec550e2f0e` | 0 |
| 3. Vídeo + GIF + foto | `https://www.tumblr.com/nasa/830641383076446208` | 3 arquivos na ordem do post | ver abaixo | ver abaixo | 0 |
| 4. Reblog com 4 imagens | `https://www.tumblr.com/staff/818408523445731328` | 4 JPEG (de `.pnj`), mídias do post original de `engineering` | ver abaixo | ver abaixo | 0 |
| 5. GIF + 4 imagens `.pnj` | `https://www.tumblr.com/nasa/827389442508685312` | 1 GIF + 4 JPEG `1280x853` | ver abaixo | ver abaixo | 0 |
| 6. Só vídeo do YouTube | `https://www.tumblr.com/nasa/828110959105245184` | recusado, com o endereço do YouTube | — | — | 2 |
| 7. Post inexistente | `https://www.tumblr.com/nasa/1` | "não encontrado" | — | — | 6 |
| 8. Blog inexistente | `https://www.tumblr.com/thisblogdoesnotexist-zz9q/828471464226406400` | "não encontrado" (404) | — | — | 6 |
| 9. Blog só com conta | `https://www.tumblr.com/bartlebyshop/180294460076` | "exige login" (`/login_required`) | — | — | 4 |
| 10. Blog inteiro | `https://www.tumblr.com/nasa` | recusado | — | — | 2 |
| 11. Tag | `https://www.tumblr.com/tagged/space` | recusado | — | — | 2 |
| 12. Busca | `https://www.tumblr.com/search/space` | recusado | — | — | 2 |
| 13. Painel | `https://www.tumblr.com/dashboard` | recusado | — | — | 2 |
| 14. Cookies inventados | caso 1 (`www`) + `--cookies` | igual ao caso 1, com aviso | 1428784 | `ae58a62d37c36c4129eb00e6186c098cbd174a4f9b6399510e89dba11b23ff75` (igual) | 0 |
| 15. Cookies inventados, `--dry-run --json` | caso 3 + `--cookies` | plano sem nenhum valor de cookie (0 ocorrências) | — | — | 0 |
| 16. `--cookies` inexistente | caso 1 | `COOKIES_FILE_UNREADABLE` | — | — | 4 |
| 17. `--cookies` malformado | caso 1 | `COOKIES_FILE_INVALID`, sem o valor na saída (0 ocorrências) | — | — | 4 |

### Arquivos das galerias (na ordem do post) — todos idênticos ao CDN

Cada arquivo foi baixado de novo com `curl -A "Savor/1.0" -H "Accept: */*" <endereço do CDN>` (o
endereço que a página lista); tamanho e SHA-256 iguais aos do Savor, na mesma ordem.

| Caso | Item | `ffprobe` | Bytes | SHA-256 |
|---|---|---|---|---|
| 3 | 1 vídeo (`/s720/...mov`) | `h264` `2200x720`, sem áudio na origem | 1905089 | `99105a492ac8623187b8262d3d3d6d5c2f499f50e261d79388567b414cce34e9` |
| 3 | 2 GIF (`.gifv`) | `gif` `540x303` | 4588736 | `664423dbc8cfb7583606ee9e666dae7e513df119aa3b74537585c9421acba26b` |
| 3 | 3 foto | JPEG `2048x1367` | 655404 | `5e877c8eeafb44aed89bf86f231aca43c06cd8a503b65577c3ff31bf762d464c` |
| 4 | 1 | JPEG `1030x1506` | 208405 | `66b35c964986fa4fa5083766d5e01da10154f322670c9dfc07c604e5ac8a3581` |
| 4 | 2 | JPEG `602x1047` | 144369 | `719c271903235e6b42f72ed9203599b32ad3ea4a77f0ad3b13311b364fb835a0` |
| 4 | 3 | JPEG `712x256` | 30115 | `3b744fa7ea9fd218e4ab283365bd29d7b8b19a2fe079bd9e361fe1f8d13504b5` |
| 4 | 4 | JPEG `628x174` | 21644 | `1265331c37a815591192c34b12b481b784e587d688e9f3bf109f870e5ec630cf` |
| 5 | 1 GIF | `gif` `540x360` | 576367 | `14b2fa6bb7a8dffe0c0999d4e4ba4ca730ad78b5f5722a5294523a447497346b` |
| 5 | 2 | JPEG `1280x853` | 261445 | `91ae9ba3f459647edb8f581a97dad8b2e21c4022d96c9feab849673d85bb9d38` |
| 5 | 3 | JPEG `1280x853` | 246430 | `26b73aee667606da27deb0ad2af56d36f6c1133c09d3f0a1228a8dae1fbf6a07` |
| 5 | 4 | JPEG `1280x853` | 160299 | `648337a8f968fb89527ebb65c4e513c79eae5e3585d90eac94347fd80247c1a2` |
| 5 | 5 | JPEG `1280x853` | 225806 | `717ab78cd86aff057ba8c5e56103b837fb2612a301129201c068a4cc4569db8a` |

No caso 3, o vídeo também lista o `url` do bloco (`.mov` sem `s720`, medido `1466x480`, 1.029.029
bytes) como segunda opção; o Savor escolhe o maior.

## Comandos (Windows, Git Bash; mesma linha no PowerShell)

```powershell
target\debug\savor-cli.exe download <url> -o <pasta temporária>\c<caso>
target\debug\savor-cli.exe download https://www.tumblr.com/maskofthedragon/626907179849564160 --cookies <pasta>\cookies_inventados.txt -o <pasta>\c14
target\debug\savor-cli.exe download https://www.tumblr.com/nasa/830641383076446208 --cookies <pasta>\cookies_inventados.txt --dry-run --json -o <pasta>\c15
```

Saídas da CLI (o nome do arquivo é o id do job):

```text
1  b56533de-...: completed — {"blake3": "8de9117ba961df017ddf5056305f18fe9d4e52289bb6c63ae39dd5c0b6ab53d6", "file": "...\c1\b56533de-944b-4bb3-9101-d7610cf7234f.mp4"}
2  27b005d7-...: completed — {"blake3": "59418462c4de4af194800c1bef17df1c7b932207afe4d9ff5bf981f17da961d6", "file": "...\c2\27b005d7-c2c8-4c86-86da-fb45f79053d1.jpg"}
3  3 x completed (20420b78-....mp4, 9c94a667-....gif, ffc7a396-....jpg)
4  4 x completed (669ae6a3-..., 757474fd-..., 5af51b3a-..., 2da4e574-...; .jpg)
5  5 x completed (d6f8b4ea-....gif, e9d57b54-..., d4d67f84-..., 968c7a4a-..., b341a28f-...; .jpg)
14 Aviso: os cookies do Tumblr foram recusados ou não abriram sessão (vencidos ou inválidos); baixado sem login. Exporte os cookies de novo.
   dfe8cd0c-...: completed — {"blake3": "8de9117ba961df017ddf5056305f18fe9d4e52289bb6c63ae39dd5c0b6ab53d6", "file": "...\c14\dfe8cd0c-e5bb-4abf-89a8-515970662d8f.mp4"}
```

Recusas e erros (stderr):

```text
6  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) O vídeo deste post do Tumblr está em outro site (youtube) e ainda não é baixado pelo Tumblr; use o endereço original: https://www.youtube.com/watch?v=H-ZGfW1EAXk
7  Erro: [EXTRACT_FAILED] (EXTRACT) Post do Tumblr não encontrado (apagado, blog inexistente ou endereço errado)
8  Erro: [EXTRACT_FAILED] (EXTRACT) Post do Tumblr não encontrado (apagado, blog inexistente ou endereço errado)
9  Erro: [EXTRACT_AUTH_REQUIRED] (AUTH) O Tumblr exige login para abrir este post (blog só para quem tem conta). Use --cookies com um arquivo Netscape de uma conta do Tumblr
10-13 Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Blog inteiro, tag, busca e painel do Tumblr ainda não suportados; use o endereço de um post (www.tumblr.com/<blog>/<id>)
16 Erro: [COOKIES_FILE_UNREADABLE] (AUTH) Falha ao ler arquivo de cookies Netscape: O sistema não pode encontrar o arquivo especificado. (os error 2)
17 Erro: [COOKIES_FILE_INVALID] (AUTH) Arquivo de cookies Netscape inválido: [AUTH_NETSCAPE_INVALID_LINE] (AUTH) Linha 1: formato Netscape inválido. Esperados 7 campos separados por TAB, encontrados 5
```

## Testes

- Sem rede (`crates/savor-testkit/tests/tumblr_extractor_test.rs`, 29 testes): rotas e recusas,
  leitura do estado, vídeo com a resolução real, maior variante da imagem, galeria mista na ordem,
  ordem do `layout`, `.pnj`/`.gifv`, reblog pelo `trail`, vídeo de outro site, post inexistente,
  desafio anti-robô, mídia fora do CDN ignorada; sintéticos de sensível (5 marcas, código 4 sem
  sessão, abre com sessão), DRM (código 5), post só com texto; rede simulada: o endereço do blog vira
  um único pedido à página canônica, matriz HTTP (404, 410, 429 com `Retry-After` em segundos, em
  data e com texto perigoso, 500, 503, 418, 401, 403, `/login_required`, `/safe-mode`, desafio,
  página sem estado), sem repetição; rotas recusadas sem rede; cookies só no pedido da página,
  sessão aceita sem aviso, sessão ignorada com aviso, recusa → UMA nova tentativa sem cookies, recusa
  dupla código 4 sem vazar, recusa + 429, desafio com cookies sem repetição.
- Ao vivo (`crates/savor/tests/integration.rs`, `cargo test --workspace --locked -- --ignored
  tumblr`, 6 testes): `tumblr_live_video_download`, `tumblr_live_image_download`,
  `tumblr_live_mixed_gallery_download`, `tumblr_live_reblog_gallery_download`,
  `tumblr_live_refused_routes_and_not_found`, `tumblr_live_fake_cookies_download` (cookies
  inventados: aviso, mesmo SHA-256, nenhum valor no recurso, plano, plano redigido ou SQLite).
- CLI (`crates/savor-cli/tests/cli_tests.rs`): `extractor list/health/show` com `tumblr`, rotas
  recusadas com código 2, `--cookies` inexistente/malformado com código 4 sem vazar.

## O que NÃO foi provado

- Login com conta real (nenhuma conta usada; só cookies inventados).
- Post sensível/adulto e DRM reais (só casos sintéticos; nenhum encontrado em público).
- Vídeo na versão maior sem sufixo e PNG original: existem no CDN, mas nenhuma página aponta; não
  usados (decisão do dono, se quiser).
- Áudio nativo do Tumblr, blog inteiro, tag, busca, painel e `tmblr.co`: não suportados.
- Medido só a partir do Brasil.
- Achado do motor (não do Tumblr, já registrado na S0194): a pasta `.savor-staging` fica na pasta de
  saída depois do sucesso.
