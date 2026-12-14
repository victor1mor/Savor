# Extractor Spec: Reddit

Ficha do extrator do Reddit, no formato de `31_TEMPLATE_DE_EXTRACTOR.md`.
Reescrita na S0176 (29/11/2026) a partir do site real. A versão anterior descrevia um extrator que
inventava URLs e se dizia `stable` sem prova; ela foi descartada.

---

## 1. Identidade

- **ID do extrator:** `reddit`
- **Plataforma:** Reddit
- **Domínios aceitos:** `reddit.com`, `www.reddit.com`, `old.reddit.com`, `new.reddit.com`,
  `np.reddit.com`, `m.reddit.com`, `sh.reddit.com`, `nm.reddit.com`, `amp.reddit.com`, `redd.it`,
  `v.redd.it`.
- **Estado de maturidade:** `stable` desde 30/11/2026 (S0177), com as limitações da seção 9.
  - O download real foi provado na S0176.
  - O canary e o `health.json` entraram na S0177.
- **Fluxo estudado em:** `yt-dlp 2026.11.23` (`yt_dlp/extractor/reddit.py`, licença Unlicense).

---

## 2. URLs

### 2.1 Rotas que funcionam

| Forma | Exemplo |
|---|---|
| Post com subreddit | `https://www.reddit.com/r/Unexpected/comments/1cl9h0u/<slug>/` |
| Post sem subreddit | `https://www.reddit.com/comments/zjjw82` |
| Post de usuário | `https://www.reddit.com/user/<nome>/comments/<id>/` |
| Galeria | `https://www.reddit.com/gallery/1wmc84j` |
| Link curto | `https://redd.it/<id>` |
| Outros hosts | `old.`, `new.`, `np.`, `m.`, `sh.`, `nm.`, `amp.reddit.com` |

Todas viram o mesmo pedido: `https://www.reddit.com/comments/<id>/.json?raw_json=1`.
O `raw_json=1` faz o Reddit devolver as URLs sem `&amp;`.

### 2.2 Rotas recusadas (`UnsupportedUrl`, código CLI `2`, sem acessar a rede)

- feed de subreddit (`/r/<sub>/`, `/r/<sub>/top/`...);
- perfil de usuário (`/user/<nome>/`);
- link de compartilhamento `/r/<sub>/s/<código>`;
- `v.redd.it/<id>` solto, sem o post.

A mensagem diz "ainda não suportado" e pede o endereço de um post.

---

## 3. Tipos de recurso

| Post | Recurso | Origem da mídia |
|---|---|---|
| Vídeo do `v.redd.it` | `Video` | manifesto DASH + arquivo `fallback_url` |
| Vídeo sem som (`is_gif`) | `Video` sem faixa de áudio | idem |
| Crosspost | `Video`/`Image`/`Gallery` | a mídia vem de `crosspost_parent_list[0]`; título e id são do post que repassou |
| Imagem do `i.redd.it` | `Image` | `url` do post (original) + prévia `preview.images[0].source` |
| Galeria | `Gallery` com filhos `Image` | `gallery_data.items` (ordem do autor) + `media_metadata` |
| Post de texto com mídia embutida | `Gallery` (ou o item sozinho, se só houver um) | `media_metadata` em ordem alfabética do id |
| Link externo (YouTube, Imgur...) | recusado, código `2` | a mensagem mostra o link, sem query |

**Vídeo:** o manifesto DASH (`dash_url`) traz vídeos sem áudio e o áudio separado (`DASH_AUDIO_*`).
O `fallback_url` às vezes é a maior resolução e **não aparece no manifesto**. Medido em 29/11/2026
no post `1cl9h0u`: manifesto até 480x694, `fallback_url` 720x1042. Os dois entram na lista. O
Savor escolhe o vídeo mais alto e junta com o melhor áudio (`MergeVideoAudio`).

**Imagem da galeria:** o original é `https://i.redd.it/<media_id>.<ext>`. A extensão vem do campo
`m` (`image/png` → `png`), e o id e o tipo vêm do próprio JSON. Conferido ao vivo: 200, e maior
que a prévia. A prévia assinada (`s.u`, em `preview.redd.it`) fica como segundo formato.

**Item animado da galeria (`AnimatedImage`):** o `s.mp4` vira vídeo. Sem ele, o `s.gif` vira imagem.

**Tipos do domínio Savor usados:**

