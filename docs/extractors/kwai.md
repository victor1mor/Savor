# Extractor Spec: Kwai

Especificação do extrator do Kwai no Savor, no formato do template `31_TEMPLATE_DE_EXTRACTOR.md`.
Reescrita em 30/11/2026 (S0261) com o que foi **medido** no site público; a versão anterior
descrevia GraphQL, galeria e perfil que nunca existiram no código.

Prova do download real: [`docs/provas/kwai.md`](../provas/kwai.md).

---

## 1. Identidade

- **ID do Extrator**: `kwai`
- **Plataforma**: `Kwai`
- **Domínios aceitos** (todos medidos em 30/11/2026):
  - `www.kwai.com`, `kwai.com` — página do vídeo;
  - `m.kwai.com` — `/photo/<id do usuário>/<id do vídeo>` (301 para `www.kwai.com`);
  - `kw.ai`, `s.kw.ai`, `k.kwai.com`, `kwai-video.com` — links curtos `/p/<código>` (302 para a
    página do vídeo).
- **Kuaishou** (`kuaishou.com`, `v.kuaishou.com`): é o serviço chinês da mesma empresa, outro site.
  É reconhecido só para recusar com código 2.
- **Estado de Maturidade**: `stable` (S0261, 30/11/2026), só para vídeo público sem login.
- **Juiz**: o yt-dlp 2026.11.23 **não tem** extrator do Kwai (`--list-extractors`). O fluxo foi
  medido direto no site.

---

## 2. URLs Suportadas e Normalização

| Tipo de Recurso | Padrão | Exemplo | Resultado |
|---|---|---|---|
| Vídeo | `https://(www.)kwai.com/@<usuário>/video/<id numérico>` | `https://www.kwai.com/@_minevlog_/video/5257539725394987314` | `MediaKind::Video` |
| Vídeo sem usuário | `https://www.kwai.com/video/<id>` | `https://www.kwai.com/video/5257539725394987314` | `MediaKind::Video` |
| Vídeo (celular) | `https://m.kwai.com/photo/<id do usuário>/<id>` | `https://m.kwai.com/photo/150001769031422/5257539725394987314` | `MediaKind::Video` |
| Link curto | `https://{kw.ai,s.kw.ai,k.kwai.com,kwai-video.com}/p/<código>` | `https://kw.ai/p/CCzy11ul` | segue o 302, depois igual a "Vídeo" |
| Perfil | `https://www.kwai.com/@<usuário>` | `https://www.kwai.com/@_minevlog_` | recusado, código 2 |
| Live | `/@<usuário>/live`, `/live/...` | `https://www.kwai.com/@_minevlog_/live` | recusada, código 2 (nenhuma live medida) |

### Regras de normalização (CanonicalUrl)

1. Parâmetros de rastreio (`cc`, `share_id`, `share_device_id`, `userId`, `timestamp`...) são
   descartados: o Savor pede só `https://www.kwai.com/@<usuário>/video/<id>` (ou `/video/<id>`).
2. O link curto é pedido **sem cookie**; do destino só se aproveita o id (e o usuário).
3. A `canonical_url` do recurso é `https://www.kwai.com/@<kwai_id>/video/<id>`, com o `kwai_id`
   que a própria página informa.

---

## 3. Tipos de Recurso

- **`MediaKind::Video`**: o único tipo provado. Formatos MP4 completos (vídeo + áudio AAC).
- Post sem vídeo (foto ou carrossel): **recusado** com código 2. Nenhum foi achado ao vivo (todos os
  itens medidos tinham `ext_params.mtype: 3`, vídeo).

---

## 4. Autenticação e Gestão de Sessão

### 4.1 Modo AnonymousAuth (padrão)

- Página pública, sem conta, sem cookie, `User-Agent: Savor/1.0`. Nenhum User-Agent de navegador
  ou de celular, nenhuma assinatura de app, nenhum device id.
- O CDN (`*.kwai.net`) entrega o MP4 sem cookie e sem `Referer`.

### 4.2 Modo Netscape CookieJar

- Com `--cookies`, o cabeçalho `Cookie` vai **só** no pedido da página do vídeo em `www.kwai.com`.
  Nunca no link curto, no CDN, em `MediaFormat.http_headers`, no plano ou no SQLite.
- Cookies que o Kwai grava para qualquer visitante (`kpn`, `apptype`, `sys`, `client_type`,
  `bucket`, `client_key`, `i18n_redirected`, `countryInfo`, `webDid`, `did`, `webDidWithTime`)
  não contam como sessão. Qualquer outro cookie é tratado como possível sessão.
- Sessão enviada e página com `state.isLogin: false` → recusa silenciosa: sem novo pedido, recurso
  com o aviso `cookies_expired_warning`.
- HTTP 401/403 ou ida para `/login` → UMA nova tentativa sem cookies; se abrir, aviso
  `cookies_expired_warning`; se não, `AuthenticationRequired` (código 4). No máximo 2 pedidos.
- Login com conta real **não foi provado** (nenhuma conta usada).

---

## 5. Fluxo de Resolução (sem sandbox de JavaScript)

```mermaid
flowchart TD
    A[URL do Kwai] --> B{Rota}
    B -->|Link curto| C[GET /p/código sem cookie, segue 302]
    C --> D
    B -->|Vídeo| D[GET página do vídeo, Cookie só aqui]
    B -->|Perfil, live, Kuaishou| X[UnsupportedUrl, código 2]
    D --> E[Ler window.__NUXT__ só como literais]
    E --> F{Item com photo_id_str = id}
    F -->|não há| N[ExtractionFailed: não encontrado]
    F -->|marca de DRM| R[DrmProtected, código 5]
    F -->|sem vídeo| X
    F -->|representações MP4 em *.kwai.net| G[ResolvedResource Video]
```

