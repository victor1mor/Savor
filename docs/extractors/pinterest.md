# Extractor Spec: Pinterest

Ficha do extrator do Pinterest. Reescrita em 30/11/2026 (S0180) a partir do site real e do
extrator do `yt-dlp 2026.11.23` (só como estudo). A ficha anterior descrevia uma API e fixtures
que o código nunca acessava.

---

## 1. Identidade

- **ID do extrator:** `pinterest`
- **Plataforma:** Pinterest
- **Domínios:**
  - `pinterest.com`, `www.pinterest.com` e os domínios regionais (`br.pinterest.com`,
    `pinterest.ca`, `pinterest.co.uk`... a mesma lista do yt-dlp);
  - `pin.it` (link curto);
  - `i.pinimg.com`, `v.pinimg.com` e `v1.pinimg.com` (CDN de imagem e de vídeo: só servem a mídia;
    um endereço do CDN que chegue a este extrator é recusado com código `2`).
- **Estado de maturidade:** `stable` desde 30/11/2026 (S0181), só para pins públicos sem login.
  Ver `docs/extractors/health.json` e `docs/extractors/HEALTH.md`.
- **Canary:** `https://www.pinterest.com/pin/463237511682560904/` (`savor extractor show pinterest`).
- **Prova:** `docs/provas/pinterest.md`.

---

## 2. URLs

| Tipo | Exemplo real | Resultado |
|---|---|---|
| Pin de imagem | `https://www.pinterest.com/pin/463237511682560904/` | `MediaKind::Image` (arquivo original) |
| Pin de vídeo | `https://www.pinterest.com/pin/664281013778109217/` | `MediaKind::Video` (MP4 até 1080x1920, com som) |
| Story pin / idea pin de 1 página | `https://www.pinterest.com/pin/1084663891475263837/` | `MediaKind::Video` ou `MediaKind::Image` |
| Story pin de várias páginas | `https://www.pinterest.com/pin/299559812728280266/` | `MediaKind::Gallery` (um item por página) |
| Pin com "slug" | `https://www.pinterest.com/pin/spiral-galaxy-...--463237511682560904/` | igual ao pin |
| Domínio regional | `https://br.pinterest.com/pin/463237511682560904/` | igual ao pin |
| Link curto | `https://pin.it/5xT3Kd2` | segue o redirecionamento até o pin |
| Board | `https://www.pinterest.ca/mashal0407/cool-diys/` | recusado, código `2` |
| Perfil | `https://www.pinterest.com/nasa/`, `/nasa/_created/` | recusado, código `2` |
| Link do CDN fora de arquivo (`.m3u8`) | `https://v1.pinimg.com/videos/mc/hls/.../x.m3u8` | recusado, código `2` |

Link direto de arquivo (`https://i.pinimg.com/originals/....jpg`, `...mp4`) não passa por aqui:
vai para o extrator de link direto.

Board e perfil seriam `MediaKind::Channel` (listas com `bookmark`); ainda não suportados.

### Normalização canônica

- Toda URL de pin vira `https://www.pinterest.com/pin/<id>/` (`CanonicalUrl`). O id é só dígitos.
- Parâmetros (`utm_*`, `invite_code`, `sfo`...) e o "slug" antes de `--` são descartados.
- O `pin.it` é seguido sem cookie; do destino (`/pin/<id>/sent/?invite_code=...`) só se usa o id.
- Rotas do sistema (`login`, `ideas`, `search`, `settings`...) não viram usuário nem board.

---

## 3. Como o extrator lê o pin

1. Pede a página pública `https://www.pinterest.com/pin/<id>/` com `User-Agent: Savor/1.0`.
   - Sem User-Agent de navegador, sem cabeçalho especial, sem conta.
   - A API `resource/PinResource/get` (a que o yt-dlp usa) **não** é usada: ela só responde com o
     cabeçalho interno `X-Pinterest-PWS-Handler` do site (medido: sem ele, 403
     "Invalid Resource Request").
2. Lê os dados do pin na própria página. Medido em 30/11/2026, a página vem em uma de três formas:
   - **Forma principal (~90%):** blocos
     `window.__PWS_RELAY_REGISTER_COMPLETED_REQUEST__("<consulta>", {json})` com
     `data.v3GetPinQueryv2.data` em `camelCase`. Cada bloco traz parte dos campos; o extrator junta
     os blocos do mesmo pin (`entityId`).
   - **Forma "redux" (~10%, só vista em pin de imagem e de vídeo):** o JSON de
     `<script id="__PWS_INITIAL_PROPS__">`, em `initialReduxState.pins.<id>`, em `snake_case`
     (o mesmo formato da API). O extrator converte para os nomes da forma principal.
   - **Erro do próprio site:** `INTERNAL GRAPHQL ERROR` ou `PinResource` com erro 403 (código interno
     6427) dentro da página. Vira erro de servidor (código `6`).
