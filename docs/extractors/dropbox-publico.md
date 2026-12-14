# Extractor Spec: Dropbox (links públicos de arquivo)

Especificação do extrator de links públicos do Dropbox no Savor, no formato do
`31_TEMPLATE_DE_EXTRACTOR.md`. Refeita em 01/12/2026 (S0465) a partir do site real; a versão
anterior descrevia pastas, `init_react`, JavaScript e um download que nunca existiram (o extrator
devolvia o próprio endereço como se fosse o arquivo).

---

## 1. Identidade

- **ID do Extrator**: `dropbox_publico`
- **Plataforma**: `dropbox_publico`
- **Domínios aceitos**: `dropbox.com`, `www.dropbox.com`, `dl.dropbox.com`,
  `dl.dropboxusercontent.com` (e os servidores `*.dropboxusercontent.com`, só para recusar o link
  temporário)
- **Versão do Contrato**: `v1` (descritor `1.0.0`)
- **Estado de Maturidade**: `stable` desde 01/12/2026, com prova em
  [`docs/provas/dropbox-publico.md`](../provas/dropbox-publico.md).

---

## 2. URLs Suportadas e Normalização

| Tipo de Recurso | Padrão | Exemplo | Resultado |
|---|---|---|---|
| Arquivo (atual) | `www.dropbox.com/scl/fi/<id>[/<nome>]?rlkey=<chave>[&st=<x>]` (também `dropbox.com`, `dl.dropbox.com`, `/e/scl/fi/`) | `https://www.dropbox.com/scl/fi/pq2ocwtkt950yxvgzbkxv/introduction.mp3?rlkey=6naw9lptsojpecigsmka33je2&dl=0` | `MediaKind::Video`, `MediaKind::Audio` ou `MediaKind::Image` |
| Arquivo (antigo) | `www.dropbox.com/s/<id>[/<nome>]` | `https://www.dropbox.com/s/nelirfsxnmcfbfh` | o mesmo (o Dropbox manda para o `/scl/fi/`) |
| Pasta | `/scl/fo/...`, `/sh/...` | — | recusado, código 2 |
| Link temporário do CDN | `uc<hex>.dl.dropboxusercontent.com/cd/...` | — | recusado, código 2 |
| Link direto com extensão | `dl.dropbox.com/...`, `dl.dropboxusercontent.com/...` | — | vai para o `direct_url` (entrega o arquivo; 404 se não existir) |

O id tem letras e dígitos (21 no `/scl/fi/`, 15 no `/s/`). Do endereço ficam só `rlkey` e `st`
(com letras, dígitos, `-` e `_`); `dl`, `raw`, `preview` e rastreio saem. O link
`www.dropbox.com` com extensão no nome passa por este extrator, não pelo `direct_url`
(`is_dropbox_share_url` em `execution.rs`).

---

## 3. Tipos de Recurso

Pela extensão do nome do arquivo (`og:title`):

- **`MediaKind::Video`**: `mp4`, `m4v`, `mov`, `mkv`, `webm`, `avi`, `wmv`, `flv`, `3gp`, `3g2`,
  `mts`, `m2ts`, `ts`, `mpg`, `mpeg`, `ogv`, `vob`.
- **`MediaKind::Audio`**: `mp3`, `m4a`, `aac`, `wav`, `flac`, `ogg`, `oga`, `opus`, `wma`, `aiff`,
  `aif`, `amr`, `mka`.
- **`MediaKind::Image`**: `jpg`, `jpeg`, `png`, `gif`, `webp`, `heic`, `heif`, `bmp`, `tif`,
  `tiff`, `avif`, `jfif`, `svg`.
- Outra extensão (ou nenhuma): recusado, código 2 ("não é vídeo, áudio nem imagem").

Um formato só, `original`, com o arquivo do dono byte a byte.

---

## 4. Autenticação e Gestão de Sessão

### 4.1 Modo AnonymousAuth (padrão)

- Sem conta, sem API, sem chave, `User-Agent: Savor/1.0` (sem imitar navegador).
- O yt-dlp 2026.11.23 faz o mesmo caminho (página do link + link `dl=1` como "original").

### 4.2 Modo Netscape CookieJar

- Com `--cookies`, o cabeçalho `Cookie` vai só no pedido da página em `www.dropbox.com`. Nunca no
  pedido `dl=1`, nunca no CDN, nunca em `MediaFormat.http_headers`, no plano ou no SQLite.
- Medido: com cookies inventados a página volta igual. Recusa (HTTP 401/403, ida para `/login`
  ou página `Log in to Dropbox`) com cookies → UMA nova tentativa sem cookies, com o aviso
  `cookies_expired_warning`; se ainda recusar, `AuthenticationRequired` (código 4).
- Link com senha: código 4. O Savor não envia senha (o yt-dlp aceita `--video-password`; o Savor
  não tem essa opção).

