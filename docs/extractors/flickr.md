# Extractor Spec: Flickr

Especificação do extrator do Flickr no Savor, no formato do template `31_TEMPLATE_DE_EXTRACTOR.md`.
Reescrita em 30/11/2026 (S0291) com o que foi **medido** no site público; a versão anterior
descrevia API REST, galeria e fotostream que nunca existiram no código (o extrator inventava a URL
da mídia).

Prova do download real: [`docs/provas/flickr.md`](../provas/flickr.md).

---

## 1. Identidade

- **ID do Extrator**: `flickr`
- **Plataforma**: `Flickr`
- **Domínios aceitos** (todos medidos em 30/11/2026):
  - `www.flickr.com`, `flickr.com`, `m.flickr.com` — página da foto ou do vídeo;
  - `flic.kr` — links curtos `/p/<código>` (302 → `photo.gne?short=` → página da foto) e
    `/s/<código>` (álbum, recusado).
- O CDN (`live.staticflickr.com`) não é rota do extrator: um link direto de imagem vai pelo
  `direct_url`.
- **Estado de Maturidade**: `stable` (S0291, 30/11/2026), só para foto e vídeo públicos sem login.
- **Juiz**: `yt-dlp 2026.11.23` (`yt_dlp/extractor/flickr.py`, Unlicense). Ele usa a API REST com a
  chave (`site_key`) do site web, lida a cada download, e **só baixa vídeo** (foto: "not a video").

---

## 2. URLs Suportadas e Normalização

| Tipo de Recurso | Padrão | Exemplo | Resultado |
|---|---|---|---|
| Foto / vídeo | `https://(www.\|m.)flickr.com/photos/<dono>/<id numérico>[/...]` | `https://www.flickr.com/photos/forestwander-nature-pictures/10626286664/` | `MediaKind::Image` ou `MediaKind::Video` |
| Foto por id | `https://www.flickr.com/photo.gne?id=<id>` | `https://www.flickr.com/photo.gne?id=55677639531` | igual ao de cima |
| Link curto | `https://flic.kr/p/<código>` | `https://flic.kr/p/2sQ3ssg` | segue o 302, depois igual a "Foto / vídeo" |
| Álbum | `/photos/<dono>/albums/...`, `/sets/...`, `flic.kr/s/...` | `https://flic.kr/s/aHsmP3x5Ux` | recusado, código 2 |
| Galeria | `/photos/<dono>/galleries/...` | — | recusada, código 2 |
| Perfil / fotostream / favoritos | `/photos/<dono>/`, `/photos/<dono>/favorites`, `/people/<dono>` | `https://www.flickr.com/photos/andreasfery/` | recusado, código 2 |
| Grupo | `/groups/...` | `https://www.flickr.com/groups/flickrfriday/` | recusado, código 2 |

`<dono>` é o apelido (`ian_d`) ou o NSID (`10922353@N03`).

### Regras de normalização (CanonicalUrl)

1. Sufixos de contexto (`/in/photostream/`, `/in/explore-.../`, `/sizes/o/`, `/lightbox/`) e
   parâmetros são descartados: o Savor pede só `https://www.flickr.com/photos/<dono>/<id>/`.
2. O link curto é pedido **sem cookie**; do destino só se aproveita o id (e o dono).
3. A `canonical_url` do recurso é `https://www.flickr.com/photos/<apelido ou NSID>/<id>/`, com o
   dono que a própria página informa.

---

## 3. Tipos de Recurso

- **`MediaKind::Image`**: foto. O original (`o`) quando o dono permite baixar; senão o maior tamanho
  liberado (2K, 3K, 4K, 5K, 6K...). Os outros tamanhos ficam listados como formatos.
- **`MediaKind::Video`**: vídeo. A maior versão que o player público lista (MP4 H.264 + AAC).
- Álbum, galeria, perfil e grupo: **recusados** com código 2 (não provados).

---

## 4. Autenticação e Gestão de Sessão

### 4.1 Modo AnonymousAuth (padrão)

- Páginas públicas, sem conta, sem cookie, `User-Agent: Savor/1.0`. Nenhum User-Agent de navegador,
  nenhum desafio anti-robô medido.
- **Sem a API REST e sem a chave do site.** O yt-dlp pega a `site_key` do site web
  (`hermes_error_beacon.gne`) e chama `flickr.photos.getInfo` e `flickr.video.getStreamInfo`. O
  Savor lê só as páginas públicas, que trazem os mesmos dados.
- O CDN (`live.staticflickr.com`) entrega imagem e vídeo sem cookie e sem `Referer`.

### 4.2 Modo Netscape CookieJar

- Com `--cookies`, o cabeçalho `Cookie` vai **só** nos pedidos de página: a página da foto em
  `www.flickr.com` e, no vídeo, o player em `embedr.flickr.com`. Nunca no link curto `flic.kr`, nos
  links `/play/`, no CDN, em `MediaFormat.http_headers`, no plano ou no SQLite.
