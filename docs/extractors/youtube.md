# Extractor Spec: YouTube

Documento de especificação técnica formal do extrator nativo do YouTube para o Savor, em conformidade com o template soberano `31_TEMPLATE_DE_EXTRACTOR.md` e o roadmap `30_ROADMAP_100_SITES.md`.

---

## 1. Identidade

- **ID do Extrator**: `youtube`
- **Plataforma**: `YouTube`
- **Domínios Oficiais Suportados**:
  - `youtube.com`
  - `www.youtube.com`
  - `m.youtube.com`
  - `music.youtube.com`
  - `gaming.youtube.com`
  - `youtu.be`
- **Responsável**: Equipe Core Savor
- **Versão do Contrato**: `v1`
- **Estado de Maturidade**: `stable` (validado em `2026-11-19` — prova real em `docs/provas/youtube.md` e canary online `cargo test --workspace --locked -- --ignored youtube`)

---

## 2. URLs Suportadas e Normalização

| Tipo de Recurso | Padrão / Expressão Regular | Exemplo Sanitizado | Resultado Esperado |
|---|---|---|---|
| Vídeo Padrão | `^https?://(?:www\.|m\.)?youtube\.com/watch\?(?:.*&)?v=([a-zA-Z0-9_-]{11})(?:&.*)?$` | `https://www.youtube.com/watch?v=dQw4w9WgXcQ` | `MediaKind::Video` (Vídeo único com formatos multiplexados/adaptativos) |
| Link Curto (youtu.be) | `^https?://youtu\.be/([a-zA-Z0-9_-]{11})(?:\?.*)?$` | `https://youtu.be/dQw4w9WgXcQ` | `MediaKind::Video` (Normalizado para `https://www.youtube.com/watch?v=dQw4w9WgXcQ`) |
| YouTube Shorts | `^https?://(?:www\.|m\.)?youtube\.com/shorts/([a-zA-Z0-9_-]{11})(?:\?.*)?$` | `https://www.youtube.com/shorts/dQw4w9WgXcQ` | `MediaKind::Video` (Normalizado para `https://www.youtube.com/watch?v=dQw4w9WgXcQ`) |
| Live Stream / Transmissão | `^https?://(?:www\.|m\.)?youtube\.com/live/([a-zA-Z0-9_-]{11})(?:\?.*)?$` | `https://www.youtube.com/live/dQw4w9WgXcQ` | `MediaKind::Live` ou `MediaKind::Video` se já encerrada |
| Embed Player | `^https?://(?:www\.)?youtube\.com/embed/([a-zA-Z0-9_-]{11})(?:\?.*)?$` | `https://www.youtube.com/embed/dQw4w9WgXcQ` | `MediaKind::Video` (Roteamento transparente para extractor do YouTube) |
| YouTube Music | `^https?://music\.youtube\.com/watch\?(?:.*&)?v=([a-zA-Z0-9_-]{11})(?:&.*)?$` | `https://music.youtube.com/watch?v=dQw4w9WgXcQ` | `MediaKind::Audio` / `MediaKind::Video` (Prioriza stream de áudio com metadados musicais) |
| Playlist / Álbum | `^https?://(?:www\.|m\.|music\.)?youtube\.com/playlist\?(?:.*&)?list=([a-zA-Z0-9_-]+)(?:&.*)?$` | `https://www.youtube.com/playlist?list=PLrEnWoR732-BtG1kJpG1x9t_l5y7XbS0Z` | `MediaKind::Playlist` (Coleção com filhos paginados) |
| Canal por Handle | `^https?://(?:www\.)?youtube\.com/@([a-zA-Z0-9_.-]+)(?:/(videos|shorts|streams|playlists))?/?$` | `https://www.youtube.com/@RickAstleyYT/videos` | `MediaKind::Channel` (Lista de vídeos ou sub-coleção) |
| Canal por ID | `^https?://(?:www\.)?youtube\.com/channel/(UC[a-zA-Z0-9_-]{22})(?:/(videos|shorts|streams|playlists))?/?$` | `https://www.youtube.com/channel/UCuAXFkgsw1L7xaCfnd5JJOw` | `MediaKind::Channel` |
| Canal Customizado | `^https?://(?:www\.)?youtube\.com/c/([a-zA-Z0-9_-]+)(?:/(videos|shorts|streams|playlists))?/?$` | `https://www.youtube.com/c/RickAstley` | `MediaKind::Channel` |

