# Extractor Spec: OneDrive (Compartilhamento Público)

Documento de especificação técnica formal do extrator nativo do OneDrive para compartilhamentos públicos no Savor, em conformidade com o template soberano `31_TEMPLATE_DE_EXTRACTOR.md` e o roadmap `30_ROADMAP_100_SITES.md`.

---

## 1. Identidade

- **ID do Extrator**: `onedrive_publico`
- **Plataforma**: `OneDrive-publico`
- **Domínios Oficiais Suportados**:
  - `onedrive.live.com`
  - `1drv.ms`
  - `sharepoint.com`
- **Responsável**: Equipe Core Savor
- **Versão do Contrato**: `v1`
- **Estado de Maturidade**: `stable` (especificado, implementado, integrado e validado nas sessões S0466, S0467 e S0468)

---

## 2. URLs Suportadas e Normalização

| Tipo de Recurso | Padrão / Expressão Regular | Exemplo Sanitizado | Resultado Esperado |
|---|---|---|---|
| Arquivo de Mídia / Download | `^https?://(?:onedrive\.live\.com|1drv\.ms)/(?:embed|view|redir|download)\?(?:.*&)?(?:cid|resid|id)=([a-zA-Z0-9!_-]+)(?:&.*)?$` | `https://onedrive.live.com/?cid=1234567890ABCDEF&id=1234567890ABCDEF!123` | `MediaKind::Video` / `MediaKind::Image` / `MediaKind::Audio` / `MediaKind::Direct` (Download direto de arquivo compartilhado) |
| Link Curto 1drv.ms | `^https?://1drv\.ms/(?:[a-z]/)?([a-zA-Z0-9!_-]+)(?:\?.*)?$` | `https://1drv.ms/v/s!Abcdef123456` | `MediaKind::Video` / `MediaKind::Direct` (Resolvido para URL canônica correspondente) |
| Pasta Pública Compartilhada | `^https?://onedrive\.live\.com/\?id=([a-zA-Z0-9!_-]+)&cid=([a-zA-Z0-9]+)(?:&.*)?$` | `https://onedrive.live.com/?id=FOLDER_ID&cid=CID_ID` | `MediaKind::Playlist` (Pasta pública desdobrada em jobs) |

### Regras de Normalização Canônica
1. **Conversão de Links de Visualização para Download Direto**: Parâmetros como `download=1` ou API `download.aspx` são gerados a partir do `resid` / `cid`.
2. **Resolução de Links Curtos `1drv.ms`**: Links curtos são normalizados para `onedrive.live.com`.

---

## 3. Tipos de Recurso

- **`MediaKind::Direct`**: Download direto do arquivo original (vídeo, foto, áudio ou documento).
- **`MediaKind::Video`**: Vídeos com stream direto MP4/MKV.
- **`MediaKind::Image`**: Fotos em alta definição.
- **`MediaKind::Audio`**: Músicas e faixas de áudio.
- **`MediaKind::Playlist`**: Pastas compartilhadas.

---

## 4. Autenticação e Gestão de Sessão

### 4.1 Modo AnonymousAuth (Padrão)
- Utiliza a API pública de itens compartilhados do OneDrive (`/Items(id)?select=...`, download direto via `resid`).
- Opera sem login para arquivos configurados como públicos.

### 4.2 Modo Netscape CookieJar (Autenticado)
- Utilizado para arquivos corporativos SharePoint ou itens que exigem autenticação Microsoft.
- **Cookies Gerenciados**: `FedAuth`, `rtFa`, `WLSSC`.
- **Escopo Estrito**: `.live.com`, `.sharepoint.com`.

---

## 5. Fluxo de Resolução e Sandbox

```mermaid
flowchart TD
    A[URL OneDrive / 1drv.ms] --> B{Match & Extração de ResId/CId}
    B -->|Link Curto 1drv.ms| C[Resolver Redirecionamento Canônico]
    B -->|Arquivo Compartilhado| D[Consultar Endpoint de Download Direto / API]
    B -->|Pasta Compartilhada| E[Consultar Lista de Itens da Pasta]
    
    D --> F[Montar ResolvedResource Direct / Video / Image]
    E --> G[Montar ResolvedResource Playlist com Filhos]
    
    F --> H[ResolvedResource]
    G --> H
```

### Execução de JavaScript Sandbox (QuickJS / JsSandbox)
- Utilizado para processar configurações embutidas na página web do OneDrive quando necessário.

---

## 6. Formatos, Qualidades e DRM

### 6.1 Mapeamento de Formatos
- **Direct Raw Download**: `format_id`: `direct-raw`, Protocolo: `Protocol::Direct`.
- **Direct Video MP4**: `format_id`: `video-mp4`, Extensão: `mp4`, Protocolo: `Protocol::Direct`.

### 6.2 Política de DRM
- Arquivos protegidos por DRM emitem `ExtractError::UnsupportedDrm`.

---

## 7. Identidade Canônica

- **Plataforma**: `PlatformId::parse("onedrive_publico")`
- **Extrator**: `ExtractorId::parse("onedrive_publico")`
- **ContentId**: `file_<resid>`, `folder_<resid>`
- **CanonicalUrl**: `https://onedrive.live.com/?id=<resid>&cid=<cid>`

---

## 8. Erros Conhecidos e Mapeamento

| Condição Remota | Resposta / Código | Erro Savor | Ação |
|---|---|---|---|
| Arquivo inexistente | 404 Not Found | `ExtractError::NotFound` | Falha definitiva |
| Acesso negado | 403 Forbidden / Login required | `ExtractError::AuthenticationRequired` | Importar cookies Netscape |
| Rate Limit | 429 Too Many Requests | `ExtractError::RateLimited` | Aplicar backoff |

---

## 9. Fixtures e Testes

- `fixtures/extractors/onedrive_publico/`:
  - `file_shared_link.json`: Arquivo compartilhado com link direto e metadados.
  - `folder_shared_listing.json`: Pasta compartilhada com múltiplos arquivos.
  - `error_not_found.json`: Erro 404.

---

## 10. Critérios de Aceite

1. `docs/extractors/onedrive-publico.md` existe e passa nos testes de `extractor_specs_test.rs`.
2. Matching de links diretos, `1drv.ms` e pastas.
3. Resolução offline de fixtures para golden resource.
4. Download direto de arquivos e desdobramento de pastas.
5. Scoping estrito de cookies e maturidade stable.