---

## 5. Fluxo de Resolução e Sandbox

```mermaid
flowchart TD
    A[URL do Dropbox] --> B{Rota}
    B -->|pasta, link temporário, outra página| R[UnsupportedUrl, código 2, sem rede]
    B -->|arquivo| C[GET página dl=0, com cookies]
    C -->|/sm/password| S[senha: código 4]
    C -->|login| L[UMA nova tentativa sem cookies, senão código 4]
    C -->|sem og:title/og:url| E[título diz o motivo: código 6]
    C -->|og:title + og:url| T{extensão}
    T -->|não é mídia| R
    T -->|.m4p .aa .aax| D[DrmProtected, código 5]
    T -->|mídia| P[GET dl=1 com Range 0-0, sem cookies]
    P -->|206 no servidor de arquivos| OK[ResolvedResource: formato original = link dl=1]
    P -->|página, 404, 429, 5xx| X[erro tipado, sem laço]
```

Não há JavaScript: nenhum sandbox (QuickJS / JsSandbox) é usado. A página é lida só pelas
metatags.

---

## 6. Formatos, Qualidades e DRM

- **`original`**: `Protocol::Direct`, extensão do nome em minúsculas, `byte_count` do
  `Content-Range` da conferência, `quality_score` 100. A URL é o link com `dl=1` (estável); o
  motor segue o `302` para o CDN na hora de baixar.
- **DRM:** o Dropbox entrega o arquivo do dono, sem DRM. Formato que só existe com DRM (`.m4p`,
  `.aa`, `.aax`) → `ExtractError::DrmProtected` (código 5), sem contorno.

---

## 7. Identidade Canônica

- **Plataforma**: `PlatformId::parse("dropbox_publico")`
- **Extrator**: `ExtractorId::parse("dropbox_publico")`
- **ContentId**: o id do link `/scl/fi/` (o link antigo `/s/` vira o id novo)
- **CanonicalUrl**: `https://www.dropbox.com/scl/fi/<id>/<nome>?rlkey=<chave>[&st=<x>]&dl=0`

---

## 8. Erros Conhecidos e Mapeamento

| Condição remota (medida) | Resposta | Erro Savor | Código CLI |
|---|---|---|---|
| Arquivo apagado | 200, `<title>... File Deleted ...` | `ExtractError::ExtractionFailed` ("o dono apagou o arquivo") | 6 |
| Link vencido | 200, `Link Expired` | `ExtractError::ExtractionFailed` ("o link venceu") | 6 |
| Link inválido | 200, `Invalid Link` | `ExtractError::ExtractionFailed` | 6 |
| Link antigo removido | 200, `Error` | `ExtractError::ExtractionFailed` | 6 |
| 404 / 410 | — | `ExtractError::ExtractionFailed` | 6 |
| Senha | 302 `/sm/password` | `ExtractError::AuthenticationRequired` | 4 |
| Sem `rlkey` / restrito | 200, `Log in to Dropbox`; 401/403; `/login` | `ExtractError::AuthenticationRequired` | 4 |
| Excesso de tráfego | 429 / 509 (ajuda oficial; sintético) | `DROPBOX_LINK_TRAFFIC_LIMIT` (`RateLimit`), sem nova tentativa | 6 |
| 5xx | — | `DROPBOX_SERVER_ERROR` (`Network`) | 6 |
| `dl=1` não entrega arquivo | página HTML ou outro host | `ExtractError::ExtractionFailed` ("o dono pode ter desativado o download") | 6 |
| Pasta, link temporário, não-mídia | — | `ExtractError::UnsupportedUrl` | 2 |

---

## 9. Fixtures e Testes

- `fixtures/extractors/dropbox_publico/`: 9 páginas reais gravadas em 01/12/2026 e enxutas (só
  `<title>` e metatags): `file_video_page`, `file_audio_page`, `file_image_page`,
  `deleted_page`, `expired_page`, `invalid_page`, `error_page`, `login_page`, `password_page`.
- Sem rede: `crates/savor-testkit/tests/dropbox_publico_extractor_test.rs`.
- Ao vivo: `cargo test --workspace --locked -- --ignored dropbox`.

---

## 10. Critérios de Aceite

1. Download real pela CLI do arquivo original, com SHA-256 igual ao do juiz (`yt-dlp -f original`):
   feito em 01/12/2026 para vídeo, áudio e imagem.
2. Rotas recusadas (pasta, link temporário, não-mídia) com código 2 e sem rede.
3. Erros reais tipados (apagado, vencido, inválido: 6; senha, login: 4).
4. Cookies só na página, com UMA nova tentativa sem cookies; nenhum valor no recurso, plano ou
   SQLite.
5. `docs/extractors/dropbox-publico.md` passa nos testes de `extractor_specs_test.rs`.
