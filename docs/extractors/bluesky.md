# Bluesky

## Identidade

A equipe do Savor mantém o extrator `bluesky` para o Bluesky, contrato v1.
O estado `stable` na versão 0.5.0 cobre a mídia nativa de uma publicação
pública individual em `bsky.app`.

## URLs suportadas

| Entrada | Exemplo fictício | Resultado |
| --- | --- | --- |
| Publicação por domínio | `https://bsky.app/profile/exemplo.test/post/3kkkkkkkkkk22` | Imagem, vídeo ou galeria |
| Publicação por DID | `https://bsky.app/profile/did:plc:aaaaaaaaaaaaaaaaaaaaaaaa/post/3kkkkkkkkkk22` | Mesma identidade para o mesmo registro |
| Perfil | `https://bsky.app/profile/exemplo.test` | Recusa local |
| Lista de perfis | `https://bsky.app/profile/exemplo.test/lists/3kkkkkkkkkk22` | Recusa local |
| Feed | `https://bsky.app/profile/exemplo.test/feed/3kkkkkkkkkk22` | Recusa local |

Aceita HTTP e HTTPS em `bsky.app`, domínio ou DID (`did:plc` ou `did:web`
com domínio simples), chave TID de 13 caracteres e barra final opcional.

## Tipos de recurso

| Tipo | Dados do registro | Formato |
| --- | --- | --- |
| Foto ou sequência de até 4 fotos | `images[].image` | Original JPEG, PNG ou WebP |
| Vídeo | `video` | MP4 original com as faixas presentes no arquivo |
| Galeria nativa de até 20 fotos | `gallery.items[].image` | Imagens originais na ordem publicada |

### Lives, playlists e galerias

