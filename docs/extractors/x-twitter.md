# Extractor Spec: X (Twitter)

Documento técnico do extrator nativo do X (Twitter) para o Savor (`31_TEMPLATE_DE_EXTRACTOR.md`, `32_POLITICA_DE_COMPATIBILIDADE.md`).
Este documento reflete estritamente o comportamento implementado e provado nas sessões **S0168** e **S0169** (`docs/provas/x-twitter.md`) e publicado em `docs/extractors/health.json`.

---

## 1. Identidade

- **ID do Extrator**: `x-twitter`
- **Plataforma**: `X (Twitter)`
- **Domínios Oficiais Suportados**:
  - `x.com`
  - `www.x.com`
  - `mobile.x.com`
  - `twitter.com`
  - `www.twitter.com`
  - `mobile.twitter.com`
  - `t.co`
- **Responsável**: Equipe Core Savor
- **Versão do Contrato**: `v1`
**Suporte verificado em 14/12/2026.** O vídeo público original voltou a responder. O download preservou as faixas de vídeo e áudio.

---

## 2. URLs Suportadas e Recusadas

| Tipo de Recurso | Padrão / Rota | Exemplo | Comportamento Atual Real |
|---|---|---|---|
| Tweet / Post de Status | `https://(www.\|mobile.)?(x\|twitter).com/<user>/status[es]/<id>` | `https://x.com/historyinmemes/status/1790637656616943991` | Resolve vídeo MP4 progressivo, foto original (`name=orig`), GIF MP4 ou galeria via `cdn.syndication.twimg.com/tweet-result` |
| Rota `/i/web/status` | `https://(www.\|mobile.)?(x\|twitter).com/i/web/status/<id>` | `https://twitter.com/i/web/status/1790637656616943991` | Resolve normalmente o tweet correspondente |
| Foto / Mídia Indexada (`/photo/<n>`) | `https://(www.\|mobile.)?(x\|twitter).com/<user>/status/<id>/photo/<n>` | `https://x.com/SpaceX/status/1845977050592723312/photo/2` | Seleciona apenas a mídia número `n` (1-based) do tweet |
| Link Curto `t.co` | `https://t.co/<codigo>` | `https://t.co/Zgzhvix8ES` | Segue redirecionamento HTTP via `ctx.http`; resolve se cair em tweet `/status/<id>` e recusa com `UnsupportedUrl` se cair em outro site |
| Perfil de Usuário (`/<user>`) | `https://(www.\|mobile.)?(x\|twitter).com/<user>` | `https://x.com/NASA` | **Recusa imediata sem rede**: `ExtractError::UnsupportedUrl` ("ainda não suportado", código CLI `2`) |
| Transmissão ao Vivo (`/i/broadcasts/...`) | `https://x.com/i/broadcasts/<id>` | `https://x.com/i/broadcasts/1mrxmyVbwPjGy` | **Recusa imediata sem rede**: `ExtractError::UnsupportedUrl` ("ainda não suportado", código CLI `2`) |
| Space de Áudio (`/i/spaces/...`) | `https://x.com/i/spaces/<id>` | `https://x.com/i/spaces/1eaJbNqWkgoxX` | **Recusa imediata sem rede**: `ExtractError::UnsupportedUrl` ("ainda não suportado", código CLI `2`) |

### Regras de Escopo na S0168
- **Apenas mídia do tweet principal**: o campo `quoted_tweet` é explicitamente ignorado nesta versão.
- **Identidade canônica**: preserva a `CanonicalUrl` de entrada e identifica o recurso com `PlatformId("x-twitter")`, `ExtractorId("x-twitter")` e `ContentId("<tweet_id>")` (ou `<tweet_id>_<n>` em itens de galeria e `/photo/<n>`).

---

## 3. Tipos de Recurso

