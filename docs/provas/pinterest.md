# Prova de Download Real — Pinterest (`S0180`)

- **Data:** 2026-11-30
- **Quem fez:** Claude, por ordem do dono do projeto (sessões paralelas Pinterest / Twitch / Vimeo).
- **Escopo:** download real pela CLI do Savor:
  - pin de imagem (original);
  - pin de vídeo (MP4 com som);
  - story pin de uma página (vídeo e imagem) e de várias páginas (galeria);
  - link curto `pin.it`;
  - recusas (vídeo de outro site, board, perfil) e pin inexistente.

  Cookies, matriz completa de erros, canary, `health.json` e estado `stable` pertencem à `S0181`.
- **Extrator:** `pinterest`, ligado em `crates/savor-core/src/execution.rs`, em `resolve_resource` e
  em `online_descriptors`.
- **Juiz:** `yt-dlp 2026.11.23` (`yt-dlp.exe`), usado só para comparar, fora do Savor.

## Condições de rede (registro obrigatório)

1. **Sem login, sem cookie, `User-Agent: Savor/1.0`.** A página pública do pin abre (HTTP 200).
   Nenhum User-Agent de navegador, cabeçalho interno ou conta foi usado.
2. **A API que o yt-dlp usa (`resource/PinResource/get`) não é usada.** Sem o cabeçalho interno
   `X-Pinterest-PWS-Handler`, ela responde 403 "Invalid Resource Request". Mandar esse cabeçalho
   seria se passar pelo site; o Savor lê a página pública no lugar.
3. **O CDN (`i.pinimg.com`, `v1.pinimg.com`) entrega sem cookie**, com `Savor/1.0`.
4. **A página vem de três formas** (medido em 30/11/2026):
   - com `curl`, 20 pedidos ao mesmo pin de vídeo: 18 na forma principal, 2 na forma "redux";
   - com a CLI do Savor, 180 pedidos (60 em cada um de 3 pins): 6 com **muro de login**
     (`AuthGateBlocked`, código `4`) e 1 com **erro interno do site** (`INTERNAL GRAPHQL ERROR`,
     código `6`); os outros 173 abriram (ou deram "não encontrado" no pin inexistente).
   - O Savor **não repete** o pedido para driblar o muro de login. Na tabela abaixo, quando o muro
     apareceu, o comando foi rodado de novo à mão (anotado na coluna "Tentativas").

## Resumo

| Caso | Endereço público | Resultado (`ffprobe`) | Duração | Tamanho (bytes) | SHA-256 | Tentativas |
|---|---|---|---|---|---|---|
| 1. Pin de imagem | `https://www.pinterest.com/pin/463237511682560904/` | JPEG `960x960` (original) | — | 138232 | `816eb05dc66cc0f74d5de9e2b61e79265acc9765ddc3a0e22caaa81ebea8aac7` | 1 |
| 2. Pin de vídeo | `https://www.pinterest.com/pin/664281013778109217/` | `1080x1920` `h264` 2.447 kbps + `aac` 44,1 kHz 96 kbps | 57,70 s | 18403864 | `9d8a2a12434a33648738bbf612c9fe665666abb16b180aca2be612383635815e` | 2 (1ª: "sem os dados do pin", código 6) |
| 3. Story pin, 1 vídeo | `https://www.pinterest.com/pin/1084663891475263837/` | `640x1138` `h264` + `aac` 44,1 kHz | 14,90 s | 4221910 | `11f44ce3e48ed1bcde64f1b888e9884b7dce0e6b36a079c41bbb5f6cc037164f` | 1 |
| 4. Story pin, 5 páginas | `https://www.pinterest.com/pin/299559812728280266/` | 5 vídeos `720x1280` `h264` + `aac` | 4,7 / 2,7 / 2,7 / 11,1 / 18,5 s | 364020 a 4564941 | ver §4 | 1 |
| 5. Story pin, 1 imagem | `https://www.pinterest.com/pin/1078189967040621445/` | JPEG `736x736` (o original do pin é 736x736) | — | 107355 | `18e3ed6567fe1fb6fb2da33d89be77c5a4ac07f03efa89d57b8201e26045b67f` | 1 |
| 6. Link curto | `https://pin.it/5xT3Kd2` (vai ao pin `743797694707962926`) | PNG `600x1200` (original) | — | 1126504 | `e36c70d99e4e206a0b9f95e7803464b9f665d4429de9732fde98824be6fed780` | 1 |
| 7. Pin com vídeo do Vimeo | `https://www.pinterest.ca/pin/441282463481903715/` | recusado, código `2` | — | — | — | 1 |
| 8. Board | `https://www.pinterest.ca/mashal0407/cool-diys/` | recusado, código `2` | — | — | — | 1 |
| 9. Perfil | `https://www.pinterest.com/nasa/` | recusado, código `2` | — | — | — | 1 |
| 10. Pin inexistente | `https://www.pinterest.com/pin/1/` | `ExtractionFailed`, código `6` | — | — | — | 2 (1ª: "sem os dados do pin", código 6) |
| 11. Slug + domínio regional | `https://br.pinterest.com/pin/spiral-galaxy-astronomy-picture-of-the-day--463237511682560904/` | igual ao caso 1 (mesmo SHA-256) | — | 138232 | `816eb05dc66cc0f74d5de9e2b61e79265acc9765ddc3a0e22caaa81ebea8aac7` | 1 |

