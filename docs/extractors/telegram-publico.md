# Extractor Spec: Telegram (posts públicos de canais públicos)

Ficha do extrator `telegram_publico`, no formato do `31_TEMPLATE_DE_EXTRACTOR.md`. Reescrita em
02/12/2026 (S0363) com o que foi medido no site real; a versão anterior prometia áudio, canal
inteiro e JavaScript, que não existem. Prova: [docs/provas/telegram-publico.md](../provas/telegram-publico.md).

---

## 1. Identidade

- **ID do Extrator**: `telegram_publico`
- **Plataforma**: `Telegram-publico`
- **Domínios aceitos**: `t.me`, `www.t.me`, `telegram.me`, `www.telegram.me` (e `<nome>.t.me`,
  só para recusar). `telegram.org` é o site institucional e não tem posts.
- **Versão do Contrato**: `v1`
- **Estado de Maturidade**: `stable` desde 02/12/2026 (S0363), só para posts públicos de canais
  públicos, sem conta.

---

## 2. URLs Suportadas e Normalização

| Tipo | Padrão | Exemplo | Resultado |
|---|---|---|---|
| Post de canal | `https://t.me/<canal>/<número>` | `https://t.me/europa_press/613` | `MediaKind::Video`, `MediaKind::Image` ou `MediaKind::Gallery` |
| Post pela prévia do canal | `https://t.me/s/<canal>/<número>` | `https://t.me/s/europa_press/613` | o mesmo post |
| Domínio antigo | `https://telegram.me/<canal>/<número>` | `https://telegram.me/europa_press/613` | o mesmo post |
| Um item do álbum | `https://t.me/<canal>/<número>?single` | `https://t.me/durov/286?single` | só aquele item |

`<canal>`: começa com letra; letras, dígitos e `_`; 4 a 32 caracteres. `<número>`: só dígitos.

### Recusadas (sem acessar a rede)

| Rota | Exemplo | Código CLI |
|---|---|---|
| Canal inteiro, usuário ou bot | `t.me/durov`, `t.me/s/durov`, `durov.t.me` | 2 ("ainda não suportado") |
| Link de convite | `t.me/+AbCd...`, `t.me/joinchat/AbCd...` | 2 |
| Mensagem de tópico de grupo | `t.me/<grupo>/<tópico>/<número>` | 2 |
| Outras rotas do `t.me` | `addstickers`, `share`, `proxy`, `iv`... | 2 |
| Post de canal privado | `t.me/c/<id>/<número>` | 4 (só abre com conta) |

### Normalização

- O pedido vai sempre para `https://t.me/<canal>/<número>?embed=1` (mais `&single=1` com `?single`).
- `CanonicalUrl`: `https://t.me/<canal>/<número>` (com `?single` no modo de um item e nos itens
  de álbum). O nome do canal vem do `data-post` da página.

---

## 3. Tipos de Recurso

- **`MediaKind::Video`**: MP4 (H.264 + AAC quando há som) do `<video src>` da página.
- **`MediaKind::Image`**: JPEG do `background-image` da foto, no maior tamanho que a versão web
  oferece (medido: no máximo 800 px no lado maior).
- **`MediaKind::Gallery`**: álbum; os filhos (foto ou vídeo) na ordem do post, cada um com o seu
  número (`<canal>_<número>`).

Não baixados (código 2 quando o post só tem isso): figurinha, mensagem de voz, vídeo redondo,
documento, enquete, local, áudio. Mensagem de grupo público: código 2.

---

## 4. Autenticação e Gestão de Sessão

### 4.1 AnonymousAuth (padrão, o único provado)

- Página embed pública que o Telegram serve a qualquer visitante, `User-Agent: Savor/1.0`.
- Sem número de telefone, sem conta, sem `api_id`/`api_hash`, sem bot, sem a API MTProto, sem
  chave do site, sem desafio anti-robô.

### 4.2 Cookies Netscape

- Com `--cookies`, o cabeçalho `Cookie` vai SOMENTE no pedido da página em `t.me`; nunca para o
  CDN (`*.telesco.pe`), nunca em `MediaFormat.http_headers`, no plano ou no SQLite.
- Medido: com cookies inventados a página volta igual (o `t.me` não tem login na página embed),
  então não há aviso.
- Se o Telegram recusar (HTTP 401/403): UMA nova tentativa sem cookies; se abrir, o recurso sai
  com `cookies_expired_warning`; se não, código 4. No máximo 2 pedidos.
- `--cookies` inexistente ou malformado: código 4, sem mostrar o valor.

---

## 5. Fluxo de Resolução

