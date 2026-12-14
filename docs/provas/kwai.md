# Prova de Download Real — Kwai (`S0261`)

- **Data:** 2026-11-30 (downloads às 18:16 UTC)
- **Quem fez:** Claude, numa sessão paralela aberta pela sessão principal, por ordem do dono do
  projeto (sessões paralelas SoundCloud / Steam / Kwai).
- **Escopo:** download real pela CLI do Savor de vídeo público do Kwai, link curto, endereço do
  celular, recusas (perfil, live, Kuaishou), id inexistente, link curto inválido, cookies inventados
  e `--cookies` inexistente/malformado.
- **Extrator:** `kwai`, ligado em `crates/savor-core/src/execution.rs`, em `resolve_resource` e em
  `online_descriptors`.
- **Juiz:** o `yt-dlp 2026.11.23` **não tem extrator do Kwai** (`yt-dlp --list-extractors` não lista
  `kwai` nem `kuaishou`). A comparação foi feita com o que a página pública oferece, baixando o
  mesmo arquivo com `curl` direto do CDN.

## Condições de rede (registro obrigatório)

1. **Sem login, sem cookie, `User-Agent: Savor/1.0`.** A página pública do vídeo abre (HTTP 200).
   Nenhum User-Agent de navegador ou de celular, nenhuma assinatura de app, device id ou client-id,
   nenhum desafio anti-robô.
2. **Os dados vêm do estado do Nuxt** (`window.__NUXT__=(function(a,b,...){...}(valores))`). O
   Savor lê só os literais desse bloco; o JavaScript do site **não é executado**.
3. **O CDN (`aws-br-cdn.kwai.net`, `ak-br-cdn.kwai.net`) entrega o MP4 sem cookie** e sem
   `Referer`, com `Savor/1.0`.
4. **Sem marca d'água visível:** quadros em 5 s e 80 s do arquivo do caso 1 conferidos a olho
   (extraídos com `ffmpeg`). É o arquivo que a página oferece; nenhum truque.
5. **Sem DRM** nos vídeos medidos.

## Resumo

| Caso | Endereço público | Resultado (`ffprobe`) | Duração | Tamanho (bytes) | SHA-256 | Exit |
|---|---|---|---|---|---|---|
| 1. Vídeo | `https://www.kwai.com/@_minevlog_/video/5257539725394987314` | `720x1280` `h264` 2.953 kbps + `aac` 44,1 kHz 59 kbps | 87,19 s | 32895306 | `df344feb8c7199782b9e3d02881ebb0295f85d1f61d389ef2d7d73a7e29daf42` | 0 |
| 2. Link curto | `https://kw.ai/p/CCzy11ul` (vai ao vídeo `5230799599083390134`) | `720x1280` `h264` 1.071 kbps + `aac` 44,1 kHz 61 kbps | 80,38 s | 11439034 | `a1b2aefb9d86113f0905ef9b109e0854bfe3386d79b73cabf04c9eb4e5ea35b2` | 0 |
| 3. Endereço do celular | `https://m.kwai.com/photo/150001769031422/5257539725394987314` | igual ao caso 1 | 87,19 s | 32895306 | `df344feb8c7199782b9e3d02881ebb0295f85d1f61d389ef2d7d73a7e29daf42` | 0 |
| 4. Perfil | `https://www.kwai.com/@_minevlog_` | recusado | — | — | — | 2 |
| 5. Live | `https://www.kwai.com/@_minevlog_/live` | recusada (rota; nenhuma live medida) | — | — | — | 2 |
| 6. Kuaishou | `https://www.kuaishou.com/short-video/3x123` | recusado (outro site) | — | — | — | 2 |
| 7. Id inexistente | `https://www.kwai.com/@_minevlog_/video/1111111111111111111` | `ExtractionFailed` "não encontrado" | — | — | — | 6 |
| 8. Link curto inválido | `https://kw.ai/p/zzzzzzzz` | `ExtractionFailed` "Link curto" | — | — | — | 6 |

O MP4 do caso 1 é byte a byte o arquivo H.264 (`_b_...mp4`, `videoCodec: "avc"`) que a página
lista: mesmo tamanho que o `fileSize` da página e mesmo SHA-256 baixando com `curl` direto do CDN.

### Por que H.264 e não HEVC

A página lista duas versões do mesmo vídeo, na mesma resolução:

