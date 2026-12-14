# Extractor Spec: Imgur

Especificação do extrator do Imgur no Savor, no formato do `31_TEMPLATE_DE_EXTRACTOR.md`.
Refeita em 30/11/2026 (S0294) a partir do site real; a versão anterior descrevia uma API com
`client_id` embutido e um download que nunca existiu.

---

## 1. Identidade

- **ID do Extrator**: `imgur`
- **Plataforma**: `Imgur`
- **Domínios Oficiais Suportados**: `imgur.com`, `www.imgur.com`, `m.imgur.com`, `i.imgur.com`
- **Versão do Contrato**: `v1` (descritor `1.0.0`)
- **Estado de Maturidade**: `stable` desde 30/11/2026, com prova em
  [`docs/provas/imgur.md`](../provas/imgur.md).

---

## 2. URLs Suportadas e Normalização

| Tipo de Recurso | Padrão | Exemplo | Resultado |
|---|---|---|---|
| Item único | `imgur.com/<id>` (com ou sem título antes: `titulo-<id>`), `m.imgur.com/<id>`, `imgur.com/<id>.mp4` | `https://imgur.com/A61SaA1` | `MediaKind::Image` ou `MediaKind::Video` |
| Arquivo no CDN | `i.imgur.com/<id>[s,b,t,m,l,h].<ext>` (`jpg`, `jpeg`, `png`, `gif`, `gifv`, `mp4`, `webm`, `webp`, `avif`) | `https://i.imgur.com/A61SaA1.gifv` | o mesmo que o item único (ver §5.4) |
| Post da galeria | `imgur.com/gallery/<id>`, `/t/<tag>/<id>`, `/topic/<tag>/<id>`, `/r/<sub>/<id>` | `https://imgur.com/t/unmuted/6lAn9VQ` | um item: `Image`/`Video`; vários: `MediaKind::Gallery` |
| Álbum | `imgur.com/a/<id>` (com ou sem título antes) | `https://imgur.com/a/iX265HX` | um item: `Image`/`Video`; vários: `MediaKind::Gallery` |
| Perfil | `imgur.com/user/<nome>[/...]` | — | recusado, código 2 |
| Lista de tag/tópico/subreddit | `imgur.com/t/<tag>`, `/topic/<tag>`, `/r/<sub>` | — | recusado, código 2 |

O id tem 5 a 7 letras ou dígitos. Páginas do site com nome de 5 a 7 letras (`upload`, `signin`,
`search`, `random`...) não são ids. Parâmetros (`?utm_...`) e o título antes do id são descartados.

---

## 3. Tipos de Recurso

- **`MediaKind::Image`**: imagem estática, sempre o arquivo original.
- **`MediaKind::Video`**: vídeo MP4 e GIF animado (o MP4 que o Imgur serve para o GIF é o
  formato preferido; o GIF original fica listado como formato `gif`).
- **`MediaKind::Gallery`**: post ou álbum com mais de um item; os filhos seguem a ordem do autor.

---

## 4. Autenticação e Gestão de Sessão

### 4.1 Modo AnonymousAuth (padrão)

- Sem conta, sem a API `api.imgur.com` e **sem Client-ID**. O yt-dlp 2026.11.23 usa a API com um
  `client_id` fixo do Imgur; o Savor não se passa pelo cliente do site.
- `User-Agent: Savor/1.0`, sem imitar navegador.

### 4.2 Modo Netscape CookieJar

- Com `--cookies`, o cabeçalho `Cookie` vai só nos pedidos de página em `imgur.com` (página do
  item, da galeria e do embed do álbum). Nunca para o CDN `i.imgur.com`, nunca em
  `MediaFormat.http_headers`, no plano ou no SQLite.
- Medido: com cookies de sessão inventados o Imgur devolve a mesma página pública (cache). Recusa
  explícita (HTTP 401/403 ou ida para `/signin`) → UMA nova tentativa sem cookies, com o aviso
  `cookies_expired_warning`; se ainda recusar, `AuthenticationRequired` (código 4). Depois de uma
  recusa, os pedidos seguintes da mesma resolução vão sem cookies.

---

## 5. Fluxo de Resolução

Não há execução de JavaScript nem sandbox: os dados são lidos de metatags e de JSON puro.

### 5.1 Item único

`GET https://imgur.com/<id>` → metatags:
- vídeo/GIF: `twitter:player:stream` (MP4 em `i.imgur.com`) com `twitter:player:width/height`;
  `og:video` com `.gif` é o GIF original;
- imagem: `og:image` sem o `?fb` (o CDN entrega o original; as metatags `og:image:width/height`
  são do recorte de 600x315 do Facebook e não são usadas).
- Item inexistente: o Imgur responde **200** com o esqueleto do site, sem `og:url`, `og:title`
  nem `<title>` → "não encontrado" (código 6).

### 5.2 Post da galeria

`GET https://imgur.com/gallery/<id>` → `window.postDataJSON="..."` (texto JSON com o post:
`media[]` com `url`, tipo, `mime_type`, largura, altura, tamanho e `has_sound`). Se a página não
trouxer o post, tenta o embed do álbum (§5.3) e depois a página do item (§5.1): no máximo 3
páginas, sem laço.

