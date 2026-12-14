# Prova de Download Real — Reddit (`S0176`)

- **Data:** 2026-11-29
- **Quem fez:** Claude, por ordem do dono do projeto ("faça você mesmo o do reddit").
- **Escopo:** download real pela CLI do Savor:
  - vídeo do `v.redd.it` com áudio, juntado pelo `MergeVideoAudio`;
  - vídeo sem som;
  - crosspost;
  - post de texto com mídia embutida;
  - imagem do `i.redd.it`;
  - galeria;
  - recusas (link externo, feed) e post inexistente.

  O endurecimento, o canary, o `health.json` e o estado `stable` pertencem à `S0177`.
- **Extrator:** `reddit`, ligado em `crates/savor-core/src/execution.rs`, em `resolve_resource` e em `online_descriptors`.
- **Juiz:** `yt-dlp 2026.11.23` (`yt-dlp.exe`), usado só para comparar fora do Savor.

## Condições de rede (registro obrigatório)

1. **Sem cookies, o Reddit recusa o JSON desta rede.**
   - HTTP 403, página HTML "blocked by network security".
   - Vale para `Savor/1.0`, para User-Agent de navegador e para o juiz ("Account authentication is required").
   - A recusa se repetiu em outra máquina na mesma rede.
2. **Com cookies de uma conta do Reddit, o dono do projeto exportou um `cookies.txt`.**
   - O arquivo só tem domínios `reddit.com`.
   - Ele fica **fora do repositório** e nunca é copiado para fixture, log ou esta prova.
   - Os comandos abaixo usam `<cookies.txt>` no lugar do caminho.
3. **Primeiro pedido de cada conexão.** Com o cliente do Savor (`reqwest` + `rustls`), o primeiro
   pedido de cada conexão nova volta 403 mesmo com cookies. O seguinte, na mesma conexão, passa.
   - Medido com um programa de teste em Rust:
     - cliente reaproveitado: 403, depois 200, depois 200;
     - cliente novo a cada pedido: 403, 403, 403.
   - O `curl` do Windows (Schannel) passa já no primeiro pedido.
   - **Decisão do dono do projeto (29/11/2026, "Sim, com o drible"):** o Savor repete o pedido uma vez.
   - Para isso, o `NativeHttpClient` passou a reaproveitar a conexão.
   - Isto contorna uma proteção do site e pode quebrar sem aviso.
4. **O CDN (`v.redd.it`, `i.redd.it`, `preview.redd.it`) entrega sem cookie**, com `Savor/1.0` e
   conexão nova a cada pedido (200 em manifesto, vídeo e imagem).

## Resumo

| Caso | Endereço público | Resultado (`ffprobe`) | Duração | Tamanho (bytes) | SHA-256 |
|---|---|---|---|---|---|
| 1. Vídeo com áudio | `https://www.reddit.com/r/Unexpected/comments/1cl9h0u/` | `720x1042` `h264` 1.650 kbps + `aac` 48 kHz 129 kbps | 53,89 s | 12034623 | `7dba76025b16ee88e6194d0fa8596ae3351da3dce683e83a224ccd9597bc391d` |
| 2. Vídeo sem som (`is_gif`) | `https://www.reddit.com/r/aww/comments/90bu6w/` | `608x1080` `h264` 7.532 kbps, sem áudio | 13,70 s | 14613430 | `6a3da8d37e3c36d656963ba7ed9f8cb6730e367f7860ad4a41bcc8664d7eb2ba` |
| 3. Crosspost | `https://www.reddit.com/comments/zjjw82` | `360x360` `h264` + `aac` 48 kHz | 16,06 s | 1867580 | `1becf4156743a4ca0a941aa736068950de8f3c08b6289c6adcc649358989cd0c` |
| 4a. Post de texto: vídeo 1 | `https://www.reddit.com/r/KamenRider/comments/wzqkxp/` | `1280x720` `h264` + `aac` | 64,07 s | 19837429 | `e2b10a53bc3f237242c772bb970d8edd665e4f420e674abb8147c177f0ee467f` |
| 4b. Post de texto: vídeo 2 | (mesmo post) | `1280x720` `h264` + `aac` | 137,03 s | 42553217 | `08ff706f18cab3b274740c4cfc68719542feb8ad2d6eaea16af7c1e1ce0f5cc4` |
| 4c. Post de texto: imagem | (mesmo post) | JPEG `1920x1080` | — | 515574 | `8dc2cf46f25f199180416643e809139fa0d3a16e87697ddcad9cd2175096119d` |
| 5. Imagem única (original) | `https://www.reddit.com/r/EarthPorn/comments/17y0k2y/` | JPEG `6048x4024` | — | 5067326 | `c177747825efbe8c23e2cd84e706c8f8a3d52f8b98187c0a47135214ec8c33f2` |
| 6. Galeria (7 PNG originais) | `https://www.reddit.com/gallery/1wmc84j` | 6 em `3024x4032` + 1 em `4032x3024` | — | 5534470 a 12156833 | ver §6 |
| 7. Link externo (YouTube) | `https://www.reddit.com/r/videos/comments/6t75wq/` | recusado, código `2` | — | — | — |
| 8. Post inexistente | `https://www.reddit.com/comments/zzzzzzzzz/` | `ExtractionFailed`, código `6` | — | — | — |
| 9. Feed de subreddit | `https://www.reddit.com/r/rust/` | recusado, código `2` | — | — | — |
| 10. Sem `--cookies` | `https://www.reddit.com/r/Unexpected/comments/1cl9h0u/` | `AuthenticationRequired`, código `4` | — | — | — |