| Versão | `ffprobe` | Tamanho (bytes) |
|---|---|---|
| H.264 (`_b_`) | `720x1280` `h264` 2.953 kbps + `aac` 59 kbps | 32895306 |
| HEVC (`_sl200Ohd1_`) | `720x1280` `hevc` 1.957 kbps + `aac` 39 kbps | 21821714 |

O Savor escolhe pela altura e depois pelo bitrate: sai a H.264 (bitrate maior, áudio melhor e toca
em qualquer lugar). A HEVC fica listada como `mp4-hevc`.

## Comandos (Windows, Git Bash; mesma linha no PowerShell)

```powershell
target\debug\savor-cli.exe download <url> -o <pasta temporária>\<caso>
```

Saídas da CLI (o nome do arquivo é o id do job):

```text
1  54cc5b51-...: completed — {"blake3": "c63f5d73873e6faa68a2bc18724c42a6522a201310f5a53f05564b045785ed7a", "file": "...\54cc5b51-94b1-45ff-97bd-33afa00f2807.mp4"}
2  2a56f2fc-...: completed — {"blake3": "d5225754b3180a02fafcd1eaf8d3b68d94dd121bfcc306a5efcb9a23722d0e23", "file": "...\2a56f2fc-861d-4506-a3c1-df60dc3414a7.mp4"}
3  510a2b41-...: completed — {"blake3": "c63f5d73873e6faa68a2bc18724c42a6522a201310f5a53f05564b045785ed7a", "file": "...\510a2b41-1837-4fd0-9626-90bc15d78901.mp4"}
```

Recusas e erros (stderr):

```text
4  exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Perfil do Kwai ainda não suportado; use o endereço de um vídeo
5  exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Live do Kwai ainda não suportada; use o endereço de um vídeo
6  exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Kuaishou (o site chinês) ainda não suportado; o extrator cobre só o Kwai
7  exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) Vídeo do Kwai não encontrado (apagado, privado ou endereço errado)
8  exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) Link curto do Kwai inválido ou vencido (não leva a nenhum vídeo)
```

## Como o site responde (medido em 30/11/2026, `curl` com `Savor/1.0`, sem cookie)

- `www.kwai.com/@<usuário>/video/<id>` e `www.kwai.com/video/<id>`: HTTP 200; o vídeo pedido está
  em `photoList` (com `photo_id_str` igual ao id), junto com vídeos recomendados. O usuário do
  endereço não importa: `@outro/video/<id>` traz o mesmo vídeo.
- `m.kwai.com/photo/<id do usuário>/<id>`: 301 para `www.kwai.com/@<usuário>/video/<id>`.
- `kw.ai/p/<código>`, `s.kw.ai/p/<código>`, `k.kwai.com/p/<código>`, `kwai-video.com/p/<código>`:
  302 para `www.kwai.com/@<usuário>/video/<id>?userId=...&cc=COPY_LINK&share_device_id=...`. O
  Savor pede de novo só a página limpa, sem esses parâmetros.
- Código curto inexistente: o `kw.ai` responde 200 nele mesmo. Código vazio: 302 para a página
  inicial.
- Id inexistente: HTTP 200 com `photoList` vazio.
- O site grava cookies anônimos (`kpn`, `apptype`, `sys`, `client_type`, `bucket`, `client_key`,
  `countryInfo`, `did`, `webDid`...). O Savor não guarda nem devolve esses cookies.
- Nenhum post de foto ou carrossel apareceu nas páginas medidas (página inicial, `foryou`, perfil
  com 18 itens, vídeo): todos com `ext_params.mtype: 3` (vídeo).

## Cookies, erros tipados, canary e estado `stable`

### CLI com cookies INVENTADOS

Arquivo Netscape temporário, fora do repositório, com `kuaishou.web.st` e `userId` inventados
(valores começando com `inventado_`).

```powershell
target\debug\savor-cli.exe download https://www.kwai.com/@_minevlog_/video/5257539725394987314 --cookies <cookies inventados> -o <pasta temporária>\k1
```

```text
exit 0
Aviso: os cookies do Kwai foram recusados (sessão vencida ou inválida); baixado sem login. Exporte os cookies de novo.
7139c2b9-...: completed — {"blake3": "c63f5d73873e6faa68a2bc18724c42a6522a201310f5a53f05564b045785ed7a", ...}
```

