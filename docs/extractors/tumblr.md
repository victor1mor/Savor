# Extractor Spec: Tumblr

Ficha do extrator `tumblr` do Savor. Reescrita em 01/12/2026 (S0324) com o que foi medido no site
real; a versão anterior descrevia uma API e fixtures que nunca existiram. Prova:
[`docs/provas/tumblr.md`](../provas/tumblr.md).

---

## 1. Identidade

- **ID do extrator:** `tumblr`
- **Plataforma:** Tumblr
- **Hosts aceitos:** `tumblr.com`, `www.tumblr.com` e os blogs `<nome>.tumblr.com`.
- **Hosts que NÃO são do extrator:** o CDN de mídia (`*.media.tumblr.com`, ex.: `64.media.tumblr.com`,
  `va.media.tumblr.com`) — link direto de arquivo vai para o `direct_url` —, `api.tumblr.com`,
  `assets.tumblr.com` e `embed.tumblr.com`.
- **Estado de maturidade:** `stable` desde 01/12/2026 (S0324), só para posts públicos sem login.

---

## 2. URLs Suportadas e Normalização

| Tipo | Padrão | Exemplo | Resultado |
|---|---|---|---|
| Post (endereço novo) | `https://www.tumblr.com/<blog>/<id>[/<título>]` | `https://www.tumblr.com/nasa/828471464226406400` | imagem, vídeo ou galeria |
| Post (endereço do blog) | `https://<blog>.tumblr.com/post/<id>[/<título>]` | `https://maskofthedragon.tumblr.com/post/626907179849564160` | idem (lido pela página canônica) |
| Blog inteiro, tag, busca, painel, explorar | `www.tumblr.com/<blog>`, `/tagged/...`, `/search/...`, `/dashboard`, `<blog>.tumblr.com/` | `https://www.tumblr.com/tagged/space` | recusado, código 2 "ainda não suportado", sem rede |

Normalização: o blog vai para minúsculas; título, `?source=share` e outros parâmetros saem. A página
pedida é sempre `https://www.tumblr.com/<blog>/<id>`.

---

## 3. Tipos de Recurso

- `MediaKind::Image` — post com uma imagem (GIF incluído).
- `MediaKind::Video` — post com um vídeo hospedado no próprio Tumblr.
- `MediaKind::Gallery` — post com várias mídias; filhos `<id>_1`, `<id>_2`... na ordem em que o post é
  mostrado.

Ordem: primeiro o `trail` (post original e reblogs anteriores), depois o conteúdo do próprio post;
dentro de cada parte, as linhas do `layout` `rows` quando houver. Reblog: as mídias vêm do post
original, e cada filho leva o blog autor (`author_blog`).

Vídeo de outro site (YouTube etc.): não é baixado pelo Tumblr. Vai para
`extra_metadata.external_embeds`; se o post só tiver isso, sai código 2 com o endereço original.
Áudio nativo do Tumblr: não suportado ainda (fica em `skipped_blocks`).

---

## 4. Autenticação e Gestão de Sessão

### 4.1 AnonymousAuth (padrão)

Sem conta, sem cookie, sem a API e sem chave. `User-Agent: Savor/1.0`.

O yt-dlp 2026.11.23 lê o `API_TOKEN` do app web na página de login para chamar a API (se passa pelo
cliente do site) e pede a página do blog com o `User-Agent` do WhatsApp. O Savor não faz nenhum dos dois.

### 4.2 Cookies Netscape (`--cookies`)

- O cabeçalho `Cookie` vai SOMENTE no pedido da página em `www.tumblr.com`. Nunca no CDN, nunca em
  `MediaFormat.http_headers`, no plano ou no SQLite.
- Página com `isLoggedIn: false` apesar dos cookies (medido com cookies inventados) → o post sai com o
  aviso `cookies_expired_warning`.
- Recusa explícita (401/403, ida para `/login`, `/login_required`, `/safe-mode`) com cookies → UMA nova
  tentativa sem cookies: aviso se abrir, código 4 se não abrir.
- Login com conta real: não provado (nenhuma conta usada).

### 4.3 Conteúdo sensível/adulto

Post marcado (`isNsfw`, rótulo da comunidade, `classification` diferente de `clean`, blog adulto ou com
senha) sem sessão aberta → código 4, sem contorno. Só testado com casos sintéticos.

---

## 5. Fluxo de Resolução (sem sandbox)

```mermaid
flowchart TD
    A[URL do Tumblr] --> B{Rota}
    B -->|blog, tag, busca, painel| R[Código 2, sem rede]
    B -->|post| C[GET www.tumblr.com/blog/id]
    C -->|404, 410, postPermalinkIsMissing| N[Não encontrado]
    C -->|login, login_required, safe-mode, 401, 403| L[Código 4 ou 1 nova tentativa sem cookies]
    C -->|desafio anti-robô| D[Erro, sem resolver]
    C -->|200| E[Ler ___INITIAL_STATE___]
    E --> F[trail + content na ordem do layout]
    F --> G[Imagem, vídeo ou galeria]
```

