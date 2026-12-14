# Extractor Spec: Giphy

Especificação do extrator do Giphy no Savor, no formato do `31_TEMPLATE_DE_EXTRACTOR.md`.
Refeita em 01/12/2026 (S0318) a partir do site real; a versão anterior descrevia uma API com
`api_key`, cookies `giphy_session`/`auth_token` e um download que nunca existiu (o extrator
devolvia o próprio endereço colado como "mídia").

---

## 1. Identidade

- **ID do Extrator**: `giphy`
- **Plataforma**: `Giphy`
- **Domínios Oficiais Suportados**: `giphy.com`, `www.giphy.com`, `media.giphy.com`,
  `media0.giphy.com` a `media4.giphy.com` (o código aceita `media0` a `media9`), `i.giphy.com`,
  `gph.is`
- **Versão do Contrato**: `v1` (descritor `1.0.0`)
- **Estado de Maturidade**: `stable` desde 01/12/2026, com prova em
  [`docs/provas/giphy.md`](../provas/giphy.md).

---

## 2. URLs Suportadas e Normalização

| Tipo de Recurso | Padrão | Exemplo | Resultado |
|---|---|---|---|
| GIF | `giphy.com/gifs/[<título>-]<id>[/html5\|/fullscreen\|/media\|/tile\|/links]` | `https://giphy.com/gifs/tvland-tv-land-betty-white-hot-in-cleveland-zIopIEcaYlfRm` | `MediaKind::Video` (arquivo enviado pelo autor) |
| Sticker | `giphy.com/stickers/[<título>-]<id>` | `https://giphy.com/stickers/1kh0QjVwEX3KMvtwwP` | `MediaKind::Video` (GIF com transparência) |
| Clipe (GIF com som) | `giphy.com/clips/[<título>-]<id>` | `https://giphy.com/clips/bobs-burgers-bob-bobs-burgers-belcher-QA7JVgKrT5x4NGl8z3` | `MediaKind::Video` (MP4 H.264 + AAC) |
| Embed | `giphy.com/embed/<id>`, `/embed/<id>/video`, `/embed/<id>/twitter/iframe` | `https://giphy.com/embed/zIopIEcaYlfRm` | o mesmo item |
| Link curto | `gph.is/<código>`, `gph.is/g/<código>` | `https://gph.is/g/EBOwWQK` | o item para onde o link leva |
| Arquivo no CDN **sem** extensão | `media*.giphy.com/media/[v1.<rastreio>/]<id>`, `i.giphy.com/<id>` | `https://i.giphy.com/zIopIEcaYlfRm` | o mesmo item |
| Arquivo no CDN **com** extensão | `media*.giphy.com/media/.../<arquivo>.<ext>`, `i.giphy.com/<id>.<ext>` | `https://media.giphy.com/media/zIopIEcaYlfRm/giphy.gif` | vai para o `direct_url` (ver §5.3) |
| Perfil, canal, busca, explorar, coleção, listas | `giphy.com/<usuário>[/<coleção>]`, `/channel/...`, `/search/...`, `/explore/...`, `/gifs`, `/stickers`, `/clips`, raiz | — | recusado, código 2 |

O id tem letras e dígitos (medidos de 13 a 18; o código aceita de 6 a 40). O título antes do id e
os parâmetros (`?utm_...`) são descartados: a página pedida é sempre `https://giphy.com/gifs/<id>`.

---

## 3. Tipos de Recurso

Todos saem como `MediaKind::Video` (animação), com `extra_metadata.giphy_type`:

- **`gif`**: GIF animado. O arquivo enviado pelo autor pode ser GIF ou MP4.
- **`sticker`**: GIF com fundo transparente.
- **`clip`**: vídeo curto com som (`type: video` na página).

---

## 4. Autenticação e Gestão de Sessão

- **Modo AnonymousAuth (padrão): sem conta.** Tudo o que é público abre sem login.
  `User-Agent: Savor/1.0`.
