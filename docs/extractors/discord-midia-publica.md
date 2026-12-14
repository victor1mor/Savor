# Extractor Spec: Discord (mídia pública do CDN)

Especificação do extrator de mídia pública do CDN do Discord no Savor, no formato do
`31_TEMPLATE_DE_EXTRACTOR.md`. Refeita em 03/12/2026 (S0366) a partir do CDN real; a versão
anterior dizia `stable` sem prova, falava em "renovar" link assinado pelo `refresh_media_url`
(isso exige conta) e o extrator devolvia o próprio endereço como se fosse um vídeo MP4.

---

## 1. Identidade

- **ID do Extrator**: `discord_midia_publica`
- **Plataforma**: `discord_midia_publica`
- **Domínios aceitos**: `cdn.discordapp.com`, `media.discordapp.net` (e
  `images-ext-1.discordapp.net`, `images-ext-2.discordapp.net`, só para recusar o proxy)
- **Versão do Contrato**: `v1` (descritor `1.0.0`)
- **Estado de Maturidade**: `stable` desde 03/12/2026, com prova em
  [`docs/provas/discord.md`](../provas/discord.md) (itens públicos e 3 anexos assinados postados
  em público por terceiros).

---

## 2. URLs Suportadas e Normalização

| Tipo de Recurso | Padrão | Exemplo | Resultado |
|---|---|---|---|
| Emoji | `/emojis/<id>.<png\|jpg\|jpeg\|webp\|gif\|avif>` | `https://cdn.discordapp.com/emojis/1000632669622767686.gif` | `MediaKind::Image` |
| Avatar padrão | `/embed/avatars/<0-5>.png` | `https://cdn.discordapp.com/embed/avatars/0.png` | `MediaKind::Image` |
| Avatar de usuário | `/avatars/<id>/<hash>.<ext>` (hash de 32 hexadecimais, `a_` se animado) | `https://cdn.discordapp.com/avatars/164445443680370688/c3903fec7b8194538f361f07f8158dc3.webp` | `MediaKind::Image` |
| Ícone de servidor | `/icons/<id>/<hash>.<ext>` | `https://cdn.discordapp.com/icons/807245652072857610/dc1ae5f4eaa70301d97a4e530d3099e1.png` | `MediaKind::Image` |
| Anexo de mensagem | `/attachments/<canal>/<anexo>/<nome>?ex=<hex>&is=<hex>&hm=<hex>` (também `/ephemeral-attachments/`) | `https://cdn.discordapp.com/attachments/<canal>/<anexo>/clip.mp4?ex=…&is=…&hm=…` | `MediaKind::Video`, `Audio` ou `Image` pela extensão do nome |
| Anexo sem assinatura ou vencido | o mesmo, sem `ex`/`is`/`hm` ou com `ex` no passado | — | código 4, sem rede |
| Proxy de imagem externa | `images-ext-*.discordapp.net/external/...` | — | recusado, código 2 |
| Outras rotas (figurinha, banner, etc.) | — | — | recusado, código 2 |

Os dois hosts do CDN valem para todas as rotas; o host do link é mantido. Itens públicos: do
endereço ficam só `size`, `quality` e `animated`. Anexo: ficam só `ex`, `is` e `hm` (saem
`width`, `format`, rastreio). Ids são só dígitos. Os links do Discord terminam com extensão de
arquivo; por isso `execution.rs` tira estes hosts do `direct_url` (`is_discord_cdn_url`).

---

## 3. Tipos de Recurso

- **Itens públicos** (emoji, avatar, ícone): sempre `MediaKind::Image`, na extensão pedida.
- **Anexo**, pela extensão do nome do arquivo:
  - **`MediaKind::Video`**: `mp4`, `m4v`, `mov`, `mkv`, `webm`, `avi`, `3gp`, `ogv`, `ts`.
  - **`MediaKind::Audio`**: `mp3`, `m4a`, `aac`, `wav`, `flac`, `ogg`, `oga`, `opus`, `weba`,
    `mka` (a mensagem de voz do Discord é `voice-message.ogg`).
  - **`MediaKind::Image`**: `jpg`, `jpeg`, `png`, `gif`, `webp`, `avif`, `heic`, `heif`, `bmp`,
    `jfif`.
  - Outra extensão (`.zip`, `.exe`, `.dll`, `.txt`...): recusado, código 2, sem rede.

Um formato só, `original`, com o arquivo do CDN byte a byte.

---

## 4. Autenticação e Gestão de Sessão

### 4.1 Modo AnonymousAuth (padrão e único)

- Sem conta, sem bot, sem token, sem API, `User-Agent: Savor/1.0` (sem imitar navegador).
- **Anexo:** o CDN só entrega com o link assinado (`ex`, `is`, `hm`) que o Discord gera para uma
  conta logada; ele vence em cerca de 24 horas (`ex` = hora do vencimento em segundos, em
  hexadecimal). **Decisão do dono (03/12/2026):** o Savor aceita o link assinado que a pessoa
  colar, mas NUNCA gera nem renova assinatura. O `refresh_media_url` devolve o mesmo endereço.
- A assinatura `hm` nunca vai para mensagem de erro nem para `extra_metadata`; fica só no
  endereço que o motor baixa (é o que o CDN exige).