## Comparação com o juiz (`yt-dlp 2026.11.23`, mesmos cookies)

| Caso | Melhor formato do juiz | Savor |
|---|---|---|
| 1 | `hls-1899+dash-7`, `720x1042` + `mp4a.40.2` | `fallback` (`DASH_720.mp4`) + `dash-audio`, `720x1042` + `aac` |
| 2 | `fallback`, `608x1080`, sem áudio | `608x1080`, sem áudio |
| 3 | `dash-video_796602+dash-audio_0_133547`, `360x360` | `360x360` + `aac` |
| 4 | 2 vídeos `1280x720` + `mp4a.40.2` | 2 vídeos `1280x720` + `aac` (e a imagem embutida, que o juiz não baixa) |

No caso 1, o manifesto DASH vai só até `480x694`. O `720x1042` existe só no `fallback_url` (juiz e
Savor) e no HLS (juiz). O Savor usa o `fallback_url`.

## Comandos (Windows, PowerShell)

```powershell
target\debug\savor-cli.exe download <url> --cookies <cookies.txt> -o <pasta temporária>\<caso>
```

Saídas da CLI (exit code `0`; o nome do arquivo é o id do job):

```text
1  6f1ec83f-...: completed — {"blake3": "bc58e57110690869a42338336634583fb673cdef0b0add5ae5371f9cbe61ac9d", "file": "...\6f1ec83f-54fb-43f8-ace9-9933d9242e8b.mp4"}
2  c12dcc4c-...: completed — {"blake3": "f61687ef5427d80ba95384ab7e13a3be0de9137eef7b2655e282cc0f3bbbf44b", "file": "...\c12dcc4c-5aaf-4bfe-93ca-8b374ae58d5d.mp4"}
3  0f16f81b-...: completed — {"blake3": "b56d836615ce23e93fdadded18a364bcbfb597bd684b9a1e2079fb07c1f14d24", "file": "...\0f16f81b-e8ac-429a-8699-093a84a166c2.mp4"}
4  3 arquivos (2 mp4 + 1 jpg); último: {"blake3": "54e150161f0418bce640432451da1cf1b79e094de59922b2c7bb4bcfe5337ee0", ...}
5  913f79a6-...: completed — {"blake3": "968d1f1c65532a5fd04b596692375a9c20146721c1c3b85edd2921d9a4ca355b", "file": "...\913f79a6-9e06-4771-8a7f-626a2d2f88bf.jpg"}
6  7 arquivos png; último: {"blake3": "0091a2f162da0961fcd0fa403e1d0f737938b1839da3291d381cf1544b9f39e9", ...}
```

Recusas e erros (stderr):

```text
7  exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Este post do Reddit aponta para um link externo (https://youtu.be/4arBraMyp0Q). Baixe o endereço original
8  exit 6  Erro: [EXTRACT_FAILED] (EXTRACT) Post do Reddit não encontrado (HTTP 404)
9  exit 2  Erro: [EXTRACT_UNSUPPORTED_URL] (UNSUPPORTED) Feed de subreddit do Reddit ainda não suportado; use o endereço de um post
10 exit 4  Erro: [EXTRACT_AUTH_REQUIRED] (AUTH) O Reddit recusou o acesso anônimo a este post. Use --cookies com um arquivo Netscape de uma conta do Reddit
```

## §6 Galeria — os 7 arquivos

| Tamanho (bytes) | Resolução | SHA-256 |
|---|---|---|
| 10648031 | 3024x4032 | `c1bdca6a9cea58398aed5c572838e96a9c27ba088f15e4fd2abe1e088681fc78` |
| 12156833 | 3024x4032 | `d5146cc6bfac25ad45c304a00be8f7209bddf112afb298d7dbfb353a1ab2886c` |
| 7354111 | 3024x4032 | `c8deb0866936d407b20ffc72a30ce1ba409ddb1aceb7ba654b0622b42a330c56` |
| 5534470 | 3024x4032 | `f26a1371105e436aa4556b3bd404ad6dcefdc8c41d1d429087c60c16522db106` |
| 10198976 | 4032x3024 | `d4d06bc227a883adc6835caeefe73603887f499ddd918873ca5652c80106908a` |
| 5698212 | 3024x4032 | `b9db6f7b66107a0105eeb4f1a60c462d4aeb6fad631777e05356209f58f39071` |
| 9181703 | 3024x4032 | `a2171e181686dc53125b7a2b3c9e1539695e2f1f3ac657f434326520e2ee93a0` |

