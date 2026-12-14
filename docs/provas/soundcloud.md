# Prova de Download Real — SoundCloud (`S0192`)

- **Data:** 2026-11-30
- **Quem fez:** Claude, em sessão aberta pela sessão de auditoria dos motores, por ordem do dono do
  projeto (SoundCloud, Steam e Kwai em paralelo).
- **Escopo:** download real pela CLI do Savor:
  - faixa pública na melhor qualidade sem conta (AAC 160k em HLS);
  - faixa privada por link com código `s-` (MP3 progressivo);
  - link curto `on.soundcloud.com`;
  - set público (as faixas livres baixam; as Go+ ficam de fora com aviso);
  - endereço móvel `m.soundcloud.com`;
  - recusas: Go+ (amostra de 30 s), bloqueio no país, inexistente, perfil, set privado.

  Cookies, matriz de erros, canary, `health.json` e o estado `stable` pertencem à `S0193`.
- **Extrator:** `soundcloud`, ligado em `crates/savor-core/src/execution.rs`, em
  `resolve_resource` e em `online_descriptors`.
- **Juiz:** `yt-dlp 2026.11.23` (`yt-dlp.exe`), usado só para comparar, fora do Savor.
- **ffmpeg/ffprobe:** 8.1 (`gyan.dev`).

## Decisões do dono (30/11/2026)

1. **`client_id`: "Ler da página".** A API do SoundCloud (`api-v2.soundcloud.com`) responde 401 sem
   o `client_id` do site web (medido: `resolve` e `stream/hls` → 401). O Savor lê o `apiClient.id`
   do `__sc_hydration` da própria página da faixa a cada resolução e o envia só à API. Nada fica no
   código, nas fixtures, no recurso, no plano ou no banco (conferido: o `--dry-run` do caso 1 não
   tem `client_id` nem o valor real). É se apresentar como o cliente web do SoundCloud.
2. **Go+ e DRM: "Recusar as duas".** DRM → código `5`, sem contorno. Faixa só para assinantes
   (amostra de 30 s) → código `4`; a amostra não é baixada.

## Condições de rede (registro obrigatório)

1. **Sem cookie, sem conta, `User-Agent: Savor/1.0`.** Nenhum pedido se passa por navegador. A
   página e a API responderam normalmente a esse nome.
2. **Formatos.** Faixas recentes só têm AAC em HLS fMP4 (`aac_160k`, `aac_96k`) e a `abr_sq`, que a
   API responde 404 (o juiz também pula). A faixa privada de 2013 tem MP3 128k progressivo e HLS.
   Opus não apareceu.
3. **Faixa inexistente:** a página responde **200**, só sem os dados da faixa.
4. **Go+:** as faixas de grandes gravadoras (Billie Eilish, Ed Sheeran, Post Malone, The Weeknd,
   Dua Lipa) só oferecem a amostra (`snipped`, `/preview/`, `policy: SNIP`, 30 s). Nenhuma faixa
   sem conta mostrou formato com DRM (`ctr-`/`cbc-encrypted-hls`).
5. **Bloqueio:** `taylorswiftofficial/look-what-you-made-me-do` vem com `policy: BLOCK` e nenhum
   formato (medido do Brasil).

## Resumo