### Regras de Normalização Canônica
1. Parâmetros de rastreamento e marketing (`si`, `feature`, `utm_*`, `ab_channel`, `fbclid`) são descartados na canonização.
2. Parâmetros de início de reprodução (`t` ou `start`) são preservados no `extra_metadata`, sem alterar o `ContentId` canônico de 11 caracteres.
3. URLs com `v=` e `list=` simultâneos: quando a intenção for o vídeo, extrai o item com contexto de playlist associada em `CollectionInfo`.

---

## 3. Tipos de Recurso

- **`MediaKind::Video`**: Vídeo padrão sob demanda (VOD), incluindo Shorts e transmissões arquivadas (DVR).
- **`MediaKind::Audio`**: Trilhas de áudio dedicadas do YouTube Music ou streams somente-áudio (Opus, AAC).
- **`MediaKind::Live`**: Transmissões ao vivo ativas com manifestos dinâmicos HLS/DASH.
- **`MediaKind::Playlist`**: Playlists de usuários, álbuns de música e mixagens automáticas.
- **`MediaKind::Channel`**: Canais e páginas de criadores contendo sub-coleções de mídias.

---

## 4. Autenticação e Gestão de Sessão

O extrator opera estritamente nos dois modos arquiteturais do Savor:

### 4.1 Modo AnonymousAuth (Padrão)
- Utiliza requisições anônimas à API Innertube com cliente configurado (`ANDROID`, `IOS`, `TV_EMBEDDED` ou `WEB`).
- Nenhum cookie de sessão é persistido ou enviado.
- Utiliza consent cookies neutros (`SOCS=CAESEwgDEgk2OTk4OTk5OTkaAmVuIAEaBgiA_LyaBg`) para contornar telas de consentimento de privacidade europeias (GDPR) sem autenticação.

### 4.2 Modo Netscape CookieJar (Autenticado)
- Utilizado para:
  - Acessar vídeos restritos por idade (Age-gate).
  - Acessar vídeos privados ou restritos a membros (Members-only) com permissão explícita.
  - Evitar desafios de detecção automatizada em IPs residenciais/comerciais.
- Cookies gerenciados:
  - Obrigatórios para autenticação: `SID`, `HSID`, `SSID`, `APISID`, `SAPISID`, `LOGIN_INFO`, `__Secure-1PSID`, `__Secure-3PSID`.
  - Opcionais/Preferências: `PREF` (fgl=pt, hl=en, etc.), `YSC`.
- Escopo de Envio: Restrito estritamente a `.youtube.com` e `.google.com` (endpoints `/youtubei/*`).
- Cookies expirados ou inválidos geram erro tipado `ExtractError::AuthenticationRequired` ou `ExtractError::SessionExpired`.

---

## 5. Fluxo de Resolução

```mermaid
flowchart TD
    A[URL de Entrada] --> B{Match & Canonização}
    B -->|Vídeo / Shorts / Live| C[Innertube Client: /youtubei/v1/player]
    B -->|Playlist / Canal| D[Innertube Client: /youtubei/v1/browse]
    
    C --> E{Resposta do Player}
    E -->|Status OK| F[Extrair Metadados & Formatos]
    E -->|Age-restricted / Login| G[Tentar Client Fallback ou Netscape Cookies]
    E -->|Erro / Indisponível| H[Lançar ExtractError Tipado]
    
    F --> I{Assinatura / Cipher?}
    I -->|Sim: signatureCipher ou n-param| J[Sandbox QuickJS: Decodificar via base.js]
    I -->|Não: URL Direta| K[Montar MediaFormat & Manifests]
    J --> K
    
    K --> L[ResolvedResource Builder]
    D --> M[Paginação com continuationCommand]
    M --> L
    L --> N[ResolvedResource Final]
```