- `MediaKind::Video`;
- `MediaKind::Image`;
- `MediaKind::Gallery` (com filhos).

`MediaKind::Channel` **não é produzido**: feed de subreddit e perfil são recusados (seção 2.2).

**URL canônica (`CanonicalUrl`):** é o `permalink` do JSON, como `https://www.reddit.com/r/<sub>/comments/<id>/<slug>/`.
Sem `permalink`, vira `https://www.reddit.com/comments/<id>/`.

**JS sandbox (QuickJS):** não é usado. O Reddit entrega JSON puro.

---

## 4. Autenticação e rede

### 4.1 Sem cookies (`AnonymousAuth`)

O modo anônimo é tentado normalmente. Desta rede, o Reddit recusa o JSON sem login: HTTP 403, página "blocked by network security".
O yt-dlp 2026.11.23 também recusa, com "Account authentication is required".
O Savor devolve `AuthenticationRequired` (código `4`), pedindo `--cookies`.

### 4.2 Com `--cookies` (arquivo Netscape)

- O cabeçalho `Cookie` vai **somente** no pedido do JSON em `www.reddit.com`.
- Os escopos vêm do próprio arquivo, por `ctx.cookies.cookie_header_for_url`.
- O cookie **nunca** vai para `v.redd.it`, `i.redd.it` ou `preview.redd.it`, nem para `MediaFormat.http_headers`.
- O CDN entrega a mídia sem cookie. Testado com conexão nova a cada pedido e `Savor/1.0`.
- O User-Agent é sempre `Savor/1.0`. Não há imitação de navegador.

### 4.3 Pedido repetido (decisão do dono do projeto, 29/11/2026)

A rede do Reddit recusa o **primeiro pedido de cada conexão nova** de clientes como o Savor
(`reqwest` + `rustls`). Isso vale mesmo com cookies válidos: HTTP 403 em HTML. O pedido seguinte,
**na mesma conexão**, passa.

1. O cliente HTTP do Savor (`savor-net`, `NativeHttpClient`) passou a reaproveitar conexões.
   - O pool é por host, pelos mesmos endereços já validados pelo SSRF e pelo mesmo timeout.
   - Antes, cada pedido abria um cliente novo.
2. O extrator faz no máximo **2** pedidos ao JSON. Se o primeiro voltar 403 em HTML, repete uma vez.
3. Se o segundo também falhar:
   - sem cookies: `AuthenticationRequired` (código `4`);
   - com cookies: ver 4.4.
4. Um 403 em **JSON** (`{"reason": "quarantined" | "private" | "gated", "error": 403}`) não é
   repetido. Ele vira `AuthenticationRequired` (código `4`).

### 4.4 Cookie vencido ou recusado (S0177)

Se o Reddit recusar **mesmo com cookies**, o Savor faz **UMA** nova rodada **sem cookies**.
Recusar quer dizer duas coisas: 403 em HTML nas duas tentativas, ou ida para `/login`.

1. Se abrir sem cookies, o recurso sai com o aviso `cookies_expired_warning` em `extra_metadata`.
2. Se não abrir, a saída é `AuthenticationRequired` (código `4`), pedindo que se exporte de novo o `cookies.txt`.
3. São no máximo 4 pedidos ao JSON: 2 com cookie e 2 sem. Não há laço.

Medido em 30/11/2026 com um `reddit_session` inventado:

- o Reddit devolveu 403 HTML, título "Blocked", com o texto "blocked due to a network policy";
- é uma página diferente da do acesso anônimo;
- desta rede, a rodada sem cookies também é recusada, então a saída é código `4`.

**Isto contorna uma proteção do site.** Foi aprovado pelo dono do projeto só para o Reddit, e pode
parar de funcionar a qualquer dia.

---

## 5. Formatos, seleção, título e DRM

- **Vídeo DASH:** `dash-<w>x<h>`, sem áudio, codec do manifesto (`avc1...`).
- **Áudio:** `dash-audio-<id>`, `m4a`.
- **Fallback:** `fallback`, `h264`, sem áudio, com a resolução de `reddit_video.width/height`.
  Entra só se o arquivo não estiver no manifesto.
- **Imagem:**
  - `image-original` (`quality_score` 2);
  - `image-preview` (`quality_score` 1).