- **Sem API e sem `api_key`.** A API pública (`api.giphy.com`) exige uma chave; a dos clipes só
  com aprovação do Giphy. O Savor não usa nenhuma das duas. O yt-dlp 2026.11.23 não tem extrator
  do Giphy.
- **Modo Netscape CookieJar (`--cookies`):** o cabeçalho `Cookie` vai SOMENTE no pedido da página em
  `giphy.com`/`www.giphy.com`. Nunca no `gph.is`, nunca no CDN (`media*.giphy.com`,
  `i.giphy.com`), nunca em `MediaFormat.http_headers`, no plano ou no SQLite.
- Medido em 01/12/2026: com cookies inventados a página volta igual (o Giphy não recusa nem
  aceita de forma visível). Recusa explícita (HTTP 401/403 ou ida para `/login`, `/signin`,
  `/join`) com cookies → UMA nova tentativa sem cookies; abriu → aviso `cookies_expired_warning`;
  não abriu → código 4.

---

## 5. Fluxo de Resolução

### 5.1 Item (GIF, sticker, clipe, embed, CDN sem extensão)

1. `GET https://giphy.com/gifs/<id>` (`Accept: text/html`). Serve os três tipos (medido: o
   clipe também abre por `/gifs/<id>`).
2. A página é Next.js: junta os textos dos blocos `self.__next_f.push([1,"..."])` (o objeto pode
   vir dividido entre dois blocos) e procura o objeto `{"type":"gif|sticker|video","id":"<id>",...}`.
   É o mesmo objeto que a API devolve, com `images` e, no clipe, `video.assets`.
3. Monta os formatos (§6). Não há execução de JavaScript nem sandbox: o texto dos blocos é
   JSON e é lido como dado.

### 5.2 Link curto `gph.is`

1. `GET https://gph.is/<código>` SEM cookies. Medido: `301` para a página do item em
   `giphy.com`; o cliente segue e devolve a página.
2. O endereço final tem de ser uma rota de item em `giphy.com`; senão, "link curto não
   encontrado" (código 6).
3. Sem cookies para `giphy.com`: usa a página já recebida (1 pedido). Com cookies: pede de novo a
   página do item, agora com eles (2 pedidos).

### 5.3 Link direto do CDN com extensão → `direct_url`

O `resolve_resource` manda todo endereço com extensão de arquivo para o `direct_url` antes dos
extratores de site. Medido em 01/12/2026 no CDN do Giphy:

- com `Accept: */*` (o que o download do Savor manda): o arquivo de verdade (`image/gif`,
  `image/webp`, `video/mp4`);
- com `Accept: text/html`: uma página HTML (~60 KB) — só o navegador recebe isso;
- arquivo inexistente: **404** (o download falha; nada é gravado como sucesso).

Diferente do `i.imgur.com` (onde `.gifv` era página HTML e item apagado virava `removed.png`),
aqui o `direct_url` baixa exatamente a versão que o usuário colou. **Decisão:** sem mudança no
`execution.rs`. Quem quiser o melhor arquivo usa o endereço da página.

---

## 6. Formatos, Qualidades e DRM

Escolha padrão do Savor: o de maior altura; no empate, o maior `quality_score`.

**GIF e sticker** (a partir de `images`):

| `format_id` | Origem | Observação | `quality_score` |
|---|---|---|---|
| `source` | `images.source` | **o arquivo enviado pelo autor** (GIF ou MP4); o maior em todos os itens medidos | 40 |
| `4k` | `images.4k.mp4` | quando existe | 35 |
| `hd` | `images.hd.mp4` | MP4 H.264, quando existe (ex.: 1080x1080) | 30 |
| `original-mp4` | `images.original_mp4.mp4` | MP4 H.264, mudo | 20 |
| `original-gif` | `images.original.url` | GIF que o Giphy gera | 10 (sticker: 25) |

**Por que o `source`:** é o original, sem nova compressão, e o de maior resolução (medido:
490x245 contra 480x240; 618x618 contra 480x480; 1080x1080 contra 480x480). O MP4 do Giphy é
menor em bytes, mas é uma cópia reduzida e perde a transparência do sticker. As outras versões
ficam listadas (`--format`).