### 5.1 Endpoints Innertube
1. **`/youtubei/v1/player`**:
   - Resolução de metadados de vídeo, streamingData, adaptiveFormats e legendas.
   - Headers necessários: `User-Agent`, `X-YouTube-Client-Name`, `X-YouTube-Client-Version`, `Content-Type: application/json`.
2. **`/youtubei/v1/browse`**:
   - Resolução de canais, abas e playlists.
3. **`/youtubei/v1/next`**:
   - Resolução de itens relacionados, metadados complementares e capítulos.

### 5.2 Decodificação de Assinatura e Parâmetro `n` via Sandbox JS
- Quando URLs de streaming exigem decodificação de assinatura (`signatureCipher` contendo `s`, `sp`, `url`) ou transformação de `n-parameter`:
  - O extrator obtém o player script JavaScript atual (`base.js`).
  - Executa a função pura de transformação dentro do `ExtractorJsSandbox` (QuickJS isolado).
  - Restrições de segurança aplicadas: sem acesso a rede, filesystem ou subprocessos; limites estritos de fuel e tempo de CPU (máximo 50ms por chamada); limite de memória de 4MB.
  - Cache de funções de transformação por hash do script `base.js`.

### 5.3 Paginação
- Playlists e canais retornam `continuationItemRenderer` contendo `continuationCommand.token`.
- O extrator encapsula este token dentro de um `PageCursor` serializável do `savor-extractor-sdk`.
- Permite retomada idempotente sem duplicar páginas já consumidas.

### 5.4 Renovação de URL de Mídia (`refresh_media_url`)
- URLs de streaming do YouTube incluem timestamp de expiração (`&expire=1723737600`).
- O método `refresh_media_url` invoca novamente `/youtubei/v1/player` com a identidade canônica do recurso, obtendo novas URLs frescas sem reprocessar metadados estruturais completos.

---

## 6. Formatos e Mídia

### 6.1 Mapeamento de Itags e Codecs
- **Vídeo (Adaptativo DASH/Progressivo)**:
  - Itag 18: 360p (H.264 + AAC, multiplexado)
  - Itag 22: 720p (H.264 + AAC, multiplexado)
  - Itags 137/136/135/134/133: 1080p/720p/480p/360p/240p (AVC1 / H.264)
  - Itags 248/247/244/243/242: 1080p/720p/480p/360p/240p (VP9)
  - Itags 399/398/397/396/395: 1080p/720p/480p/360p/240p (AV1)
  - Itags 313/401/271/272: 1440p (2K) e 2160p (4K), 4320p (8K) 60fps HDR
- **Áudio (Adaptativo)**:
  - Itags 140/139: AAC 128kbps / 48kbps (M4A)
  - Itags 251/250/249: Opus ~160kbps / ~70kbps / ~50kbps (WebM)
- **Manifestos**:
  - `hlsManifestUrl`: HLS m3u8 (usado principalmente em transmissões ao vivo).
  - `dashManifestUrl`: DASH MPD (distribuição multi-bitrate).

### 6.2 Legendas e Closed Captions
- Extraídas de `captionTracks` na resposta do player.
- Formatos suportados: VTT (`fmt=vtt`), TTML (`fmt=ttml`), JSON3 (`fmt=json3`).
- Diferenciação clara entre legendas manuais (`kind: standard`) e legendas automáticas geradas por IA (`kind: asr`).

### 6.3 Miniaturas (Thumbnails)
- Extraídas de `videoDetails.thumbnail.thumbnails` e formatadas por resolução decrescente (`maxresdefault.jpg`, `sddefault.jpg`, `hqdefault.jpg`, `mqdefault.jpg`, `default.jpg`).

### 6.4 Detecção e Política de DRM
- Streams protegidos por Widevine / FairPlay (ex: filmes pagos do YouTube Movies):
  - Detectados pela presença de `drmFamilies` ou `protectionHeader` no `streamingData`.
  - Em conformidade com `26_SEGURANCA_PRIVACIDADE_E_DRM.md`, o extrator **não** implementa desvio/quebra de DRM.
  - O recurso é marcado com `DrmInfo::protected("Widevine")` e o Savor rejeita a operação com erro claro e explicativo `ExtractError::DrmProtected`.

---

## 7. Identidade Canônica e Deduplicação