- **Título:** campo `title`, com espaços juntados e até 200 caracteres. O filho da galeria ganha `[Item N]`.
- **`extra_metadata`:** `subreddit`, `timestamp` (`created_utc`), `over_18` e `duration` (vídeo).
- **Criador:** `author` (fora `[deleted]`), `author_fullname` e `https://www.reddit.com/user/<author>/`.
- **DRM:** um manifesto com `ContentProtection` diferente de `Clear` vira `DrmProtected` (código `5`).
  O Reddit real não usa DRM; o caso é testado com manifesto sintético.

---

## 6. Erros (`ExtractError`) e códigos da CLI

| Situação | Erro | Código |
|---|---|---|
| 403 HTML duas vezes, sem cookies | `AuthenticationRequired` | 4 |
| Cookies recusados e anônimo recusado (até 4 pedidos) | `AuthenticationRequired` ("exporte de novo") | 4 |
| Cookies recusados, anônimo aceito | sucesso com `cookies_expired_warning` | 0 |
| 403 JSON quarentena / privado / aviso | `AuthenticationRequired` | 4 |
| Redirecionado para `/login` | `AuthenticationRequired` | 4 |
| 404 | `ExtractionFailed` ("não encontrado") | 6 |
| 429 (com `Retry-After` em segundos ou data) | `rate_limit("REDDIT_RATE_LIMITED")`, um pedido só | 6 |
| 5xx | `network("REDDIT_SERVER_ERROR")` | 6 |
| 200 que não é JSON, JSON sem post | `ExtractionFailed` | 6 |
| Post sem vídeo nem imagem | `ExtractionFailed` | 6 |
| Vídeo ainda em processamento | `ExtractionFailed` | 6 |
| Link externo | `UnsupportedUrl` | 2 |
| Rota recusada (feed, perfil, `/s/`, `v.redd.it`) | `UnsupportedUrl` | 2 |
| Manifesto com DRM | `DrmProtected` | 5 |

---

## 7. Fixtures e testes

- **Fixtures:** `fixtures/extractors/reddit/`, gravadas do site real em 29/11/2026.
  - Os JSON foram enxugados: só os campos usados.
  - Sem `modhash` (o token da conta) e sem cookie.
  - Os `.mpd` são os manifestos reais de cada vídeo.
- **Testes sem rede:**
  - `crates/savor-testkit/tests/reddit_extractor_test.rs`: rotas, parser de cada fixture, repetição do pedido, escopo do cookie e matriz de erros;
  - `crates/savor-net/tests/native_client_test.rs`: reaproveitamento da conexão;
  - `crates/savor-cli/tests/cli_tests.rs`: `extractor list` e rotas recusadas.
- **Testes ao vivo (`#[ignore]`, precisam de `SAVOR_REDDIT_COOKIES`):** `reddit_live_*` em
  `crates/savor/tests/integration.rs`.

  ```powershell
  $env:SAVOR_REDDIT_COOKIES = "<caminho do cookies.txt, fora do repositório>"
  ```

  ```powershell
  cargo test --workspace --locked -- --ignored reddit
  ```

- **Prova:** `docs/provas/reddit.md`.

---

## 8. Critérios de Aceite

- **S0176 (feita):** cumprida com download real pela CLI (vídeo, áudio juntado, imagem e galeria),
  com prova em `docs/provas/reddit.md`.
- **S0177 (feita, 30/11/2026):**
  - cookie recusado com uma rodada sem cookies e aviso;
  - matriz de erros completa nos testes sem rede;
  - `--cookies` inexistente ou malformado dá código `4`, sem vazar segredo;
  - os valores dos cookies reais não aparecem no recurso, no plano nem no SQLite (`reddit_live_real_cookies_never_persisted`);
  - canary `REDDIT_CANARY_URL`, `health.json` e `HEALTH.md` com estado `stable`.

## 9. Limitações conhecidas

- Desta rede, nada funciona sem cookies de uma conta do Reddit.
- Depende do pedido repetido (seção 4.3). Se o Reddit mudar a proteção, volta a falhar com código `4` ou `6`.
- Feed, perfil, link `/s/` e `v.redd.it` solto ainda não são suportados.
- O vídeo embutido em post de texto pode declarar 1920x1080 no JSON, mas o manifesto só vai até 1280x720.
  O Savor entrega 1280x720, como o manifesto.
- Conteúdo adulto (`over_18`), quarentena, subreddit privado e subreddit com aviso não foram provados ao vivo.
  - Eles dependem das preferências da conta.
  - O Savor não liga `over18` sozinho.