| Caso | Endereço público | Resultado (`ffprobe`) | Duração | Tamanho (bytes) | SHA-256 |
|---|---|---|---|---|---|
| 1. Faixa pública | `https://soundcloud.com/giovannisarani/mezzo-valzer` | `aac` LC 44,1 kHz estéreo 160 kbps, M4A | 180,13 s | 3638122 | `119096f66d9cbaacd3184ca91f9f9f20ff2844d77b499dc660dc9c4cf57e027a` |
| 2. Faixa privada (`s-`) | `https://soundcloud.com/jaimemf/youtube-dl-test-video-a-y-baw/s-8Pjrp` | `mp3` 44,1 kHz estéreo 128 kbps | 9,87 s | 158823 | `376c501ee23efd9ae0b6fbe76ba8a247674d06a566409dd48824128380e48adb` |
| 3. Link curto | `https://on.soundcloud.com/ZCm4qxzd344ik8HxZT` (→ `snowstrippers/already-dead`) | `aac` LC 44,1 kHz estéreo 160 kbps, M4A | 133,16 s | 2690554 | `5904ef48e88d6086a6cc8702e737fdda5b57e46bb28222283b35278fca3bf98c` |
| 4. Set público (EP, 6 faixas) | `https://soundcloud.com/the-concept-band/sets/the-royal-concept-ep` | 3 faixas `aac` 160 kbps; aviso "3 faixa(s) do set pulada(s)" (Go+) | 205,19 s / 219,66 s / 221,87 s | 4144760 / 4437739 / 4481339 | `af53fe67...c1c59a` / `5496553d...96cbb21` / `c6885b0e...0ac2cf6` |
| 5. Endereço móvel | `https://m.soundcloud.com/giovannisarani/mezzo-valzer` | igual ao caso 1 | 180,13 s | 3638122 | `119096f66d9cbaacd3184ca91f9f9f20ff2844d77b499dc660dc9c4cf57e027a` |
| 6. Go+ (amostra) | `https://soundcloud.com/billieeilish/bad-guy` | `AuthenticationRequired`, código `4` | — | — | — |
| 7. Bloqueio no país | `https://soundcloud.com/taylorswiftofficial/look-what-you-made-me-do` | `SOUNDCLOUD_GEO_BLOCKED`, código `5` | — | — | — |
| 8. Inexistente | `https://soundcloud.com/giovannisarani/nao-existe-savor-s0192` | `ExtractionFailed` ("não encontrado"), código `6` | — | — | — |
| 9. Perfil | `https://soundcloud.com/giovannisarani` | `UnsupportedUrl`, código `2`, sem rede | — | — | — |
| 10. Set privado | `https://soundcloud.com/the-concept-band/sets/the-royal-concept-ep/s-AbC12` | `UnsupportedUrl`, código `2`, sem rede | — | — | — |

Todos os arquivos decodificam inteiros sem erro (`ffmpeg -v error -i <arquivo> -f null -` sem
saída). SHA-256 completos do caso 4: `af53fe67acb9ac6c35099d7e0905c709d52b4a78b5ca7b1aed14bf61e2c1c59a`,
`5496553d6a8cba49c7312e98b7eff406335db6ee295b5f6643de7747d96cbb21`,
`c6885b0ef2680e7cb30a35f5faa889e3e6058bc91796742fcb0af51800ac2cf6`.

## Comparação com o juiz (`yt-dlp 2026.11.23`)

| Caso | Comando do juiz | Resultado |
|---|---|---|
| 1 | `yt-dlp -f hls_aac_160k <url>` | trilha de áudio idêntica: `streamhash` SHA-256 `fe136f561fa7dc927a30450285262a70db66b7242d7e1e7ae42eed0c3c07e2ca` nos dois. Arquivo do juiz: 3634713 bytes (só o contêiner difere). |
| 2 | `yt-dlp -f http_mp3_0_0 <url>` | **arquivo idêntico byte a byte** (SHA-256 `376c501e...`). O MD5 dos primeiros 10241 bytes é `aa0dd32bfea9b0c5ef4f02aacd080604`, o mesmo do teste do próprio yt-dlp para esta faixa. |
| 3 | `yt-dlp <url curta>` | trilha de áudio idêntica: `streamhash` SHA-256 `148a461767718b690c851e0a90c2e2bcf49c0a714cac8a3707ac4f8c190f806a` nos dois. |

`streamhash`: `ffmpeg -v error -i <arquivo> -map 0:a -c copy -f streamhash -hash sha256 -`.

## Comandos (Windows; a pasta de saída é temporária, fora do repositório)

```powershell
target\debug\savor-cli.exe formats https://soundcloud.com/giovannisarani/mezzo-valzer
target\debug\savor-cli.exe download <url> -o <pasta temporária>\<caso>
target\debug\savor-cli.exe download --dry-run https://soundcloud.com/giovannisarani/mezzo-valzer
```

`formats` (caso 1):

```text
Recurso: Mezzo Valzer
-- Formatos disponíveis --
ID: hls-aac_160k | Ext: m4a  | Res: N/A       | Bitrate: 160 kbps   | Tamanho: N/A        | VCodec: -      | ACodec: mp4a.40.2 | Qualidade: 1600
ID: hls-aac_96k | Ext: m4a  | Res: N/A       | Bitrate: 96 kbps    | Tamanho: N/A        | VCodec: -      | ACodec: mp4a.40.2 | Qualidade: 960

-- Explain Formats (bestvideo+bestaudio) --
Melhor Áudio selecionado: ID hls-aac_160k
```

Saída da CLI (o nome do arquivo é o id do job; pasta encurtada):