```mermaid
flowchart TD
    A[URL t.me / telegram.me] --> B{Rota}
    B -->|canal inteiro, convite, tópico, outras| R2[código 2, sem rede]
    B -->|t.me/c/...| R4[código 4, sem rede]
    B -->|post| C[GET t.me/canal/n?embed=1]
    C --> D{tgme_widget_message_error?}
    D -->|Post not found / Channel not found| E6[código 6]
    D -->|private / restricted| E4[código 4]
    D -->|não| F{author_name 'in' grupo?}
    F -->|sim| G2[código 2]
    F -->|não| H[fotos e vídeos na ordem da página]
    H -->|1 item| I[Video ou Image]
    H -->|vários| J[Gallery]
    H -->|nenhum| K[Media is too big / Please open Telegram: código 6; só figurinha etc.: código 2]
```

### Sandbox de JavaScript

Não usado. A página embed já traz os endereços prontos; o Savor não roda o JavaScript do widget
(nem QuickJS nem JsSandbox) e não faz o pedido de contagem de visualização (`_rl=1`) que o widget faz.

---

## 6. Formatos, Qualidades e DRM

- Vídeo: `format_id` `mp4`, `Protocol::Direct`, endereço do CDN `cdnN.telesco.pe/file/<nome>.mp4?token=...`.
  Resolução lida do estilo da página quando o vídeo não está em álbum (medido igual ao `ffprobe`).
- Foto: `format_id` `photo`, `jpg`. Resolução lida do estilo fora de álbum.
- O `token` do CDN é temporário: o download deve acontecer logo depois da resolução.
- **DRM**: o Telegram não usa DRM na versão web. Marca de DRM na mídia (`data-drm`, `widevine`,
  `fairplay`, `playready`, `encrypted-media`) → `ExtractError::DrmProtected`, código 5 (caso sintético).

---

## 7. Identidade Canônica

- **Plataforma**: `PlatformId::parse("telegram_publico")`
- **Extrator**: `ExtractorId::parse("telegram_publico")`
- **ContentId**: `<canal>_<número>` (ex.: `europa_press_613`; itens de álbum `durov_284`...)
- **CanonicalUrl**: `https://t.me/<canal>/<número>`

---

## 8. Erros Conhecidos e Mapeamento

Todos os erros do site vêm com HTTP 200; o motivo está em `tgme_widget_message_error`.

| Condição | O que o site mostra | `ExtractError` | Código CLI |
|---|---|---|---|
| Post apagado ou inexistente | `Post not found` | `ExtractionFailed` | 6 |
| Canal inexistente | `Channel with username @x not found` | `ExtractionFailed` | 6 |
| Canal privado ou restrito | texto com `private` / `restricted` / `can't be displayed` | `AuthenticationRequired` | 4 |
| Vídeo grande (limite da web) | vídeo sem `<video src>` e `Media is too big` | `ExtractionFailed` (item fica de fora com aviso se o álbum tiver outros) | 6 |
| Post sem mídia que a web mostre | `Please open Telegram to view this post` | `ExtractionFailed` | 6 |
| Mensagem de grupo | `tgme_widget_message_author_name` "in" o grupo | `UnsupportedUrl` | 2 |
| HTTP 404/410 | — | `ExtractionFailed` | 6 |
| HTTP 429 | `Retry-After` (sem nova tentativa) | `TELEGRAM_RATE_LIMITED` | 6 |
| HTTP 5xx | — | `TELEGRAM_SERVER_ERROR` | 6 |
| HTTP 401/403 | — | `AuthenticationRequired` | 4 |
| Endereço final fora do `t.me` | — | `ExtractionFailed` | 6 |

---

## 9. Fixtures e Testes

- `fixtures/extractors/telegram_publico/*.html`: páginas embed reais de 02/12/2026, enxutas (sem
  `<script>`, sem `<svg>`, sem `data-view`/`data-peer`/`data-peer-hash`, `token=` trocado por
  `TOKEN_TEMPORARIO`, nomes longos de arquivo por `ARQUIVO_<n>`; na mensagem de grupo, nome,
  usuário e texto do membro trocados por exemplo): `video_single`, `photo_single`,
  `album_photos`, `album_videos`, `album_single_item`, `video_too_big`, `text_only`,
  `post_not_found`, `channel_not_found`, `group_message`, `sticker_only`.
- Os três `.json` antigos da pasta (`fixture_success.json`, `drm_protected.json`,
  `error_not_found.json`) eram inventados e não são mais lidos por nenhum teste.
- Testes sem rede: `crates/savor-testkit/tests/telegram_publico_extractor_test.rs`.
- Testes ao vivo: `cargo test --workspace --locked -- --ignored telegram_publico`.

---

## 10. Critérios de Aceite

1. Download real pela CLI de vídeo, foto e álbum de canais públicos (feito: ver a prova).
2. Ligado em `resolve_resource` e `online_descriptors` (`crates/savor-core/src/execution.rs`).
3. Erros tipados e rotas recusadas como na seção 8.
4. Cookies só na página, nunca no CDN, plano ou SQLite.
5. Sem conta, sem bot, sem API do Telegram: o que exige conta fica recusado (código 4).
