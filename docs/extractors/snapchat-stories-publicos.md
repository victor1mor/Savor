# Extractor Spec: Snapchat (Spotlight e stories públicas)

Ficha do extrator `snapchat_stories_publicos`, no formato do `31_TEMPLATE_DE_EXTRACTOR.md`.
Reescrita em 03/12/2026 (S0369) com o que foi medido no site real; a versão anterior dizia
`stable` sem prova, prometia link curto, HLS e JavaScript, e o código só lia o endereço.
Prova: [docs/provas/snapchat.md](../provas/snapchat.md).

---

## 1. Identidade

- **ID do Extrator**: `snapchat_stories_publicos`
- **Plataforma**: `Snapchat-stories-publicos`
- **Domínios aceitos**: `snapchat.com`, `www.snapchat.com`, `story.snapchat.com` (links antigos) e
  `t.snapchat.com` (só para recusar). Outros subdomínios de `snapchat.com` são recusados.
- **Versão do Contrato**: `v1`
**Suporte verificado em 14/12/2026.** O Savor baixa vídeos do Spotlight e stories ativas de perfis públicos.

---

## 2. URLs Suportadas e Normalização

| Tipo | Padrão | Exemplo | Resultado |
|---|---|---|---|
| Vídeo do Spotlight | `https://www.snapchat.com/spotlight/<id>` | `https://www.snapchat.com/spotlight/W7_EDlXWTBiXAEEniNoMPwAAYeG9xcGd0ZWd3AZ14BVv0AZ14BQkrAAAAAQ` | `MediaKind::Video` |
| Spotlight com o autor | `https://www.snapchat.com/@<usuário>/spotlight/<id>` | `https://www.snapchat.com/@nasa/spotlight/W7_ED...AAAAAQ` | o mesmo vídeo |
| Spotlight embutido | `https://www.snapchat.com/spotlight/<id>/embed` | — | o mesmo vídeo |
| Story ativa do perfil | `https://www.snapchat.com/@<usuário>` | `https://www.snapchat.com/@realmadrid` | `MediaKind::Gallery` (ou `Video`/`Image` com 1 snap) |
| Endereço de "adicionar" | `https://www.snapchat.com/add/<usuário>` | `https://snapchat.com/add/realmadrid` | a mesma story |
| Links antigos | `https://story.snapchat.com/s/<usuário>`, `https://story.snapchat.com/@<usuário>` | `https://story.snapchat.com/s/realmadrid` | a mesma story |
| Um snap da story | `https://www.snapchat.com/@<usuário>/<id do snap>` | `https://www.snapchat.com/@realmadrid/Mn89...AAAAAA` | `MediaKind::Video` ou `MediaKind::Image` |

`<usuário>`: começa com letra; letras, dígitos, `.`, `_` e `-`; 2 a 32 caracteres; vira minúsculas.
`<id>`: base64 de URL (letras, dígitos, `_`, `-`), 20 a 128 caracteres (medido: 58).

### Recusadas (sem acessar a rede)

| Rota | Exemplo | Código CLI |
|---|---|---|
| Link curto | `t.snapchat.com/<código>`, `snapchat.com/t/<código>` | 2 ("ainda não suportado") |
| Feed do Spotlight sem id | `snapchat.com/spotlight` | 2 |
| Destaque (highlight) | `snapchat.com/@<usuário>/highlight/<id>` | 2 |
| Outras rotas | `discover`, `lens`, página inicial, outros subdomínios | 2 |

### Normalização

- Spotlight: o pedido vai para `https://www.snapchat.com/spotlight/<id>`; o site manda (307/308)
  para `/@<usuário>/spotlight/<id>`. Parâmetros como `share_id` e `locale` são ignorados.
- Story: o pedido vai sempre para `https://www.snapchat.com/@<usuário>` (o site manda `/add/` e os
  links de `story.snapchat.com` para lá).
- `CanonicalUrl`: Spotlight `https://www.snapchat.com/@<usuário>/spotlight/<id>` (o `url` do
  `VideoObject`); story `https://www.snapchat.com/@<usuário>`; snap
  `https://www.snapchat.com/@<usuário>/<id do snap>`.

---

## 3. Tipos de Recurso

- **`MediaKind::Video`**: MP4 (H.264 + AAC) do Spotlight ou de um snap de vídeo da story.
- **`MediaKind::Image`**: JPEG de um snap de foto da story.
- **`MediaKind::Gallery`**: story com mais de um snap; os filhos na ordem da story (`snapIndex`).

Snap de outro tipo (nunca medido): fica de fora com aviso; se nenhum sobrar, código 2.

---

## 4. Autenticação e Gestão de Sessão

### 4.1 AnonymousAuth (padrão, o único provado)

- Páginas públicas que o Snapchat serve a qualquer visitante, `User-Agent: Savor/1.0`.
- Sem conta, sem API, sem chave do site, sem desafio anti-robô, sem `User-Agent` de navegador.

### 4.2 Cookies Netscape

- Com `--cookies`, o cabeçalho `Cookie` vai SOMENTE no pedido da página em `www.snapchat.com`;
  nunca para o CDN (`*.sc-cdn.net`), nunca em `MediaFormat.http_headers`, no plano ou no SQLite.
- Medido: com cookies inventados a página volta igual (HTTP 200, sem sinal de sessão), então não
  há aviso.
- Se o Snapchat recusar (HTTP 401/403): UMA nova tentativa sem cookies; se abrir, o recurso sai
  com `cookies_expired_warning`; se não, código 4. No máximo 2 pedidos.