```text
caso 1: b320fbb3-...: completed — {"blake3": "c9819c344ae34ca899da2eefc782a8e1f9bc1e4abe58be88ce358238941745f8", "file": "<pasta>\caso1\b320fbb3-....m4a"}   código 0
caso 2: 58cdebb9-...: completed — {"blake3": "45baffccd9faf789a495efb5866b788ca60b6dd2647d46537eecfa4765c05d34", "file": "<pasta>\caso2\58cdebb9-....mp3"}   código 0
caso 3: 93ec5060-...: completed — {"blake3": "148ec7211b147d867be00b16eefb5a29a5ee2d32cbe3fefa6a5c29f419d19656", ...}   código 0
caso 4: Aviso: playlist incompleta (3 vídeos lidos): 3 faixa(s) do set pulada(s): só para assinantes Go+ ou bloqueada(s) no país
        1f8c894f-...: completed / e2b0f683-...: completed / bb621a62-...: completed   código 0
caso 6: Erro: [EXTRACT_AUTH_REQUIRED] (AUTH) Faixa do SoundCloud só para assinantes Go+: o site só libera uma amostra de 30 segundos, e o Savor não baixa a amostra   código 4
caso 7: Erro: [SOUNDCLOUD_GEO_BLOCKED] (EXTRACT) Faixa do SoundCloud bloqueada no seu país (policy BLOCK); o Savor não contorna o bloqueio   código 5
caso 8: Erro: [EXTRACT_FAILED] (EXTRACT) Faixa ou set do SoundCloud não encontrado (removido, privado sem o código s- ou endereço errado)   código 6
caso 9: Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Perfil do SoundCloud ainda não suportado; use o endereço de uma faixa ou de um set público   código 2
caso 10: Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Set privado (link com código s-) do SoundCloud ainda não suportado; use o endereço de uma faixa ou de um set público   código 2
```

## Testes

- Sem rede: `cargo test -p savor-testkit --locked --test soundcloud_extractor_test` (21 ok).
- Ao vivo: `cargo test --workspace --locked -- --ignored soundcloud` (5 ok em 30/11/2026):
  `soundcloud_live_public_aac_160k_download`, `soundcloud_live_private_link_mp3_download` (confere
  o SHA-256 do juiz), `soundcloud_live_short_link_resolve`, `soundcloud_live_public_set_resolve`,
  `soundcloud_live_refusals_are_typed`.

## Não provado / recusado

- Set privado (`/sets/<nome>/s-<código>`): nenhum disponível para provar; recusado com código `2`.
- Perfil e abas do perfil: recusados com código `2`.
- Formato com DRM: nenhum apareceu sem conta; a recusa é testada com caso sintético.
- Opus e HLS cifrado com AES (`encrypted-hls`): não apareceram.
- Download do arquivo original (`downloadable`): exige login; não suportado.
- Login, cookies e assinatura Go+: nenhuma conta usada (cookies na S0193).

---

# S0193 — Cookies, erros tipados e health `stable`

- **Data:** 2026-11-30
- **Escopo:** cookies Netscape escopados, nova tentativa sem login, matriz de erros, canary,
  `health.json`, `HEALTH.md` e `extractor health/show`.

## Regra dos cookies (medida, não suposta)

Medido em 30/11/2026 com valores INVENTADOS (`oauth_token=2-999999-...inventado...`,
`sc_anonymous_id=...inventado...`), nunca com conta real:

| Pedido | Com o valor inventado | Sem nada |
|---|---|---|
| Página da faixa com `Cookie` | 200, página anônima (ignora o cookie) | 200 |
| API (`stream/hls`) só com `Cookie` | 200 (ignora o cookie) | 200 |
| API com `Authorization: OAuth <token>` | **401** | 200 |
| `api-v2.soundcloud.com/me` com o token | 401 | — |

Por isso o Savor:

1. manda o `Cookie` SÓ no pedido da página (`soundcloud.com`);
2. manda o `oauth_token` SÓ nos pedidos da API (`api-v2.soundcloud.com`), como
   `Authorization: OAuth <token>` (é assim que o site web faz); token com caractere inseguro para
   cabeçalho não é enviado;
3. nunca manda nada ao link curto (`on.soundcloud.com`), ao CDN ou em `MediaFormat.http_headers`;
4. página recusada com cookie (401/403, ida para `/signin`) ou API que recusa o token (401/403) →
   UMA nova rodada sem cookie e sem token; se abrir, sai com o aviso `cookies_expired_warning`
   (a CLI mostra "Aviso: os cookies do SoundCloud não foram aceitos..."); se não, código `4`
   pedindo um `cookies.txt` novo. No máximo 2 rodadas, sem laço.

## Prova pela CLI com cookies inventados