- **`MediaKind::Video`**:
  - Vídeos nativos do X: seleciona variantes progressivas `content_type == "video/mp4"` em `video_info.variants`, ordenadas por `bitrate` decrescente (incluindo faixa de áudio AAC, `vcodec: "h264"`, `acodec: "aac"`), com dimensões extraídas da URL da variante e duração (`duration_millis` / `duration_seconds`) em `extra_metadata`.
  - GIFs animados (`type == "animated_gif"`): container MP4 sem faixa de áudio (`acodec: None`).
- **`MediaKind::Image`**: Foto única obtida de `media_url_https` na resposta de syndication, solicitando a versão original (`name=orig`) mantendo o formato original (`jpg`/`png`/`webp`) e dimensões de `original_info`.
- **`MediaKind::Gallery`**: Tweets com 2 a 4 mídias em `mediaDetails`, estruturados em nós filhos (`children`) na ordem original para expansão automática pela CLI.
- **`MediaKind::Audio` / `MediaKind::LiveStream` / `MediaKind::Playlist`**: Espaços de áudio (`/i/spaces/...`), transmissões ao vivo (`/i/broadcasts/...`) e perfis recusam com `ExtractError::UnsupportedUrl` ("ainda não suportado") na S0168, pois o X não entrega esses fluxos pelo endpoint anônimo de syndication.

---

## 4. Fluxo de Resolução e Autenticação

### 4.1 Modo `AnonymousAuth` via Syndication (Implementado na S0168)
- Todo acesso à rede passa por `ctx.http` usando o `User-Agent` padrão do Savor (`Savor/1.0`), sem imitar navegador, sem GraphQL, sem bearer token web e sem guest token.
- Cálculo determinístico do parâmetro `token` em Rust a partir do ID numérico do tweet, equivalente a `((Number(id) / 1e15) * Math.PI).toString(36).replace(/(0+|\.)/g, '')`:
  - `GET https://cdn.syndication.twimg.com/tweet-result?id=<id>&token=<token>`
- Não há execução de `QuickJS` / `JsSandbox` neste fluxo: toda a decodificação JSON e o cálculo do token rodam em Rust puro.

### 4.2 Modo `Netscape` CookieJar e Decisão sobre Login (S0169)
- Quando `--cookies <arquivo>` (`Config.network.cookies_file`) é informado, o Savor valida e carrega o arquivo Netscape (falhando com código CLI `4` se inexistente, ilegível ou malformado).
- **Regra de isolamento:** cookies do X (`auth_token`, `ct0`, `twid`, etc.) e de qualquer outro site **NÃO** são enviados à syndication (`cdn.syndication.twimg.com`), a `t.co` nem às CDNs (`video.twimg.com`, `pbs.twimg.com`), e **NUNCA** entram em `MediaFormat.http_headers`, no `DownloadPlan` salvo em SQLite ou na saída de `--dry-run`.
- **Login fora de escopo (decisão soberana):** baixar conteúdo privado/restrito do X exigiria a API GraphQL com bearer token do aplicativo web e cookies `auth_token`/`ct0`, o que fica fora do Savor nesta versão. Tweets que exigem login recusam com código CLI `4` e mensagem explícita informando que o Savor ainda não baixa do X/Twitter com login (enviar cookies não libera o tweet).

### 4.3 Política de DRM
- O extrator não realiza contorno de DRM; qualquer proteção técnica incompatível segue a política institucional sem bypass (`26_SEGURANCA_PRIVACIDADE_E_DRM.md`).

---

## 5. Erros Conhecidos e Tratamento