- Cookies que o Flickr grava para qualquer visitante (`xb`, `ccc`, `localization`, `flrb`, `flrbp`,
  `flrbgrp`, `flrbgdrp`, `flrbgmrp`, `flrbrst`, `flrbrp`, `flrtags`) não contam como sessão.
  Qualquer outro cookie é tratado como possível sessão.
- Sessão enviada e página com `root.auth = {"signedIn":false}` → recusa silenciosa: sem novo pedido,
  recurso com o aviso `cookies_expired_warning`, e o player do vídeo vai sem cookie.
- HTTP 401/403, ida para a página de login (`identity.flickr.com/login`, `/signin`) ou laço de
  redirecionamento `/siteauth/` ⇄ foto (medido com cookies inventados: o Savor não guarda cookies
  entre saltos, e o `savor-net` para com `REDIRECT_LIMIT`) → UMA nova tentativa sem cookies; se abrir, aviso `cookies_expired_warning`; se não,
  `AuthenticationRequired` (código 4). No máximo 2 pedidos à página.
- Login com conta real **não foi provado** (nenhuma conta usada).

---

## 5. Fluxo de Resolução (sem sandbox de JavaScript)

```mermaid
flowchart TD
    A[URL do Flickr] --> B{Rota}
    B -->|Link curto /p/| C[GET flic.kr/p/código sem cookie, segue 302]
    C --> D
    B -->|Foto / vídeo| D[GET página da foto, Cookie só aqui]
    B -->|Álbum, galeria, perfil, grupo| X[UnsupportedUrl, código 2]
    D --> E[Ler o JSON de modelExport]
    E --> F{photo-models com id = id pedido}
    F -->|não há| N[ExtractionFailed: não encontrada]
    F -->|marca de DRM| R[DrmProtected, código 5]
    F -->|foto| G[Tamanhos no CDN: original ou o maior]
    F -->|mediaType video| H[GET player de twitter:player]
    H --> I[photoSizes: links /play/tipo/segredo/]
    I --> J[ResolvedResource Video]
```

- `modelExport: {...}` é JSON puro dentro do `<script>`; o Savor lê só esse valor JSON (e o
  `root.auth`). Nenhum JavaScript do site é executado (nem no sandbox QuickJS / JsSandbox do projeto).
- O endereço do player vem da própria página (`twitter:player` = `https://embedr.flickr.com/photos/<id>`)
  e é conferido (host e id). Se faltar, falha clara: o Savor não monta o endereço sozinho.
- Os links `/play/` vêm do próprio player (`var photoSizes = [...]`, JSON). Só valem links
  `https://www.flickr.com/photos/<dono>/<id pedido>/play/<tipo>/<segredo hex>/`, sem parâmetros.

---

## 6. Formatos, Qualidades e DRM

### Foto

| `format_id` | Origem | Escolha |
|---|---|---|
| `photo-o` | `sizes.o` (só existe quando o dono permite baixar) | **padrão** quando existe |
| `photo-6k`, `photo-5k`, `photo-4k`, `photo-3k`, `photo-k`, `photo-h`, `photo-l`... | demais `sizes` | o maior em área quando não há `o` |

- Só URLs `https://*.staticflickr.com` viram formato; extensão pelo caminho (`jpg`, `png`, `gif`...).
- Medido: foto `10626286664` com original `5616x3744`; foto `55676805777` sem original, maior
  liberado `2048x1363` (a página também anuncia `oWidth`/`oHeight`, mas não entrega o arquivo).

### Vídeo

| `format_id` | Origem no player | Medido (ffprobe) |
|---|---|---|
| `video-1080p` | `/play/1080p/<segredo>/` | `1920x1080` H.264 + AAC (vídeo `21445515233`) — **padrão** |
| `video-720p`, `video-360p`, `video-288p` | idem | H.264 + AAC |
| `video-appletv`, `video-700`, `video-iphone_wifi` | idem (vídeos antigos, sem largura/altura) | `appletv` = `1270x720` H.264 + AAC (vídeo `5645318632`) |
| `video-orig` | idem | **não apareceu** em nenhum vídeo medido; listado sem codec e não escolhido |

- A escolha segue a altura; sem altura, a ordem de qualidade do yt-dlp (`288p` < `iphone_wifi` <
  `100` < `300` < `700` < `360p` < `appletv` < `720p` < `1080p` < `orig`).
- O link `/play/` responde 302 para o MP4 assinado em `live.staticflickr.com/video/...` (validade de
  ~22 h); o downloader do Savor segue o 302 sem cookie a cada download, então a assinatura nunca
  fica velha no plano.
- O player lista as mesmas versões que a API do yt-dlp (`video.getStreamInfo`), menos a lista HLS.