Verificação de 16/12/2026 nos [180 esquemas públicos do serviço](https://github.com/bluesky-social/atproto/tree/a0c2f47a56d4fb335e5f93a60a6cab85a19a0b7d/packages/bsky/lexicons/app/bsky)
e em respostas anônimas. Não foi identificada uma live hospedada pelo Bluesky
nem uma playlist nativa com vários vídeos.

- **LIVE.** O [selo do perfil](https://bsky.social/about/blog/01-26-2026-whats-next-at-bluesky)
  usa [`app.bsky.actor.status#live`](https://github.com/bluesky-social/atproto/blob/a0c2f47a56d4fb335e5f93a60a6cab85a19a0b7d/packages/bsky/lexicons/app/bsky/actor/status.json#L13-L22).
  O [aplicativo abre o endereço externo](https://github.com/bluesky-social/social-app/blob/97739cf96baa73b4eb97f0697a6380bb8eb962cb/src/features/liveNow/components/LiveStatusDialog.tsx#L191-L194).
  Em `getFeed` e `getProfiles`, um status ativo e um inativo apontaram ao
  Streamplace. O Savor ignora o selo, preserva a mídia da publicação e
  não segue cartões de transmissão.
- **Listas e feeds.** Cada [item de lista](https://github.com/bluesky-social/atproto/blob/a0c2f47a56d4fb335e5f93a60a6cab85a19a0b7d/packages/bsky/lexicons/app/bsky/graph/listitem.json#L11-L17)
  identifica uma conta. Com limite 10, `getList` retornou dez perfis e
  [`getListFeed`](https://github.com/bluesky-social/atproto/blob/a0c2f47a56d4fb335e5f93a60a6cab85a19a0b7d/packages/bsky/lexicons/app/bsky/feed/getListFeed.json#L42-L46)
  retornou dez publicações. A [tela de vídeos](https://github.com/bluesky-social/social-app/blob/97739cf96baa73b4eb97f0697a6380bb8eb962cb/src/screens/VideoFeed/index.tsx#L202-L255)
  seleciona publicações de um autor ou gerador de feed. A consulta
  `getAuthorFeed` com `posts_with_media` encontrou sete vídeos distintos
  em 35 entradas. O feed oficial de vídeos consultado respondeu HTTP 401.
- **HLS.** Somente o [esquema de vídeo](https://github.com/bluesky-social/atproto/blob/a0c2f47a56d4fb335e5f93a60a6cab85a19a0b7d/packages/bsky/lexicons/app/bsky/embed/video.json#L46-L49)
  contém `playlist`. É a URI do manifesto de um único vídeo. Na amostra,
  as variantes 640 × 360 e 1280 × 720 tinham o mesmo CID, 32 segmentos
  cada, duração de 187,56 s, tipo `VOD` e `#EXT-X-ENDLIST`. O extrator
  exige o MP4 original mesmo quando o manifesto está disponível.
- **Galerias.** O [esquema nativo](https://github.com/bluesky-social/atproto/blob/a0c2f47a56d4fb335e5f93a60a6cab85a19a0b7d/packages/bsky/lexicons/app/bsky/embed/gallery.json)
  declara apenas `#image` e `#viewImage`. O limite do esquema é 20 itens.
  O [cartão externo de galeria](https://github.com/bluesky-social/atproto/blob/a0c2f47a56d4fb335e5f93a60a6cab85a19a0b7d/packages/bsky/lexicons/app/bsky/embed/external.json)
  também só declara imagens. Uma [citação com mídia](https://github.com/bluesky-social/atproto/blob/a0c2f47a56d4fb335e5f93a60a6cab85a19a0b7d/packages/bsky/lexicons/app/bsky/embed/recordWithMedia.json)
  pode conter um vídeo ou uma galeria como alternativas separadas.

## Autenticação

Acesso anônimo com `Savor/1.0`, sem credenciais, chaves ou navegador.
O extrator ignora cookies Netscape, inclusive expirados.

## Fluxo de resolução

Uma chamada GET a `public.api.bsky.app/xrpc/app.bsky.feed.getPostThread`
usa a URI `at://<ator>/app.bsky.feed.post/<tid>`, `depth=0` e `parentHeight=0`.
Sem paginação ou JavaScript. Confere a publicação, o autor e a correspondência entre
`thread.post.record.embed` e a representação pública em `thread.post.embed`.
Em `recordWithMedia`, usa apenas a mídia própria. Ignora citações, cartões
externos, avatares, capas e respostas.

## Formatos

Cada arquivo usa `Protocol::Direct` em `https://bsky.social/xrpc/com.atproto.sync.getBlob`,
com o DID validado e o CID do arquivo. O transporte comum segue os redirecionamentos.
O plano conserva a rota pública, sem guardar o destino temporário. A renovação
reutiliza a rota. O tamanho vem de `size` e as dimensões de `aspectRatio`
quando disponíveis. Sem legendas externas, capítulos, transmissões ou conversão.
Se faltar um original válido, a resolução falha sem reduzir a qualidade
ou entregar uma galeria parcial.

## Identidade e deduplicação

A URL canônica usa HTTPS e o ator em minúsculas, sem barra final, consulta
ou fragmento. A chave de arquivo é `bluesky:bluesky:bluesky_<hash>`. O hash
usa os primeiros 32 dígitos hexadecimais do BLAKE3 da URI AT devolvida pelo
serviço. O domínio e o DID da mesma publicação geram a mesma identidade.
Filhos de galeria recebem o sufixo de posição, a partir de `_1`.

## Erros conhecidos

| Condição | Erro | Saída da CLI |
| --- | --- | --- |
| Rota incompatível | `UnsupportedUrl` | 2 |
| HTTP 401/403, login, bloqueio ou restrição a visitantes | `AuthenticationRequired` | 4 |
| Sinal explícito de DRM | `DrmProtected` | 5 |
| HTTP 404/410, `NotFound`, remoção ou mídia inválida | `ExtractionFailed` | 6 |
| HTTP 429 | `RateLimit` com `Retry-After` validado | 6 |
| HTTP 5xx | `Network` | 6 |

O extrator respeita as recusas de acesso. Não tenta determinar a região
nem reproduz mensagens, cabeçalhos arbitrários ou links recebidos em erros.
Na verificação de modalidades, a busca pública e a aba Atmosphere
responderam HTTP 403. Não houve tentativa de obter uma sessão.

## Fixtures e testes

Os recortes de JSON em `fixtures/extractors/bluesky/` têm identificadores
fictícios e omitem texto e dados pessoais. A suíte `bluesky_extractor_test`
cobre rotas, resolução sem rede, pedidos anônimos, identidade, seleção e
renovação do original, ordem das fotos e erros simulados. O cliente de
teste só aceita a consulta esperada a `getPostThread`.

## Critérios de aceite

- Recusar localmente perfis, feeds e listas. Ignorar o selo LIVE e cartões externos.
- Exigir a correspondência entre cada original e sua representação pública.
  Recusar galerias incompletas e vídeos sem o original.
- Preservar a ordem das fotos e comparar bytes, SHA-256, dimensões e áudio
  com a origem no [canário da CLI](../provas/bluesky.md).