Os originais do `i.redd.it` são maiores que as prévias. Exemplo: `we7cvor9gvqh1.png` tem
5.534.470 bytes no original e 3.175.393 bytes na prévia (`preview.redd.it`).

## Segredo

- Os valores dos cookies (17 valores com 12 caracteres ou mais) foram procurados em todos os arquivos que
  não são mídia na pasta de saída da CLI. Achados: **0**.
- Os testes sem rede provam que o `Cookie` só vai no pedido do JSON, e nunca no manifesto nem em
  `MediaFormat.http_headers`: `test_reddit_cookie_only_on_json_request`.
- A conferência no SQLite, no `--dry-run --json` e no plano fica para a `S0177`.

## Testes ao vivo

```powershell
$env:SAVOR_REDDIT_COOKIES = "<cookies.txt>"
```

```powershell
cargo test --workspace --locked -- --ignored reddit
```

Os testes ao vivo são estes seis:

1. `reddit_live_video_with_audio_download` (720x1042 + aac);
2. `reddit_live_gif_video_1080_download` (608x1080, sem áudio);
3. `reddit_live_crosspost_download` (360x360 + aac);
4. `reddit_live_image_original_download` (JPEG com mais de 4 MB);
5. `reddit_live_gallery_resolve` (7 filhos, original no `i.redd.it`);
6. `reddit_live_selfpost_embedded_resolve` (2 vídeos + 1 imagem).

---

# §S0177 — Hardening, cookies, canary e estado `stable` (30/11/2026)

- **Quem fez:** Claude, por ordem do dono do projeto.

## Cookie recusado (medido)

Pedido ao JSON de `1cl9h0u` com `Savor/1.0`, pelo `curl` do Windows, em 30/11/2026:

| Cookies | Resposta |
|---|---|
| Arquivo da conta (válido) | 200 JSON |
| O mesmo arquivo com `reddit_session` trocado por valor inventado | 403 HTML, 1.522 bytes, título "Blocked", "blocked due to a network policy" |
| Só um `reddit_session` inventado | igual ao anterior |
| Sem cookies | 403 HTML, 189.908 bytes, "blocked by network security" |

Comportamento do Savor:

1. Se o Reddit recusar com cookies (duas tentativas), o Savor faz UMA rodada sem cookies.
2. Se abrir, o resultado sai com `cookies_expired_warning`.
3. Se não abrir, sai com código `4` e a mensagem "exporte de novo o cookies.txt".
4. São no máximo 4 pedidos ao JSON.

## Testes ao vivo (`SAVOR_REDDIT_COOKIES` apontando para o arquivo da conta, fora do repositório)

```text
cargo test --workspace --locked -- --ignored reddit
test reddit_live_fake_cookies_rejected ... ok
test reddit_live_gallery_resolve ... ok
test reddit_live_crosspost_download ... ok
test reddit_live_selfpost_embedded_resolve ... ok
test reddit_live_real_cookies_never_persisted ... ok
test reddit_live_video_with_audio_download ... ok
test reddit_live_gif_video_1080_download ... ok
test reddit_live_image_original_download ... ok
```

- `reddit_live_fake_cookies_rejected`:
  - usa um `reddit_session` inventado;
  - desta rede, termina em `Auth` (código `4`), sem o valor inventado na mensagem.
- `reddit_live_real_cookies_never_persisted`:
  - usa os cookies reais da conta;
  - procura os valores com 12 caracteres ou mais no recurso, no `DownloadPlan`, no plano redigido e no SQLite (`-wal`/`-shm`);
  - achados: 0;
  - não houve aviso de cookie vencido.

## Portões

- `cargo fmt --all -- --check`: ok.
- `cargo clippy --workspace --all-targets --locked -- -D warnings`: ok.
- `cargo test --workspace --locked`: 824 ok, 0 falhas, 32 ignorados.
- Ao vivo, todos verdes depois da mudança:
  - `facebook`: 4;
  - `x_twitter`: 5;
  - `youtube`: 5;
  - `instagram`: 6;
  - `tiktok`: 3.

## Health

- `REDDIT_CANARY_URL` = `https://www.reddit.com/r/Unexpected/comments/1cl9h0u/`.
- A entrada `reddit` em `docs/extractors/health.json` está com `state: stable`, 6 canaries e `canary_command` = `cargo test --workspace --locked -- --ignored reddit`.
- A linha `reddit` está em `docs/extractors/HEALTH.md`.
- `savor extractor show reddit` mostra `"state":"stable"` e `canary_url`, provado por `test_cli_extractor_health_and_show_include_reddit`.
- `--cookies` inexistente ou malformado em URL do Reddit dá código `4`, sem vazar o segredo: `test_cli_exit_code_4_cookies_file_reddit`.