```powershell
target\debug\savor-cli.exe download <url> --cookies <pasta temporária>\cookies_inventados.txt -o <pasta temporária>\<caso>
target\debug\savor-cli.exe download --dry-run https://soundcloud.com/giovannisarani/mezzo-valzer --cookies <pasta temporária>\cookies_inventados.txt
target\debug\savor-cli.exe extractor show soundcloud
target\debug\savor-cli.exe extractor health --json
```

| Caso | Saída | Código | Tamanho (bytes) | SHA-256 |
|---|---|---|---|---|
| Faixa privada (`s-8Pjrp`) | "Aviso: os cookies do SoundCloud não foram aceitos (sessão vencida ou inválida); baixado sem login. Exporte os cookies de novo." + `completed` | `0` | 158823 | `376c501ee23efd9ae0b6fbe76ba8a247674d06a566409dd48824128380e48adb` (igual ao sem cookies e ao juiz) |
| Faixa pública (`mezzo-valzer`) | mesmo aviso + `completed` | `0` | 3638122 | `119096f66d9cbaacd3184ca91f9f9f20ff2844d77b499dc660dc9c4cf57e027a` (igual ao sem cookies) |
| `--dry-run` com cookies | plano JSON | `0` | — | 0 ocorrências do token, do `sc_anonymous_id`, de `oauth` e de `client_id` |
| `extractor show soundcloud` | `"state":"stable"`, `"canary_url":"https://soundcloud.com/giovannisarani/mezzo-valzer"` | `0` | — | — |
| `extractor health --json` | entrada `soundcloud` com `state: stable` | `0` | — | — |
| `--cookies` inexistente | erro | `4` | — | — |
| `--cookies` malformado | erro sem o valor secreto na saída | `4` | — | — |

O teste ao vivo `soundcloud_live_fake_cookies_download` repete o caso da faixa privada e confere
que nenhum valor inventado aparece no recurso, no plano, no plano redigido nem no SQLite
(`queue.db`, `-wal`, `-shm`).

## Matriz de erros (sem rede, `soundcloud_extractor_test.rs`)

| Situação | Resultado |
|---|---|
| Página 404 / faixa inexistente (200 sem `sound`) | `ExtractionFailed` "não encontrado", código `6` |
| Página 410 (outro 4xx) | `ExtractionFailed` "HTTP 410", código `6` |
| Página/API/link curto 429 | `SOUNDCLOUD_RATE_LIMITED`; `Retry-After` em segundos ("30 segundos"), data HTTP repetida, valor hostil não repetido; UM pedido, sem nova tentativa |
| Página/API 500, 502, 503 | `SOUNDCLOUD_SERVER_ERROR` (Network), código `6` |
| Página 401/403 sem cookies | `AuthenticationRequired`, código `4`, sem nova tentativa |
| Página 401/403 ou ida para `/signin` com cookies | UMA nova rodada sem cookies + aviso |
| API 401/403 com o token | UMA nova rodada sem login + aviso (faixa e set) |
| Recusado com e sem cookies | código `4` pedindo `cookies.txt` novo, sem vazar valor, 2 pedidos |
| API 401/403 sem token | `SOUNDCLOUD_API_REFUSED`, código `6` |
| API 200 não-JSON ou endereço fora do CDN | `ExtractionFailed` (nenhum formato) |
| Corpo vazio, `__sc_hydration` quebrado, sem `apiClient` | `ExtractionFailed` |
| DRM (`ctr-encrypted-hls`, sintético) | `DrmProtected`, código `5`, sem pedir a API |
| Bloqueio no país (real) | `SOUNDCLOUD_GEO_BLOCKED`, código `5`, sem pedir a API |
| Go+ (real) | `AuthenticationRequired`, código `4`, sem pedir a API |
| Perfil, abas, set privado | `UnsupportedUrl`, código `2`, sem nenhum pedido |

## Testes

- Sem rede: `soundcloud_extractor_test.rs` (34 ok); CLI: `cli_tests.rs` (4 testes novos do
  SoundCloud); `exit_codes.rs` (`SOUNDCLOUD_GEO_BLOCKED` → `5`).
- Ao vivo: `cargo test --workspace --locked -- --ignored soundcloud` (6 ok em 30/11/2026, com
  `soundcloud_live_fake_cookies_download`).

## Não provado

- Login com conta real e assinatura Go+ (nenhuma conta usada; só valores inventados).
- Recusa da página com cookie ao vivo (o SoundCloud ignorou o cookie inventado); testada sem rede.