3. Monta o recurso, sem baixar a mídia. Não há JavaScript para executar: o extrator não usa o
   sandbox (`JsSandbox` / QuickJS).

---

## 4. Formatos

### Vídeo (`videos.videoList`, ou cada página de story pin em `videoDataV2.*`)

Medido com `ffprobe` em 30/11/2026:

| Chave | Arquivo | O que é | Como entra |
|---|---|---|---|
| `v720P` (`V_720P`) | `v1.pinimg.com/videos/mc/720p/....mp4` | MP4 H.264 + AAC na **maior** resolução do pin (até 1080x1920, apesar do nome) | `mp4-original`, com a resolução do JSON; é o escolhido |
| `vEXP3`..`vEXP6` | `.../mc/expMp4/..._t1..t4.mp4` | MP4 H.264 + AAC **menores** do que o JSON diz | `mp4-vexpN`, sem resolução (o JSON repete a do original) |
| `vEXP7` | o mesmo arquivo do `v720P` | — | descartado (repetido) |
| `vHLSV4`, `vHLSV3MOBILE` | `.../mc/hls/....m3u8` | manifesto HLS (até 720p) | `hls-*`, `Protocol::Hls`; só usado se faltar MP4 |

O MP4 já traz o som: não há junção de áudio. A música separada de alguns story pins
(`StoryPinMusicBlock`) não vem na página anônima e não é baixada.

### Imagem

| Campo | Arquivo | Como entra |
|---|---|---|
| `images_orig` | `i.pinimg.com/originals/...` | `image-original`, com a resolução do JSON; é o escolhido |
| `images_736x` | `i.pinimg.com/736x/...` | `image-736x`, sem resolução (para o original ganhar) |
| página de story pin | `images_orig` / `images_1200x` / `images_750x` do bloco | o maior que a página informa |

Story pin de uma página só de imagem usa o `images_orig` do pin (o bloco só traz 736x).

Só entram URLs `https://` do `pinimg.com`; qualquer outro endereço no JSON é ignorado.

### DRM

O Pinterest real não usa DRM. Por defesa, se o JSON do pin trouxer uma marca de DRM (`drm`,
`isDrm`, `drmType`...), o extrator recusa com `ExtractError::DrmProtected` (código `5`). Nada é
contornado (ADR-0009).

---

## 5. Autenticação

- **Modo anônimo (`AnonymousAuth`), o único provado:** pins públicos abrem sem login e sem cookie.
- **Cookies Netscape (`--cookies`, S0181):** o cabeçalho `Cookie` vai SOMENTE no pedido da página
  do pin em `www.pinterest.com`. Nunca no `pin.it`, no CDN (`pinimg.com`), em
  `MediaFormat.http_headers`, no `DownloadPlan`, no `--dry-run` ou no SQLite.
  - Sessão = cookie `_pinterest_sess`, ou `_auth` diferente de `0`.
  - **Recusa explícita** (HTTP 401/403 ou ida para `/login`): UMA nova tentativa SEM cookies. Se
    abrir, o recurso sai com o aviso `cookies_expired_warning` (a CLI mostra "Aviso: ..."); se não,
    `AuthenticationRequired` (código `4`) pedindo um `cookies.txt` novo.
  - **Recusa silenciosa** (medida em 30/11/2026 com `_pinterest_sess` inventado): HTTP 200 com a
    página anônima (`is_authenticated: false`). A página já é a anônima, então não há novo pedido:
    o recurso sai com o mesmo aviso; se o pin pedir login (muro), código `4` pedindo cookies novos.
  - No máximo 2 pedidos à página, sem laço.
  - `--cookies` inexistente ou malformado: código `4`, sem mostrar valor de cookie.
- **Muro de login (`AuthGateBlocked`):** em ~3% dos pedidos do Savor (6 de 180 em 30/11/2026, sem
  padrão), o Pinterest devolve o pin como "bloqueado para visitante". O extrator **não repete** o
  pedido para driblar isso: devolve `PINTEREST_LOGIN_WALL` (código `4`), dizendo para tentar de
  novo ou usar `--cookies`. Repetir automaticamente depende de decisão do dono do projeto.