**Sandbox JS:** não é usada. O estado da página é JSON puro em
`<script type="application/json" id="___INITIAL_STATE___">`; nada é executado.

**Desafio anti-robô:** medido em 01/12/2026, `<blog>.tumblr.com/post/<id>` responde 403 com um
desafio em JavaScript ("Checking your browser"). O Savor não resolve o desafio e não pede essa página:
lê o mesmo post em `www.tumblr.com/<blog>/<id>`, o endereço canônico que o próprio Tumblr declara
(`canonicalUrl`, `og:url`). Se a página canônica também vier com o desafio, o Savor para com erro.

---

## 6. Formatos, Qualidades e DRM

- **Imagem:** a maior variante de `media[]` (maior área; empate → `hasOriginalDimensions`). Extensão
  segundo o que o CDN entrega: `.pnj` → `jpg`, `.gifv` → `gif` (medido com `Accept: */*`).
- **Vídeo:** `media.url` primeiro (a melhor que a página oferece: `_720.mp4`, `/s720/...mov`), o `url`
  do bloco depois, se for outro arquivo. Altura tirada do nome (`_720`, `s720`); largura proporcional à
  do envio (o NPF traz a medida do envio, não a do arquivo).
- **Não usado:** o CDN também tem uma versão maior do vídeo sem sufixo (1920x1080 no vídeo da prova) e o
  `.png` original das imagens `.pnj`, mas nenhuma página pública aponta esses endereços. O Savor não os
  monta (decisão pendente do dono).
- **DRM:** o Tumblr não usa. Marca de DRM nos dados → `ExtractError::DrmProtected` (código 5), sem
  contorno.

---

## 7. Identidade Canônica

- `PlatformId` e `ExtractorId`: `tumblr`.
- `ContentId`: o id do post; filhos de galeria `<id>_<n>`.
- `CanonicalUrl`: `https://www.tumblr.com/<blog>/<id>`.

---

## 8. Erros Conhecidos e Mapeamento

| Condição | Resposta medida | Erro Savor | Código CLI |
|---|---|---|---|
| Post inexistente | 200 com `postPermalinkIsMissing: true` | `ExtractError::ExtractionFailed` "não encontrado" | 6 |
| Blog inexistente | 404 | `ExtractError::ExtractionFailed` "não encontrado" | 6 |
| Blog só para quem tem conta | 302 para `/login_required/<blog>` | `ExtractError::AuthenticationRequired` | 4 |
| Sensível/adulto sem sessão | (sintético) | `ExtractError::AuthenticationRequired` | 4 |
| Limite de pedidos | 429 + `Retry-After` | `SavorError::rate_limit` (sem repetir) | — |
| Erro do servidor | 5xx | `SavorError::network` | — |
| Desafio anti-robô | 403 "Checking your browser" | `ExtractError::ExtractionFailed` "anti-robô" | 6 |
| Só vídeo de outro site | 200 | `ExtractError::UnsupportedUrl` com o endereço original | 2 |
| Blog, tag, busca, painel | — (sem rede) | `ExtractError::UnsupportedUrl` | 2 |
| DRM | (sintético) | `ExtractError::DrmProtected` | 5 |

---

## 9. Fixtures e Testes

- `fixtures/extractors/tumblr/`: páginas reais de 01/12/2026, enxutas (só o estado com os campos que o
  extrator lê; sem `API_TOKEN`, sem `csrfToken`, sem cookie):
  `post_video.html`, `post_image.html`, `post_mixed_gallery.html`, `post_gif_and_pnj.html`,
  `post_reblog_images.html`, `post_external_youtube.html`, `post_missing.html` e
  `blog_challenge_page.html` (começo da página de desafio).
- Testes sem rede: `crates/savor-testkit/tests/tumblr_extractor_test.rs`.
- Testes ao vivo: `tumblr_live_*` em `crates/savor/tests/integration.rs`
  (`cargo test --workspace --locked -- --ignored tumblr`).
- CLI: `test_cli_*tumblr*` em `crates/savor-cli/tests/cli_tests.rs`.

---

## 10. Critérios de Aceite

1. Download real pela CLI de vídeo, imagem, galeria e reblog, com SHA-256 igual ao do CDN
   (`docs/provas/tumblr.md`).
2. Ligado em `resolve_resource` e `online_descriptors`; `TUMBLR_CANARY_URL` e entrada `stable` em
   `health.json`/`HEALTH.md`.
3. Cookies só no pedido da página; aviso e no máximo uma nova tentativa.
4. Matriz de erros tipados e rotas recusadas com código 2.