### 5.3 Álbum

`GET https://imgur.com/a/<id>/embed?pub=true` (o embed público que o oEmbed oficial manda
incorporar) → `var images = {"count":N,"images":[...]}` e `var title = '...'`. Sem endereço por
item: o JavaScript do embed monta `//i.imgur.com/<hash><ext>` (imagem) e
`//i.imgur.com/<hash>.mp4` (vídeo); o Savor usa a mesma regra. Álbum inexistente: 404.

### 5.4 Link direto `i.imgur.com`

O `resolve_resource` manda todo endereço com extensão de arquivo para o `direct_url` antes de
consultar os extratores de site, **exceto o host exato `i.imgur.com`** (commit separado
`fix(core)`, aprovado pela sessão de integração em 30/11/2026). Motivo, medido: no CDN,
`i.imgur.com/<id>.gifv` é uma página HTML (8.306 bytes) e um item apagado redireciona para
`removed.png` (503 bytes); pelo `direct_url` os dois eram gravados como download com sucesso.
Pelo extrator, o endereço vira o item `<id>` e é resolvido pela página (§5.1): imagem que existe
sai no original do `i.imgur.com`, `.gifv` sai como MP4 e item apagado dá "não encontrado"
(código 6). Custo: um pedido à página antes do CDN. Qualquer outro host com extensão de arquivo
continua no `direct_url`.

---

## 6. Formatos, Qualidades e DRM

- `mp4`: MP4 H.264 em `i.imgur.com` (`acodec` `aac` quando o item tem som, `none` quando não tem,
  desconhecido na página do item avulso). Preferido.
- `gif`: GIF original (alternativa).
- `original`: imagem original (`jpg`, `png`...).
- **DRM**: o Imgur não usa. Marca de DRM nos dados (`drm`, `widevine`, `fairplay`, `playready`...)
  → `ExtractError::DrmProtected` (código 5), sem contorno (ADR-0009).

---

## 7. Identidade Canônica

- **Plataforma** e **Extrator**: `imgur`.
- **ContentId**: o id do item (`A61SaA1`) ou do post/álbum (`6lAn9VQ`); filhos com o id de cada item.
- **CanonicalUrl**: `https://imgur.com/<id>`, `https://imgur.com/gallery/<id>` ou
  `https://imgur.com/a/<id>`.

---

## 8. Erros Conhecidos e Mapeamento

| Condição | Resposta medida | Erro Savor | Código CLI |
|---|---|---|---|
| Item inexistente | 200 com esqueleto do site | `ExtractError::ExtractionFailed` ("não encontrado") | 6 |
| Álbum inexistente / removido | 404 / 410 | `ExtractError::ExtractionFailed` ("não encontrado") | 6 |
| Limite de pedidos | 429 (+ `Retry-After`) | `SavorError` `RATE_LIMIT` (`IMGUR_RATE_LIMITED`), sem repetir | 6 |
| Erro do servidor | 5xx | `SavorError` `NETWORK` (`IMGUR_SERVER_ERROR`) | 6 |
| Outro 4xx | 4xx | `ExtractError::ExtractionFailed` | 6 |
| Acesso recusado | 401 / 403 / `/signin` | `ExtractError::AuthenticationRequired` | 4 |
| Adulto que exige login | post `is_mature` sem mídia (sintético) | `ExtractError::AuthenticationRequired` | 4 |
| DRM | marca de DRM (sintético) | `ExtractError::DrmProtected` | 5 |
| Perfil, tag, tópico, subreddit | — (sem rede) | `ExtractError::UnsupportedUrl` | 2 |
| `--cookies` inexistente ou malformado | — | `COOKIES_FILE_UNREADABLE` / `COOKIES_FILE_INVALID` (sem vazar) | 4 |

---

## 9. Fixtures e Testes

- `fixtures/extractors/imgur/` (gravadas do site real em 30/11/2026, sem cookie, enxutas):
  `media_video_page.html` (`A61SaA1`), `media_mp4_page.html` (`zV03bd5`),
  `media_image_page.html` (`2ixBxKK`), `not_found_page.html` (esqueleto),
  `gallery_album_page.html` (`6lAn9VQ`), `gallery_gif_page.html` (`YcAQlkx`),
  `album_embed_gifs.html` (`iX265HX`), `album_embed_images.html` (`j6Orj`).
- Testes sem rede: `crates/savor-testkit/tests/imgur_extractor_test.rs`.
- Testes ao vivo (`#[ignore]`): `imgur_live_*` em `crates/savor/tests/integration.rs`.
- CLI: `crates/savor-cli/tests/cli_tests.rs` (`extractor list/health/show`, rotas recusadas,
  `--cookies`).

---

## 10. Critérios de Aceite

1. Download real pela CLI de imagem original, GIF/MP4, post da galeria e álbum (prova em
   `docs/provas/imgur.md`).
2. Ligado em `resolve_resource` e `online_descriptors`.
3. Cookies escopados às páginas de `imgur.com`, com uma nova tentativa sem cookies.
4. Matriz de erros tipados e rotas recusadas com código 2.
5. `IMGUR_CANARY_URL`, `stable` em `health.json` e `HEALTH.md`.