O MP4 do caso 2 é byte a byte o arquivo `v720P` do JSON (mesmo tamanho e SHA-256 baixando com
`curl` direto do CDN).

## Comparação com o juiz (`yt-dlp 2026.11.23`)

| Caso | Juiz | Savor |
|---|---|---|
| 1, 6 | "No video formats found" (o juiz não baixa imagem de pin) | original `960x960` / `600x1200` |
| 2 | `-F` lista `V_720P` `1080x1920` (melhor) e HLS até `720x1280`; numa 2ª rodada, 403 na API | `V_720P` `1080x1920` + `aac` |
| 3 | `V_HLSV3_MOBILE-1374`, `640x1136` (HLS) | MP4 `v720P` `640x1138` (mesma resolução, arquivo direto) |
| 4 | só a 1ª página: `V_HLSV3_MOBILE-2611`, `720x1280` | as 5 páginas, `720x1280` cada |
| 7 | segue para o Vimeo | recusa com o endereço do Vimeo (o extrator do Vimeo é outro item) |

## Comandos (Windows, PowerShell)

```powershell
target\debug\savor-cli.exe download <url> -o <pasta temporária>\<caso>
```

Saídas da CLI (exit code `0`; o nome do arquivo é o id do job):

```text
1  30d7392d-...: completed — {"blake3": "a78828754d54e8d6bdd924aa13a560e845a728643e721e083a0e2e046fdc694c", "file": "...\30d7392d-413b-44bb-a99c-d3433dd717a2.jpg"}
2  5f6388f3-...: completed — {"blake3": "56da352c735bb9b5352e2606acaaf57818972d880f2a66e95f3c0dc3050e1bc2", "file": "...\5f6388f3-290a-40c7-8ed5-5a15d5b93d3d.mp4"}
3  3ba534a7-...: completed — {"blake3": "4cd17df0ab1af652f4c74066b7e80f0800594e7aaa8fe8dc7c830c47929b58ed", "file": "...\3ba534a7-4b26-4ed1-a5ee-539f16d9e1c9.mp4"}
4  5 arquivos mp4 (um job por página); ver §4
5  470c03e6-...: completed — {"blake3": "f116d25710dbaf13eefd2ae8f34c35f0efa2ed1d72dbb74594468fc32bd814ac", "file": "...\470c03e6-67b1-46a5-9a00-cfd404aed994.jpg"}
6  4f8c450e-...: completed — {"blake3": "239e27786f8972037ece2eff4595298e55e950bf7dece600c3d073f0d807e90a", "file": "...\4f8c450e-b9c7-4077-a853-ceaf0d40a21c.png"}
11 96a01d35-...: completed — {"blake3": "a78828754d54e8d6bdd924aa13a560e845a728643e721e083a0e2e046fdc694c", "file": "...\96a01d35-f834-4d90-8086-666495f0002d.jpg"}
```

