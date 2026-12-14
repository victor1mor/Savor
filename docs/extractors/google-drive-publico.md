# Extractor Spec: Google Drive (links públicos de arquivo)

Especificação do extrator de links públicos do Google Drive no Savor, no formato do
`31_TEMPLATE_DE_EXTRACTOR.md`. Refeita em 02/12/2026 (S0462) a partir do site real; a versão
anterior descrevia pastas, `ytplayer.config`, sandbox de JavaScript e versões convertidas em
1080p que nunca existiram (o extrator devolvia o próprio endereço como se fosse o arquivo).

---

## 1. Identidade

- **ID do Extrator**: `google_drive_publico`
- **Plataforma**: `google_drive_publico`
- **Domínios aceitos**: `drive.google.com`, `docs.google.com`, `drive.usercontent.google.com`
- **Versão do Contrato**: `v1` (descritor `1.0.0`)
- **Estado de Maturidade**: `stable` desde 02/12/2026, com prova em
  [`docs/provas/google-drive-publico.md`](../provas/google-drive-publico.md).

---

## 2. URLs Suportadas e Normalização

| Tipo de Recurso | Padrão | Exemplo | Resultado |
|---|---|---|---|
| Arquivo | `drive.google.com/file/d/<id>` com `/view`, `/edit` ou `/preview` (também `docs.google.com/file/d/` e `/u/<n>/`) | `https://drive.google.com/file/d/1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S/view` | `MediaKind::Video`, `MediaKind::Audio` ou `MediaKind::Image` |
| Arquivo por `id=` | `drive.google.com/open?id=<id>`, `drive.google.com/uc?id=<id>`, `docs.google.com/uc?id=<id>`, `drive.usercontent.google.com/uc?id=<id>` e `/download?id=<id>` | `https://drive.google.com/uc?id=1YvY3gX-4ZwY7K4r3J0THKNTvvolB3D-S&export=download` | o mesmo |
| Pasta | `drive.google.com/drive/folders/<id>` (também `/drive/u/<n>/folders/`) | — | recusado, código 2, sem rede |
| Documento do Google | `docs.google.com/document/...`, `spreadsheets`, `presentation`, `forms`, `drawings` | — | recusado, código 2, sem rede |

O id tem letras, dígitos, `-` e `_` (medido: 28 a 33 caracteres). Do endereço ficam só o id e o
`resourcekey` (arquivos antigos compartilhados por link). Nenhum link do Google Drive tem extensão
no caminho, então nenhum vai para o `direct_url` (sem exceção em `execution.rs`).

---

## 3. Tipos de Recurso

Pelo tipo MIME que a página declara (`itemJson`, posição 11); a extensão do nome só decide
quando a página não diz o tipo:

- **`MediaKind::Video`**: `video/*` (extensões `mp4`, `mov`, `mkv`, `webm`, `avi`...).
- **`MediaKind::Audio`**: `audio/*` (`mp3`, `m4a`, `wav`, `flac`, `ogg`...).
- **`MediaKind::Image`**: `image/*` (`jpg`, `png`, `gif`, `webp`, `heic`...).
- Outro tipo (PDF, CSV, ZIP...) ou documento nativo do Google (`application/vnd.google-apps.*`):
  recusado, código 2.

Um formato só, `original`, com o arquivo do dono byte a byte. As versões convertidas que o
player do Google Drive mostra não são listadas (exigiriam a API com a chave do app web).

---

## 4. Autenticação e Gestão de Sessão

### 4.1 Modo AnonymousAuth (padrão)

- Sem conta, sem API, sem chave, `User-Agent: Savor/1.0` (sem imitar navegador).
- O yt-dlp 2026.11.23 usa uma API do Google com uma chave fixa do app web para listar as versões
  convertidas, e pega o original em `drive.usercontent.google.com/download`. O Savor faz só a
  parte do original, pelas páginas públicas.

### 4.2 Modo Netscape CookieJar

- Com `--cookies`, o cabeçalho `Cookie` vai só no pedido da página em `drive.google.com`. Nunca
  no download (`drive.usercontent.google.com`), nunca em `MediaFormat.http_headers`, no plano ou
  no SQLite.
- Medido: com cookies inventados a página de um arquivo público volta igual. Recusa (HTTP
  401/403 ou ida para `accounts.google.com`) com cookies → UMA nova tentativa sem cookies, com o
  aviso `cookies_expired_warning`; se ainda recusar, `AuthenticationRequired` (código 4).
- Arquivo que só abre com login não é baixado: o download não leva cookie (código 4).

---

## 5. Fluxo de Resolução e Sandbox