- O estado vem como `window.__NUXT__=(function(a,b,...){X[0]={...};return {...}}(valores))`.
- O Savor **não executa** esse JavaScript (nem no sandbox QuickJS / JsSandbox do projeto). O leitor
  `parse_nuxt_state` aceita só literais (texto, número, lista, objeto, `true`/`false`/`null`,
  `void 0`, `Array(n)`), nomes que apontam para os valores passados à função e atribuições
  `X[n]=...` / `X.campo=...`. Qualquer outra construção (chamada, `new`, operador, acesso a campo)
  faz a leitura falhar. Limites: 8 MB de bloco, 96 níveis de aninhamento, `Array(n)` até 100.000.

---

## 6. Formatos, Qualidades e DRM

Medido em 30/11/2026 (ffprobe) no vídeo `5257539725394987314`:

| `format_id` | Origem na página | Arquivo | Escolha |
|---|---|---|---|
| `mp4-h264` | `representation` com `videoCodec: "avc"` (`_b_...mp4`) | `720x1280` H.264 ~2.953 kbps + AAC, 32.895.306 bytes | **padrão** (maior bitrate) |
| `mp4-hevc` | `representation` com `videoCodec: "hevc"` (`_sl200Ohd1_...mp4`) | `720x1280` HEVC ~1.957 kbps + AAC, 21.821.714 bytes | alternativa |
| `mp4-main` | `main_mv_urls[0]` (só se faltar `transcode_manifest_info`) | o mesmo arquivo da H.264 | reserva |

- Só URLs `https://*.kwai.net` viram formato; outras são ignoradas.
- **Marca d'água:** o arquivo entregue não tem marca d'água visível (quadros conferidos em 5 s e
  80 s). Nenhum truque foi usado para isso: é o arquivo que a página oferece.

### Política de DRM

- O Kwai real não usa DRM nos vídeos medidos. Por defesa, marca de DRM no item (`drm`, `drmType`,
  `widevine`, `fairplay`, `playready`...) vira `ExtractError::DrmProtected` (código 5), sem contorno
  (ADR-0009). Coberto por teste sintético.

---

## 7. Identidade Canônica

- **Plataforma**: `PlatformId::parse("kwai")`
- **Extrator**: `ExtractorId::parse("kwai")`
- **ContentId**: o id numérico do vídeo (`photo_id_str`), ex. `5257539725394987314`.
- **CanonicalUrl**: `https://www.kwai.com/@<kwai_id>/video/<id>`.
- **Título**: a legenda (`caption`); quando a legenda é vazia ou `...` (como o Kwai marca vídeo sem
  legenda), `Vídeo de <nome> no Kwai`.

---

## 8. Erros Conhecidos e Mapeamento

| Condição | Resposta medida / tratada | Erro Savor | Código CLI |
|---|---|---|---|
| Id inexistente, apagado ou privado | HTTP 200 com `photoList` vazio (medido) | `ExtractError::ExtractionFailed` ("não encontrado") | 6 |
| 404 / 410 | — | `ExtractError::ExtractionFailed` ("não encontrado") | 6 |
| 429 | `Retry-After` repetido só se seguro; sem nova tentativa | `SavorError::rate_limit` (`KWAI_RATE_LIMITED`) | 6 |
| 5xx | — | `SavorError::network` (`KWAI_SERVER_ERROR`) | 6 |
| Outro 4xx | — | `ExtractError::ExtractionFailed` ("HTTP n") | 6 |
| 401/403 ou `/login` sem cookies | — | `ExtractError::AuthenticationRequired` | 4 |
| Cookies recusados e anônimo recusado | — | `ExtractError::AuthenticationRequired` | 4 |
| Página sem `__NUXT__` ou com construção desconhecida | — | `ExtractError::ExtractionFailed` ("sem os dados") | 6 |
| Link curto inválido | `kw.ai` responde 200 nele mesmo (medido) | `ExtractError::ExtractionFailed` ("Link curto") | 6 |
| Perfil, live, post sem vídeo, Kuaishou | — | `ExtractError::UnsupportedUrl` | 2 |
| Marca de DRM | — | `ExtractError::DrmProtected` | 5 |
| `--cookies` inexistente / malformado | — | `COOKIES_FILE_UNREADABLE` / `COOKIES_FILE_INVALID` | 4 |

---

## 9. Fixtures e Testes

- `fixtures/extractors/kwai/video_page.html`: página real do vídeo `5257539725394987314`,
  enxuta (só o bloco `__NUXT__`, sem os recomendados e sem metatags; `tag=` das URLs do CDN trocado
  por `REMOVIDO`).
- `fixtures/extractors/kwai/not_found.html`: página real de um id inexistente.
- Testes sem rede: `crates/savor-testkit/tests/kwai_extractor_test.rs`.
- Testes ao vivo (`#[ignore]`): `kwai_live_*` em `crates/savor/tests/integration.rs`
  (`cargo test --workspace --locked -- --ignored kwai`).

---

## 10. Critérios de Aceite

1. Download real pela CLI, com prova em `docs/provas/kwai.md` (data, comando, endereço, tamanho,
   SHA-256, ffprobe).
2. Ligado em `resolve_resource` e `online_descriptors` (`crates/savor-core/src/execution.rs`).
3. Testes sem rede com fixtures reais; testes ao vivo `kwai_live_*`.
4. Cookies só na página; recusa com aviso ou UMA nova tentativa; nenhum segredo no recurso, plano ou
   SQLite.
5. Canary (`KWAI_CANARY_URL`), entrada `stable` em `health.json` e linha em `HEALTH.md`.