Recusas e erros (stderr):

```text
7  exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Este pin do Pinterest mostra um vídeo de outro site ainda não suportado aqui; baixe o endereço original: http://player.vimeo.com/video/111691128
8  exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Board do Pinterest ainda não suportado; use o endereço de um pin
9  exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Perfil do Pinterest ainda não suportado; use o endereço de um pin
10 exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) Pin do Pinterest não encontrado (apagado, privado ou endereço errado)
```

Muro de login e erro interno do site, quando aparecem:

```text
exit 4  Erro: [PINTEREST_LOGIN_WALL] (AUTH) O Pinterest pediu login para mostrar este pin (muro de login para visitante). Tente de novo mais tarde ou use --cookies com um arquivo Netscape de uma conta do Pinterest
exit 6  Erro: [PINTEREST_SITE_ERROR] (NETWORK) O Pinterest teve um erro interno ao montar a página do pin. Tente de novo mais tarde
```

Nos casos 2 e 10, a 1ª rodada saiu com "A página do Pinterest veio sem os dados do pin" (código 6),
antes de o erro interno do site ter mensagem própria. A página dessa rodada não foi guardada; a
forma "erro interno" foi capturada depois, na medição de 180 pedidos
(`fixtures/extractors/pinterest/graphql_error.html`).

## §4 Story pin de 5 páginas — os 5 arquivos, na ordem das páginas

| Página | Arquivo no CDN | Tamanho (bytes) | Duração | SHA-256 |
|---|---|---|---|---|
| 1 | `mc/720p/da/f8/70/daf870f8...mp4` | 1717378 | 4,73 s | `976dbd2936c674244191861e8786949d49d9edcc6541041073aed8027805a4c5` |
| 2 | `mc/720p/97/04/57/970457fb...mp4` | 832864 | 2,67 s | `05271e58a2c093abb8563220941217b3fe7b76bf3ac3102bd4fcd06ef17c76c7` |
| 3 | `mc/720p/d0/0a/92/d00a92eb...mp4` | 364020 | 2,73 s | `d257dd83600a8784acce4d6484032e7860ab03fa840aa50c8a67d2b6eabc12e0` |
| 4 | `mc/720p/6c/bd/33/6cbd335c...mp4` | 2549911 | 11,10 s | `a76e8644b13804e7512da5ab28ebcc6f168350803ba47ca5ec24ecfeda394c2c` |
| 5 | `mc/720p/09/0a/42/090a42a7...mp4` | 4564941 | 18,50 s | `0a376cde8611c90ef806507f82527544ff21f1e175005782b25b7f819382ad5f` |

Todos `720x1280` `h264` + `aac` 44,1 kHz.

## Testes ao vivo

```powershell
cargo test --workspace --locked -- --ignored pinterest
```

São estes cinco (sem cookies):

1. `pinterest_live_image_original_download` (JPEG `960x960`);
2. `pinterest_live_video_1080_download` (`1080x1920` `h264` + `aac`);
3. `pinterest_live_story_pages_download` (galeria de 5; a 1ª página baixa em `720x1280`);
4. `pinterest_live_short_link_download` (`pin.it` → PNG `600x1200`);
5. `pinterest_live_refused_routes` (Vimeo, board e perfil código `2`; pin inexistente código `6`).

Os testes repetem o pedido até 3 vezes **só** quando aparece o muro de login, e escrevem uma linha
quando isso acontece. O Savor em si não repete.

---

# §S0181 — Cookies, erros tipados, canary e estado `stable` (30/11/2026)

## Como o Pinterest trata cookies (medido)