- **`PlatformId`**: `youtube`
- **`ExtractorId`**: `youtube`
- **`ContentId`**: 11 caracteres exatos (ex: `dQw4w9WgXcQ`).
- **`ResourceIdentity`**: `youtube:youtube:dQw4w9WgXcQ`
- **`CanonicalUrl`**: `https://www.youtube.com/watch?v=dQw4w9WgXcQ`
- **`ArchiveKey`**: `youtube:dQw4w9WgXcQ`

---

## 8. Erros Conhecidos e Diagnóstico

| Cenário de Erro | Sinalizador Innertube / HTTP | Tratamento / `ExtractError` |
|---|---|---|
| Vídeo Inexistente ou Deletado | `playabilityStatus.status == "ERROR"` ("This video does not exist") | `ExtractError::NotFound` |
| Vídeo Privado | `playabilityStatus.status == "LOGIN_REQUIRED"` ("This is a private video") | `ExtractError::AccessDenied` |
| Restrição de Idade (Age-Gate) | `playabilityStatus.status == "LOGIN_REQUIRED"` ("Sign in to confirm your age") | `ExtractError::AuthenticationRequired` |
| Bloqueio Geográfico | `playabilityStatus.status == "UNPLAYABLE"` ("The uploader has not made this video available in your country") | `ExtractError::GeoRestricted` |
| Rate Limit / Desafio Anti-Bot | HTTP 429 ou `playabilityStatus.status == "UNPLAYABLE"` ("Sign in to confirm you're not a bot") | `ExtractError::RateLimited` |
| Live Não Iniciada | `playabilityStatus.liveStreamability` com `scheduledStartTime` | `ExtractError::ResourcePending` |
| Conteúdo Exclusivo de Membros | `playabilityStatus.status == "LOGIN_REQUIRED"` ("Join this channel to get access to members-only content") | `ExtractError::MembershipRequired` |

---

## 9. Matriz de Fixtures e Testes

Para validação completa nas sessões de implementação subsequentes (S0155, S0156, S0157):

1. **Testes de Matching de URL**:
   - Positivos: `watch?v=`, `youtu.be/`, `shorts/`, `live/`, `embed/`, `playlist?list=`, `/@handle/videos`, `music.youtube.com/watch?v=`.
   - Negativos: `vimeo.com/*`, `dailymotion.com/*`, domínios com prefixo falso (`fakeyoutube.com`).
2. **Fixtures Offline de Parsing**:
   - `fixtures/extractors/youtube/player_regular_video.json`: VOD comum com streams DASH e legendas.
   - `fixtures/extractors/youtube/player_shorts.json`: Vídeo vertical Shorts.
   - `fixtures/extractors/youtube/player_age_restricted.json`: Resposta de age-gate.
   - `fixtures/extractors/youtube/player_drm_protected.json`: Resposta com Widevine.
   - `fixtures/extractors/youtube/browse_playlist.json`: Resposta de playlist com continuation token.
   - `fixtures/extractors/youtube/base_player_script.js`: Script do player para teste de decodificação de assinatura e parâmetro n no sandbox.
3. **Golden Tests**:
   - Comparação do `ResolvedResource` gerado a partir das fixtures contra arquivos golden JSON versionados.
4. **Testes de Contrato de Autenticação**:
   - Verificação de envio exclusivo de cookies para domínios autorizados.
   - Redação de cookies e dados de sessão nos logs de observabilidade.
5. **Canary Online**:
   - Suíte de smoke test online isolada (`#[ignore]` no CI padrão), executável sob demanda.

---

## 10. Critérios de Aceite da Especificação

- [x] O documento segue integralmente a estrutura de `31_TEMPLATE_DE_EXTRACTOR.md`.
- [x] Todos os domínios, padrões de URL e regras de normalização estão formalizados.
- [x] Os fluxos anônimo e autenticado via Netscape estão descritos com escopo estrito de cookies.
- [x] O fluxo de resolução Innertube e execução no sandbox QuickJS estão documentados sem dependências de ferramentas externas (`yt-dlp`, etc.).
- [x] A política de detecção e não-contorno de DRM está expressamente definida.
- [x] A taxonomia de erros cobre todos os estados conhecidos do YouTube.