```mermaid
flowchart TD
    A[URL do Google Drive] --> B{Rota}
    B -->|pasta, Docs, outra página| R[UnsupportedUrl, código 2, sem rede]
    B -->|arquivo| C[GET /file/d/id/view, com cookies]
    C -->|401/403 ou accounts.google.com| L[UMA nova tentativa sem cookies, senão código 4]
    C -->|404| N[não encontrado, código 6]
    C -->|200| T{itemJson: nome, MIME, link, tamanho}
    T -->|não é mídia ou Docs| R
    T -->|.m4p .aa .aax| D[DrmProtected, código 5]
    T -->|mídia| P[GET link da página com Range 0-0, sem cookies]
    P -->|206 no servidor de arquivos| OK[ResolvedResource: formato original]
    P -->|aviso de vírus| F[formulário download-form, 2º pedido de 1 byte]
    F -->|206| OK
    P -->|login, cota, 404, 429, 5xx| X[erro tipado, sem laço]
```

Não há JavaScript: nenhum sandbox (QuickJS / JsSandbox) é usado. O `itemJson` da página é JSON
puro, lido com `serde_json`.

---

## 6. Formatos, Qualidades e DRM

- **`original`**: `Protocol::Direct`, extensão do nome (ou do tipo MIME), `byte_count` do
  `Content-Range` da conferência, `quality_score` 100. A URL é o link de download que a página
  traz (`drive.usercontent.google.com/uc?id=...&export=download`) ou, para arquivo grande, o
  endereço montado com os campos do formulário da página de aviso de vírus.
- **DRM:** o Google Drive entrega o arquivo do dono, sem DRM. Formato que só existe com DRM
  (`.m4p`, `.aa`, `.aax`) → `ExtractError::DrmProtected` (código 5), sem contorno.

---

## 7. Identidade Canônica

- **Plataforma**: `PlatformId::parse("google_drive_publico")`
- **Extrator**: `ExtractorId::parse("google_drive_publico")`
- **ContentId**: o id do arquivo
- **CanonicalUrl**: `https://drive.google.com/file/d/<id>/view`

---

## 8. Erros Conhecidos e Mapeamento

| Condição remota | Resposta | Erro Savor | Código CLI |
|---|---|---|---|
| Arquivo apagado ou inexistente (medido) | 404 na página | `ExtractError::ExtractionFailed` ("não encontrado") | 6 |
| Arquivo privado (medido) | 401 na página; 302 para `accounts.google.com` no download | `ExtractError::AuthenticationRequired` | 4 |
| Cota de download excedida (sintético, texto do yt-dlp) | página `uc-error` "too many users" | `GOOGLE_DRIVE_QUOTA_EXCEEDED` (`RateLimit`), sem nova tentativa | 6 |
| Outro `uc-error` | página `uc-error` | `ExtractError::ExtractionFailed` com o texto da página | 6 |
| 429 | `Retry-After` | `GOOGLE_DRIVE_RATE_LIMITED` (`RateLimit`), sem nova tentativa | 6 |
| Desafio anti-robô | `www.google.com/sorry/` | `GOOGLE_DRIVE_ANTIBOT_CHALLENGE` (`RateLimit`); o Savor não resolve | 6 |
| 5xx | — | `GOOGLE_DRIVE_SERVER_ERROR` (`Network`) | 6 |
| Aviso de vírus duas vezes | — | `ExtractError::ExtractionFailed`, sem insistir | 6 |
| Pasta, Docs, não-mídia | — | `ExtractError::UnsupportedUrl` | 2 |

---

## 9. Fixtures e Testes

- `fixtures/extractors/google_drive_publico/`: páginas reais gravadas em 02/12/2026 e enxutas:
  `file_video_page`, `file_audio_page`, `file_image_page`, `file_pdf_page` (só `<title>`,
  `og:*` e `itemJson`, sem o e-mail do dono e sem links de prévia), `virus_scan_warning`
  (inteira), `not_found_page` e `private_page`. As três fixtures `*.json` antigas eram inventadas
  e nenhum teste as lê mais (apagar depende de aprovação do dono).
- Sem rede: `crates/savor-testkit/tests/google_drive_publico_extractor_test.rs`.
- Ao vivo: `cargo test --workspace --locked -- --ignored google_drive`.

---

## 10. Critérios de Aceite

1. Download real pela CLI do arquivo original, com SHA-256 igual ao do juiz (`yt-dlp -f source`)
   no vídeo e no áudio, e igual ao arquivo baixado por fora (curl) na imagem: feito em
   02/12/2026.
2. Rotas recusadas (pasta, Docs, não-mídia) com código 2.
3. Erros reais tipados (apagado: 6; privado: 4).
4. Cookies só na página, com UMA nova tentativa sem cookies; nenhum valor no recurso, plano ou
   SQLite.
5. `docs/extractors/google-drive-publico.md` passa nos testes de `extractor_specs_test.rs`.