- Perfil pessoal (stories só para amigos, no app): código 4, mesmo com cookies. O Savor não usa
  conta do Snapchat.

---

## 5. Fluxo de Resolução

```mermaid
flowchart TD
    A[URL snapchat.com] --> B{Rota}
    B -->|link curto, highlight, feed, outras| R2[código 2, sem rede]
    B -->|Spotlight| C[GET /spotlight/id]
    C -->|HTTP 404| E6[código 6]
    C -->|200| D{ld+json VideoObject com o id?}
    D -->|não| E6
    D -->|sim| V[Video MP4]
    B -->|Story / snap| P[GET /@usuario]
    P -->|HTTP 404| E6
    P -->|200| Q{Tipo do perfil}
    Q -->|simplified ou userInfo| E4[código 4: perfil pessoal]
    Q -->|public ou publicProfileInfo| S{Itens da story ativa}
    S -->|vazia| E6b[código 6: sem story ativa]
    S -->|snap pedido ausente| E6c[código 6: story vencida]
    S -->|1 snap| I[Video ou Image]
    S -->|vários| G[Gallery]
```

### Sandbox de JavaScript

O Savor lê o JSON do Spotlight e os blocos `self.__next_f` do perfil, sem executar JavaScript.
Confere a rota do perfil e o tipo de reprodução antes de ler `sequence.items`. Destaques ficam fora da story. O formato anterior com `__NEXT_DATA__` continua aceito.

---

## 6. Formatos, Qualidades e DRM

- Vídeo do Spotlight: `format_id` `mp4`, `Protocol::Direct`, `contentUrl` do CDN
  (`cf-st.sc-cdn.net`), resolução do `VideoObject` (medido: `540x960`, igual ao `ffprobe`).
- Snap de vídeo: `format_id` `mp4`; snap de foto: `format_id` `photo`, `jpg`. A página não diz a
  resolução dos snaps.
- É a única versão que a página pública oferece. Os endereços do CDN têm um parâmetro `mo` que
  descreve a versão; o Savor não monta endereço que a página não deu.
- **DRM**: o Snapchat não usa DRM nas páginas públicas. Marca de DRM (`drm_protected`, `widevine`,
  `fairplay`, `playready`, `encrypted-media`) → `ExtractError::DrmProtected`, código 5 (caso
  sintético).

---

## 7. Identidade Canônica

- **Plataforma**: `PlatformId::parse("snapchat_stories_publicos")`
- **Extrator**: `ExtractorId::parse("snapchat_stories_publicos")`
- **ContentId**: `spotlight_<id>`, `story_<usuário>` (galeria), `story_<usuário>_<id do snap>`
- **CanonicalUrl**: ver a seção 2.

---

## 8. Erros Conhecidos e Mapeamento

| Condição | O que o site mostra | `ExtractError` | Código CLI |
|---|---|---|---|
| Spotlight inexistente ou removido | HTTP 404 (a página traz vídeos sugeridos de outros autores, que o Savor não baixa) | `ExtractionFailed` | 6 |
| Página do Spotlight sem `VideoObject` do id | HTTP 200 | `ExtractionFailed` | 6 |
| Perfil inexistente | HTTP 404 | `ExtractionFailed` | 6 |
| Perfil sem story ativa | HTTP 200, sem itens na story | `ExtractionFailed` | 6 |
| Story vencida (snap pedido não está mais na lista) | HTTP 200 | `ExtractionFailed` | 6 |
| Perfil pessoal (privado) | HTTP 200, `userProfile.$case = userInfo` | `AuthenticationRequired` | 4 |
| HTTP 410 | — | `ExtractionFailed` | 6 |
| HTTP 429 | `Retry-After` na mensagem, sem nova tentativa | `SNAPCHAT_RATE_LIMITED` | 6 |
| HTTP 5xx | — | `SNAPCHAT_SERVER_ERROR` | 6 |
| HTTP 401/403 | — | `AuthenticationRequired` | 4 |
| Endereço final fora de `www.snapchat.com` | — | `ExtractionFailed` | 6 |
| Mídia fora do CDN `sc-cdn.net` | — | `ExtractionFailed` (snap fica de fora com aviso) | 6 |

---

## 9. Fixtures e Testes

- `fixtures/extractors/snapchat_stories_publicos/*.html`: páginas reais de 03/12/2026, enxutas:
  `spotlight_video` (NASA, só os `ld+json`), `spotlight_not_found` (trecho da página 404 com um
  vídeo sugerido), `profile_story_mixed` (Real Madrid, 4 fotos e 2 vídeos), `profile_no_story`
  (NASA), `profile_private` (perfil pessoal, nome trocado por exemplo).
- Os três `.json` antigos da pasta (`fixture_success.json`, `drm_protected.json`,
  `error_not_found.json`) eram inventados; foram apagados em 03/12/2026.
- Testes sem rede: `crates/savor-testkit/tests/snapchat_stories_publicos_extractor_test.rs`.
- Testes ao vivo: `cargo test --workspace --locked -- --ignored snapchat`.

---

## 10. Critérios de Aceite

1. Download real pela CLI de vídeo do Spotlight e de story pública (foto e vídeo), sem conta (feito:
   ver a prova).
2. Ligado em `resolve_resource` e `online_descriptors` (`crates/savor-core/src/execution.rs`).
3. Erros tipados e rotas recusadas como na seção 8.
4. Cookies só na página, nunca no CDN, plano ou SQLite.
5. Sem conta e sem `User-Agent` de navegador: o que exige conta fica recusado (código 4).