**Clipe** (a partir de `video.assets`; todos H.264 + AAC, medido com `ffprobe` no `source` e no
`1080p`): `clip-source` (40) e `clip-1080p`/`720p`/`480p`/`360p` (30). As versões de `images` do
clipe são mudas e não entram.

Só são aceitos arquivos HTTPS em `media*.giphy.com` e `i.giphy.com`; o resto é ignorado.

**DRM:** o Giphy não usa. Marca de DRM nos dados (`drm`, `widevine`...) → `DrmProtected`
(código 5), sem contorno.

---

## 7. Identidade Canônica

- `content_id`: o id do Giphy (ex.: `zIopIEcaYlfRm`).
- `canonical_url` (`CanonicalUrl`): o `url` do objeto quando é uma rota de item em `https://giphy.com`; senão
  `https://giphy.com/gifs/<id>`.
- Criador: `user.display_name` (ou o `username`), com `https://giphy.com/<username>/`.
- Miniatura: `images.original_still`.

---

## 8. Erros Conhecidos e Mapeamento

| Situação | Erro (`ExtractError`) | Código CLI |
|---|---|---|
| Página 404/410 (item inexistente, medido) ou `is_removed` | `ExtractionFailed` "não encontrado" | 6 |
| Link curto que não leva a um item | `ExtractionFailed` "Link curto ... não encontrado" | 6 |
| Página sem o objeto do item | `ExtractionFailed` "o site pode ter mudado" | 6 |
| HTTP 429 | `RateLimit` com o `Retry-After` (seguro), sem repetição | rate limit |
| HTTP 5xx | `Network` "HTTP <n>", sem repetição | rede |
| Outro 4xx | `ExtractionFailed` "HTTP <n>" | 6 |
| 401/403/`/login` sem cookies | `AuthenticationRequired` | 4 |
| 401/403/`/login` com cookies, e de novo sem | `AuthenticationRequired` "recusou os cookies" | 4 |
| Marca de DRM | `DrmProtected` | 5 |
| Perfil, canal, busca, explorar, coleção, listas | `UnsupportedUrl` "ainda não suportado" (sem rede) | 2 |
| `--cookies` inexistente ou malformado | `COOKIES_FILE_UNREADABLE`/`INVALID`, sem o valor | 4 |

Não existe conteúdo do Giphy que exija login (medido: tudo o que é público abre sem conta). O
caso "exige login" só foi testado com respostas sintéticas.

---

## 9. Fixtures e Testes

- Fixtures reais enxutas em `fixtures/extractors/giphy/` (01/12/2026, sem cookie): `gif_page`,
  `gif_source_mp4_page`, `sticker_page`, `clip_page` e `not_found_page`. De cada página ficou só o
  objeto do item, em dois blocos `self.__next_f.push` (como no site), sem analytics, sem as
  versões pequenas/WebP e com o usuário resumido. As 3 fixtures JSON inventadas foram apagadas.
- Sem rede: `crates/savor-testkit/tests/giphy_extractor_test.rs`.
- CLI: `crates/savor-cli/tests/cli_tests.rs` (`extractor list/health/show`, rotas recusadas
  código 2, `--cookies` código 4).
- Ao vivo: `cargo test --workspace --locked -- --ignored giphy` (`giphy_live_*` em
  `crates/savor/tests/integration.rs`).

---

## 10. Critérios de Aceite

- [x] Download real pela CLI de GIF, sticker e clipe, com SHA-256 igual ao do CDN.
- [x] Ligado em `resolve_resource` e `online_descriptors`; `GIPHY_CANARY_URL`.
- [x] Cookies só na página de `giphy.com`; recusa → UMA nova tentativa com aviso.
- [x] Matriz de erros tipados; rotas não suportadas código 2 sem rede.
- [x] Nenhum `loop {}` no `giphy.rs`.
- [ ] Login com conta real (nenhuma conta usada).
- [ ] Perfil, canal, busca e coleção (recusados).