- Com `_pinterest_sess` inventado (com ou sem `_auth=1` e `csrftoken`), o Pinterest responde
  **HTTP 200 com a página anônima**: `__PWS_DATA__.context.is_authenticated` = `false`, e manda
  `Set-Cookie: _auth=0`. Não há 401/403 nem ida para `/login` em pin público.
- O Savor trata isso como "recusa silenciosa": não faz novo pedido (a página já é a anônima) e avisa
  com `cookies_expired_warning`.
- A recusa explícita (401/403, `/login`) faz UMA nova tentativa sem cookies. Ela só foi provada nos
  testes sem rede (nenhuma conta real foi usada).

## CLI com cookies INVENTADOS (Windows, PowerShell)

Arquivo Netscape temporário, fora do repositório, com `_pinterest_sess`, `_auth=1` e `csrftoken`
inventados (valores começando com `inventado_`).

```powershell
target\debug\savor-cli.exe download https://www.pinterest.com/pin/463237511682560904/ --cookies <cookies inventados> -o <pasta temporária>\c1
```

```text
exit 0
a08f5161-...: completed — {"blake3": "a78828754d54e8d6bdd924aa13a560e845a728643e721e083a0e2e046fdc694c", ...}
Aviso: os cookies do Pinterest foram recusados (sessão vencida ou inválida); baixado sem login. Exporte os cookies de novo.
```

- Arquivo: 138232 bytes, SHA-256
  `816eb05dc66cc0f74d5de9e2b61e79265acc9765ddc3a0e22caaa81ebea8aac7` (igual ao caso 1 sem cookies).
- Valores `inventado_` na pasta de saída: **0**.

```powershell
target\debug\savor-cli.exe download https://www.pinterest.com/pin/664281013778109217/ --cookies <cookies inventados> --dry-run --json
```

- `exit 0`, mesmo aviso no stderr; valores `inventado_` no JSON do plano: **0**.

## `--cookies` inexistente e malformado

```text
exit 4  Erro: [COOKIES_FILE_UNREADABLE] (AUTH) Falha ao ler arquivo de cookies Netscape: O sistema não pode encontrar o arquivo especificado. (os error 2)
exit 4  Erro: [COOKIES_FILE_INVALID] (AUTH) Arquivo de cookies Netscape inválido: [AUTH_NETSCAPE_INVALID_LINE] (AUTH) Linha 1: formato Netscape inválido. Esperados 7 campos separados por TAB, encontrados 5
```

O valor do cookie malformado (`SEGREDO_...`) não aparece na saída (0 ocorrências).

## Canary e health

```text
savor-cli extractor show pinterest
{"canary_url":"https://www.pinterest.com/pin/463237511682560904/","id":"pinterest","name":"Pinterest Extractor","state":"stable", ...}

savor-cli extractor health
  pinterest: stable (verificado em 2026-11-30)
```

## Testes

- Sem rede (`crates/savor-testkit/tests/pinterest_extractor_test.rs`): cookie só no pedido da
  página (nunca no `pin.it`), sessão válida sem aviso, recusa silenciosa com aviso e sem novo
  pedido, cookies sem sessão sem aviso, recusa explícita (403, 401, `/login`) com UMA nova tentativa
  sem cookies, recusa dupla código 4 sem segredo (2 pedidos no máximo), muro de login com cookies
  recusados código 4, e a matriz de erros (`404`, `410`, `429` com `Retry-After` em segundos, em data
  e com texto inseguro, `500/502/503`, `418`, `401/403`/`/login` sem cookies, corpo vazio, bloco
  quebrado, DRM sintético código 5, rotas recusadas código 2).
- Ao vivo: `pinterest_live_fake_cookies_download` (cookies inventados do Pinterest e de outro site:
  aviso presente, mesmo original de 138232 bytes, nenhum valor no recurso, no plano, no plano
  redigido nem no SQLite/`-wal`/`-shm`). Total `--ignored pinterest`: 6 testes.

## Não provado

- Login com conta real (nenhuma conta usada).
- Recusa explícita da sessão ao vivo (o Pinterest não recusou de forma explícita nos pins públicos).