- O Kwai ignorou a sessão inventada: HTTP 200 com a página anônima (`state.isLogin: false`). O
  Savor tratou como recusa silenciosa: sem novo pedido, com o aviso.
- Arquivo: 32895306 bytes, SHA-256 `df344feb8c7199782b9e3d02881ebb0295f85d1f61d389ef2d7d73a7e29daf42`
  (igual ao caso 1 sem cookies).
- Valores `inventado_` na pasta de saída: **0**.

```powershell
target\debug\savor-cli.exe download https://www.kwai.com/@_minevlog_/video/5257539725394987314 --cookies <cookies inventados> --dry-run --json
```

- `exit 0`, mesmo aviso no stderr; valores `inventado_` no JSON do plano: **0**.

A recusa explícita (401/403, `/login`) faz UMA nova tentativa sem cookies. Ela só foi provada nos
testes sem rede (nenhuma conta real foi usada; o Kwai não recusou com 401/403 a sessão inventada).

### `--cookies` inexistente e malformado

```text
exit 4  Erro: [COOKIES_FILE_UNREADABLE] (AUTH) Falha ao ler arquivo de cookies Netscape: O sistema não pode encontrar o arquivo especificado. (os error 2)
exit 4  Erro: [COOKIES_FILE_INVALID] (AUTH) Arquivo de cookies Netscape inválido: [AUTH_NETSCAPE_INVALID_LINE] (AUTH) Linha 1: formato Netscape inválido. Esperados 7 campos separados por TAB, encontrados 5
```

O valor do cookie malformado (`SEGREDO_...`) não aparece na saída (0 ocorrências).

### Canary e health

```text
savor-cli extractor show kwai
{"canary_url":"https://www.kwai.com/@_minevlog_/video/5257539725394987314","id":"kwai","name":"Kwai Extractor","state":"stable","supported_hosts":["kwai.com","www.kwai.com","m.kwai.com","k.kwai.com","kw.ai","s.kw.ai","kwai-video.com","www.kwai-video.com"],"version":"1.0.0"}

savor-cli extractor health
  kwai: stable (verificado em 2026-11-30)
```

## Testes

- Sem rede (`crates/savor-testkit/tests/kwai_extractor_test.rs`, 26 testes): rotas, leitor do
  estado do Nuxt (parâmetros da função, escapes, recusa de código, aninhamento exagerado), página
  real (H.264 de maior bitrate vence, HEVC listada), id de outro vídeo e página de id inexistente
  "não encontrado", página sem dados, DRM sintético código 5, post sem vídeo código 2, URL fora do
  CDN ignorada, reserva `main_mv_urls`, link curto (segue o 302; inválido, página inicial, fora do
  Kwai, perfil, 404, 429), matriz de erros (`404`, `410`, `429` com `Retry-After` em segundos, em
  data e com texto inseguro, `500/502/503`, `418`, `401/403`/`/login` sem cookies, corpo vazio,
  bloco quebrado, `photoList` vazio), rotas recusadas sem rede, e cookies (só na página, nunca no
  link curto; sessão ignorada com aviso e sem novo pedido; cookies anônimos do site sem aviso;
  recusa explícita com UMA nova tentativa sem cookies; recusa dupla código 4 sem segredo; recusa
  seguida de 429 mantém o 429).
- CLI (`crates/savor-cli/tests/cli_tests.rs`): `extractor list/health/show` com `kwai`, rotas
  recusadas código 2, `--cookies` inexistente/malformado código 4 sem vazar.
- Ao vivo (`cargo test --workspace --locked -- --ignored kwai`), 4 testes:
  1. `kwai_live_video_h264_download` (caso 1, mesmo SHA-256);
  2. `kwai_live_short_link_and_mobile_url_download` (casos 2 e 3);
  3. `kwai_live_refused_routes_and_not_found` (casos 4 a 8);
  4. `kwai_live_fake_cookies_download` (cookies inventados do Kwai e de outro site: aviso presente,
     mesmo arquivo de 32895306 bytes, nenhum valor no recurso, no plano, no plano redigido nem no
     SQLite/`-wal`/`-shm`).

## O que não foi provado

- Login com conta real (nenhuma conta usada).
- Qualidade acima de 720x1280: os vídeos medidos só tinham 720x1280 na página.
- Foto/carrossel, perfil e live: recusados com código 2 (nada disso foi achado ou medido para baixar).