---

## 6. Identidade canônica

- **Plataforma:** `PlatformId::parse("pinterest")`
- **ContentId:** o id numérico do pin. Itens de story pin: `<id>_<n>` (n a partir de 1).
- **CanonicalUrl:** `https://www.pinterest.com/pin/<id>/` (também nos itens da galeria).
- **Título:** `title`, senão `gridTitle`, senão `closeupUnifiedTitle`, senão
  `Pin do Pinterest <id>`. Itens: `<título> [Item n]`.
- **Autor:** `closeupAttribution`, senão `pinner` (nome, id e `https://www.pinterest.com/<usuário>/`).

---

## 7. Erros (`ExtractError` → código da CLI)

| Situação (medida ou sintética) | Erro | Código |
|---|---|---|
| Pin inexistente (`PinNotFound`, ou HTTP 404/410) | `ExtractionFailed` "não encontrado" | `6` |
| Muro de login (`AuthGateBlocked`) | `PINTEREST_LOGIN_WALL` (`AuthenticationRequired`) | `4` |
| Erro interno do site na página | `PINTEREST_SITE_ERROR` (rede, pode tentar de novo) | `6` |
| HTTP 401/403 ou `/login` sem cookies | `AuthenticationRequired` "sem login" | `4` |
| Cookies recusados e pin não abre sem login | `AuthenticationRequired` "recusou os cookies" | `4` |
| Cookies recusados e pin abre sem login | sucesso com aviso `cookies_expired_warning` | `0` |
| HTTP 429 | `PINTEREST_RATE_LIMITED` (cita o `Retry-After` em segundos ou data; texto inseguro não é repetido), sem repetição | `6` |
| HTTP 5xx | `PINTEREST_SERVER_ERROR` | `6` |
| Outro HTTP 4xx | `ExtractionFailed` "HTTP n" | `6` |
| Página sem os dados do pin | `ExtractionFailed` "sem os dados" | `6` |
| Pin com vídeo de outro site (Vimeo, YouTube) | `UnsupportedUrl`, com o endereço sem segredo | `2` |
| Board, perfil, CDN, carrossel (sintético) | `UnsupportedUrl` "ainda não suportado" | `2` |
| Link curto inválido (cai na página inicial) | `ExtractionFailed` | `6` |
| Link curto para fora do Pinterest | `UnsupportedUrl`, endereço sem segredo | `2` |
| Marca de DRM (sintético) | `DrmProtected` | `5` |

---

## 8. Fixtures e testes

- **Fixtures reais** em `fixtures/extractors/pinterest/*.html`, gravadas em 30/11/2026 e enxutas
  (só os blocos do pin e os campos usados; do `__PWS_DATA__` só `is_authenticated`; sem IP, região,
  id de visitante ou cookie):
  `image_single`, `video_mp4`, `story_video_single`, `story_video_pages`, `story_image_single`,
  `embed_vimeo`, `not_found`, `login_wall`, `graphql_error`, `redux_image_single`,
  `redux_video_mp4`, `redux_page_error`.
- **Testes sem rede:** `crates/savor-testkit/tests/pinterest_extractor_test.rs`.
- **Testes ao vivo** (`#[ignore]`, `cargo test --workspace --locked -- --ignored pinterest`):
  `pinterest_live_*` em `crates/savor/tests/integration.rs`.

---

## 9. Não suportado / não provado

- Board e perfil (`MediaKind::Channel`): recusados, código `2`.
- Carrossel: nenhum foi achado ao vivo; se aparecer, é recusado (código `2`) em vez de baixar só a
  capa.
- Story pin na forma "redux": nunca apareceu em 60 pedidos por pin; a conversão segue o formato da
  API (`block_type`, `video.video_list`, `image.images`) e não foi provada.
- Música separada de story pin: não baixada.
- Login com conta real: não provado (nenhuma conta nem cookie real usados; só cookies inventados).

---

## 10. Critérios de Aceite

1. Pin de imagem, de vídeo, story pin e `pin.it` baixam de verdade pela CLI (prova em
   `docs/provas/pinterest.md`).
2. Testes sem rede com fixtures reais; testes ao vivo `pinterest_live_*`.
3. Nenhuma URL de mídia inventada: toda URL vem do JSON da página.
4. Rotas não suportadas recusadas com código `2` e mensagem "ainda não suportado".