### 4.2 Modo Netscape CookieJar

- Não se aplica: o CDN não usa sessão. Mesmo com `--cookies` cobrindo o Discord, o extrator não
  manda cookie em nenhum pedido (teste `test_discord_resolve_emoji_checks_one_byte_without_cookie`).

---

## 5. Fluxo de Resolução e Sandbox

1. Classifica a rota pelo endereço (sem rede). Proxy e rota desconhecida: código 2.
2. Anexo: confere o tipo pela extensão (código 2), a presença da assinatura (código 4) e o `ex`
   contra o relógio (código 4), tudo sem rede.
3. UM pedido `GET` com `Range: bytes=0-0`, `Accept: */*`, sem cookie: `206` com
   `Content-Range: bytes 0-0/<tamanho>` (ou `200` com `Content-Length`). Sem nova tentativa.
4. Monta o recurso com o formato `original` (o endereço limpo) e o tamanho.

Sem JavaScript: nenhum sandbox (QuickJS/JsSandbox) é usado.

---

## 6. Formatos, Qualidades e DRM

- `format_id` `original`, `Protocol::Direct`, extensão do endereço, `byte_count` do
  `Content-Range`, `quality_score` 100.
- Item público: o tamanho vem do parâmetro `size` (o Savor não muda o que a pessoa pediu).
- DRM: o CDN do Discord entrega arquivos comuns; nenhum DRM medido.

---

## 7. Identidade Canônica

- **Plataforma**: `PlatformId::parse("discord_midia_publica")`
- **Extrator**: `ExtractorId::parse("discord_midia_publica")`
- **ContentId**: `emoji_<id>`, `default_avatar_<n>`, `avatar_<usuário>_<hash>`,
  `icon_<servidor>_<hash>`, `attachment_<anexo>`
- **CanonicalUrl**: o endereço limpo do item (o mesmo do formato).
- **`extra_metadata`**: `route`, `byte_count`; no anexo também `channel_id`, `attachment_id`,
  `file_name` e `link_expires_at` (sem `hm`).

---

## 8. Erros Conhecidos e Mapeamento (`ExtractError`)

| Condição | Resposta medida | Erro Savor | Código CLI |
|---|---|---|---|
| Anexo sem `ex`/`is`/`hm` | (sem rede) | `ExtractError::AuthenticationRequired` | 4 |
| Anexo com `ex` vencido | (sem rede) | `ExtractError::AuthenticationRequired` (com a data UTC) | 4 |
| Anexo com assinatura errada, vencida no servidor ou apagado | `404 text/plain` `This content is no longer available.` | `ExtractError::ExtractionFailed` | 6 |
| Item público inexistente | `404` JSON `Invalid resource` ou XML `NoSuchKey`/`AccessDenied` | `ExtractError::ExtractionFailed` | 6 |
| Extensão que o item não tem | `400` JSON | `ExtractError::ExtractionFailed` | 6 |
| Recusa sem conta | `401`/`403` (sintético no CDN; `401` medido no proxy) | `ExtractError::AuthenticationRequired` | 4 |
| Limite de pedidos | `429` com `Retry-After` (sintético) | `DISCORD_RATE_LIMITED` (`RateLimit`), sem nova tentativa | 6 |
| Erro do servidor | `5xx` (sintético) | `DISCORD_SERVER_ERROR` (`Network`) | 6 |
| Corpo de erro com `200` | `text/*`, JSON, XML (sintético) | `ExtractError::ExtractionFailed` | 6 |
| Proxy `images-ext`, figurinha, banner, anexo que não é mídia | (sem rede) | `ExtractError::UnsupportedUrl` | 2 |

---

## 9. Fixtures e Testes

- Sem rede: `crates/savor-testkit/tests/discord_midia_publica_extractor_test.rs`, com as respostas
  medidas no CDN real montadas no teste (status, `Content-Type`, `Content-Range`) e um cliente
  HTTP falso que conta os pedidos. As assinaturas dos testes são inventadas. As Fixtures JSON
  antigas de `fixtures/extractors/discord_midia_publica/` eram inventadas e foram apagadas.
- Roteamento: `discord_cdn_links_go_to_the_discord_extractor_not_direct_url` em `execution.rs`.
- Ao vivo (`#[ignore]`): `cargo test --workspace --locked -- --ignored discord_midia_publica`
  (`crates/savor/tests/integration.rs`). O teste do anexo assinado só baixa com
  `DISCORD_SIGNED_ATTACHMENT_URL` definido.
- CLI: `crates/savor-cli/tests/cli_tests.rs` (`extractor list/health/show`, código 4 e código 2
  sem rede).

---

## 10. Critérios de Aceite

1. Download real pela CLI de emoji, avatar, ícone e avatar padrão, com SHA-256 igual ao do CDN
   (feito em 03/12/2026, ver a prova).
2. Anexo sem assinatura ou vencido: código 4 sem tocar a rede; assinatura inválida: código 6.
3. Matriz de erros sem rede (404, 400, 401/403, 429 com `Retry-After`, 5xx) com testes.
4. Nenhum cookie enviado; assinatura fora de mensagens e metadados.
5. Download real de anexo assinado (imagem, vídeo e link do `media` com `format=webp`), SHA-256
   igual ao `curl` (feito em 03/12/2026).