### Política de DRM

- O Flickr real não usa DRM. Por defesa, marca de DRM na foto (`drm`, `drmType`, `widevine`,
  `fairplay`, `playready`...) vira `ExtractError::DrmProtected` (código 5), sem contorno (ADR-0009).
  Coberto por teste sintético.

---

## 7. Identidade Canônica

- **Plataforma**: `PlatformId::parse("flickr")`
- **Extrator**: `ExtractorId::parse("flickr")`
- **ContentId**: o id numérico da foto, ex. `10626286664`.
- **CanonicalUrl**: `https://www.flickr.com/photos/<apelido ou NSID>/<id>/`.
- **Título**: o título da foto; vazio → `Foto de <nome> no Flickr`.
- **Metadados extras**: descrição, licença (nome), tipo, original disponível, dimensões do
  original, pública, nível de segurança, NSID do dono.

---

## 8. Erros Conhecidos e Mapeamento

| Condição | Resposta medida / tratada | Erro Savor | Código CLI |
|---|---|---|---|
| Id inexistente | HTTP 404 na página (medido) | `ExtractError::ExtractionFailed` ("não encontrada") | 6 |
| Id inexistente por `photo.gne` | 200 em `/photos///` (medido) | `ExtractError::ExtractionFailed` ("não encontrada") | 6 |
| Página sem a foto pedida | — | `ExtractError::ExtractionFailed` ("não encontrada") | 6 |
| 410 | — | `ExtractError::ExtractionFailed` ("não encontrada") | 6 |
| 429 | `Retry-After` repetido só se seguro; sem nova tentativa | `SavorError::rate_limit` (`FLICKR_RATE_LIMITED`) | 6 |
| 5xx | — | `SavorError::network` (`FLICKR_SERVER_ERROR`) | 6 |
| Outro 4xx | — | `ExtractError::ExtractionFailed` ("HTTP n") | 6 |
| Foto privada / restrita sem cookies | ida para `identity.flickr.com/login` (medido no link curto) ou 401/403 | `ExtractError::AuthenticationRequired` | 4 |
| Cookies recusados e anônimo recusado | — | `ExtractError::AuthenticationRequired` | 4 |
| Laço `/siteauth/` com cookies | 302 ⇄ 302 sem fim (medido com cookies inventados) | nova tentativa sem cookies + aviso | 0 |
| Laço de redirecionamento sem cookies | — | `SavorError::network` (`REDIRECT_LIMIT`) | 6 |
| Página sem `modelExport` | — | `ExtractError::ExtractionFailed` ("sem os dados") | 6 |
| Vídeo sem `twitter:player` ou player sem lista | — | `ExtractError::ExtractionFailed` | 6 |
| Link curto inválido | 200 em `/photos///` (medido) | `ExtractError::ExtractionFailed` ("Link curto") | 6 |
| Álbum, galeria, perfil, grupo | — | `ExtractError::UnsupportedUrl` | 2 |
| Marca de DRM | — | `ExtractError::DrmProtected` | 5 |
| `--cookies` inexistente / malformado | — | `COOKIES_FILE_UNREADABLE` / `COOKIES_FILE_INVALID` | 4 |

---

## 9. Fixtures e Testes

Gravadas das páginas públicas reais em 30/11/2026 (sem cookie, `Savor/1.0`) e enxutas: só
`root.auth` e o `modelExport` (foto, privacidade e metatags; sem curtidas, anúncios nem a chave do
site); do player, só `photoSizes` e `photoIds`.

- `fixtures/extractors/flickr/photo_original.html`: foto `10626286664` (CC BY-SA, com original).
- `fixtures/extractors/flickr/photo_no_original.html`: foto `55676805777` (sem original).
- `fixtures/extractors/flickr/video_page.html`: vídeo `21445515233` (CC BY).
- `fixtures/extractors/flickr/video_embed.html`: player público do vídeo `21445515233`.
- Testes sem rede: `crates/savor-testkit/tests/flickr_extractor_test.rs`.
- Testes ao vivo (`#[ignore]`): `flickr_live_*` em `crates/savor/tests/integration.rs`
  (`cargo test --workspace --locked -- --ignored flickr`).

---

## 10. Critérios de Aceite

1. Download real pela CLI, com prova em `docs/provas/flickr.md` (data, comando, endereço, tamanho,
   SHA-256, ffprobe).
2. Ligado em `resolve_resource` e `online_descriptors` (`crates/savor-core/src/execution.rs`).
3. Testes sem rede com fixtures reais; testes ao vivo `flickr_live_*`.
4. Cookies só nas páginas; recusa com aviso ou UMA nova tentativa; nenhum segredo no recurso, plano
   ou SQLite.
5. Canary (`FLICKR_CANARY_URL`), entrada `stable` em `health.json` e linha em `HEALTH.md`.