| Condição Real Observada | Resposta do Endpoint / Rota | Mapeamento `ExtractError` / `SavorError` | Código CLI |
|---|---|---|---|
| Perfil, Broadcast ou Space | Classificação da URL (ou redirecionamento de `t.co`) | `ExtractError::UnsupportedUrl` ("ainda não suportado") | `2` (`INVALID_USAGE`) |
| `t.co` apontando para site externo ou outro `t.co` | `final_url` / `Location` fora de tweet suportado | `ExtractError::UnsupportedUrl` (URL sanitizada sem query) | `2` (`INVALID_USAGE`) |
| Arquivo `--cookies` inexistente ou malformado | Leitura/parser Netscape | `SavorError::auth` (`COOKIES_FILE_UNREADABLE` / `COOKIES_FILE_INVALID`) | `4` (`AUTH_REQUIRED`) |
| Tweet protegido, sensível ou com age-gate | `HTTP 401/403`, `TweetTombstone` vazio `{}`, `TweetTombstone` com texto de login/idade ou `TweetUnavailable` (`Protected` / `NsfwLoggedOut` / `NsfwViewerHasNoStatedAge`) | `ExtractError::AuthenticationRequired` (explicita que o Savor ainda não baixa com login) | `4` (`AUTH_REQUIRED`) |
| Tweet inexistente ou `t.co` 404 | `HTTP 404` HTML ou JSON `{}` | `ExtractError::ExtractionFailed` ("não está disponível") | `6` (`NETWORK_FAILURE`) |
| Tweet apagado / conta suspensa / indisponível | `TweetTombstone` com texto ou `TweetUnavailable` (`Suspended`, `BounceDeleted`, `BlockedByAuthor`, `Offboarded`, `Filtered`, `Deleted`, `NoReason`, `Unavailable`) | `ExtractError::ExtractionFailed` | `6` (`NETWORK_FAILURE`) |
| Tweet sem mídia / `/photo/<n>` fora do intervalo / corpo vazio / JSON inválido | `HTTP 200` sem `mediaDetails` (ou só `quoted_tweet`), índice inválido ou payload inválido | `ExtractError::ExtractionFailed` | `6` (`NETWORK_FAILURE`) |
| Rate Limit | `HTTP 429` (com ou sem `Retry-After`) | `ExtractError::Core(SavorError::rate_limit("X_TWITTER_RATE_LIMITED", ...))` (sem retry em laço) | `6` (`NETWORK_FAILURE`) |
| Erro de servidor do X | `HTTP 5xx` (`500..=599`) | `ExtractError::Core(SavorError::network("X_TWITTER_SERVER_ERROR", ...))` | `6` (`NETWORK_FAILURE`) |

---

## 6. Limitações Conhecidas

1. **Somente conteúdo público, sem login**; login não foi provado (nenhuma conta real foi usada).
2. **Perfil, transmissão ao vivo e Spaces** não são suportados e recusam com código CLI `2`.
3. **Mídia de tweet citado (`quoted_tweet`)** é ignorada.
4. **Dependência do endpoint de syndication**, estudado no `yt-dlp 2026.11.23`, que o X pode alterar sem aviso.

---

## 7. Fixtures, Canary e Testes

As fixtures em `fixtures/extractors/x-twitter/` são gravadas de respostas reais sanitizadas do endpoint de syndication:
1. `tweet_video_single.json` (`1790637656616943991`)
2. `tweet_image_single.json` (`1546621080298835970`)
3. `tweet_gallery_multi_image.json` (`1845977050592723312`)
4. `tweet_gif.json` (formato syndication `animated_gif`)
5. `tweet_no_media.json` (`20`)
6. `tweet_tombstone_deleted.json` (`657991469417025536`)
7. `tweet_tombstone_restricted.json` (`643211948184596480`)
8. `tweet_quoted_media_ignored.json` (`1395079556562706435`)

- **Canary online (5 testes)**: `cargo test --workspace --locked -- --ignored x_twitter`
- **Health**: `docs/extractors/health.json`, `docs/extractors/HEALTH.md`, `savor extractor health --json`, `savor extractor show x-twitter`

---

## 8. Critérios de Aceite

- [x] `docs/extractors/x-twitter.md` em conformidade com `extractor_specs_test.rs`.
- [x] Download real sem login provado pela CLI e `ffprobe` em `docs/provas/x-twitter.md` (S0168 + GIF na S0169).
- [x] Validação de erros e mídia pública em novembro de 2026. Consulte o estado atual em [HEALTH.md](HEALTH.md).
