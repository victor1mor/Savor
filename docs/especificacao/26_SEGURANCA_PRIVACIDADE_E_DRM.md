# Segurança, Privacidade e DRM

## 1. Visão Geral e Postura de Segurança

O Savor adota segurança em profundidade (*defense-in-depth*), princípio do menor privilégio (*least privilege*) e mitigação ativa contra vetores adversariais em toda a cadeia de processamento de mídia.

Nenhuma entrada externa (URLs, manifests, metadados, títulos, scripts JS ou plugins de terceiros) é considerada confiável.

---

## 2. Matriz de Modelo de Ameaças (STRIDE)

| Categoria STRIDE | Vetor de Ameaça Mapeado | Superfície de Ataque | Controles e Mitigações Implementados | Evidências / Testes Automatizados |
|---|---|---|---|---|
| **Spoofing** | Identidades forjadas de recursos ou hosts | `savor-domain`, `savor-net` | Identidade canônica obrigatória (`PlatformId`, `ExtractorId`, `ContentId`), normalização rígida de URLs e chaves de host (`HostKey`, `CanonicalUrl`). | `tests/threat_model_test.rs`, `crates/savor-domain/src/urls.rs` |
| **Tampering** | Injeção de Path Traversal em nomes de arquivos e templates | Nomes de títulos remotos, caminhos de destino | Sanitização rigorosa (`sanitize_filename`, `sanitize_path`), bloqueio de `..`, `/`, `\`, `\0` e prefixação automática de nomes reservados Win32 (`CON`, `PRN`, `AUX`, `NUL`, `COM1..9`, `LPT1..9`). Resolução segura de colisões. | `tests/threat_model_test.rs`, `crates/savor-domain/src/paths.rs` |
| **Tampering** | Injeção de comandos em subprocessos de mídia | Invocação de FFmpeg/ffprobe | Chamada direta via `std::process::Command` com vetor de argumentos explícito; proibição total de passagem por shell (`sh -c`, `cmd.exe /c`, `powershell`). | `tests/threat_model_test.rs`, `crates/savor-media/src/ffmpeg.rs` |
| **Information Disclosure** | Vazamento de cookies, tokens de auth e URLs privadas em logs | Logs, tracing spans, mensagens de erro, bundles doctor | Redaction centralizada (`Redactor`, `debug_redacted`, `redact_url`), mascaramento automático de credenciais `[REDIGIDO]`, scoping estrito de `CookieJar` (domínio, path, flag `secure`, `http_only`). | `tests/threat_model_test.rs`, `crates/savor-domain/src/redaction.rs`, `crates/savor-auth/src/netscape.rs` |
| **Denial of Service** | Manifest Bombs, loops de redirecionamento, URLs privadas (SSRF) | Motor de download HTTP, HLS, DASH, Daemon HTTP API | Política de SSRF ativa por padrão (`SsrfPolicy` bloqueia RFC 1918, RFC 3927/metadados de nuvem 169.254.169.254, loopback e portas de infraestrutura). Limites rígidos de redirects (máx 10), profundidade de manifests e timeout com cancelamento gracioso. | `tests/ssrf_test.rs`, `tests/redirect_tls_timeout_test.rs`, `tests/threat_model_test.rs` |
| **Elevation of Privilege** | Execução de código arbitrário via JS / Plugins WASM | Runtimes de extractors e plugins | QuickJS sandbox sem acesso a filesystem, rede ou variáveis de ambiente com limites estritos de memória e fuel; Wasmtime sandbox com isolamento de memória linear e negação de capacidades por padrão (capabilities-based security). | `crates/savor-js`, `crates/savor-plugin-host`, `tests/security_test.rs` |

---

## 3. Diretrizes de Privacidade

1. **Modo Anônimo por Padrão:** O motor executa em modo `AnonymousAuth` caso nenhum perfil ou cookie seja fornecido explicitamente. Nenhum cookie de rastreamento é persistido ou propagado entre origens.
2. **Scoping de Cookies:** Cookies importados via Netscape nunca são enviados para domínios diferentes do escopo (`domain` e `path`). A flag `secure` é rigorosamente respeitada, impedindo envio sobre HTTP plano.
3. **Doctor Sanitizado:** O comando `savor doctor --bundle` gera diagnósticos locais garantindo que zero tokens, cookies ou credenciais de proxy sejam incluídos nos relatórios.

---

## 4. Política Soberana sobre DRM

1. **Classificação e Sinalização:** O Savor reconhece esquemas de proteção de conteúdo (`ContentProtection` em DASH e tags de DRM em HLS). Quando detectados, são devidamente reportados e classificados via DTOs tipados.
2. **Representações Abertas:** Se a plataforma disponibilizar simultaneamente representações não protegidas (ex: áudio/vídeo abertos ou transmissões públicas), o Savor prioriza e processa tais representações.
3. **Não-Bypass:** O Savor **NÃO** implementa, **NÃO** distribui e **NÃO** oferece suporte a quebra de criptografia, extração indevida de chaves Widevine/PlayReady/FairPlay, violação de DMCA ou bypass de controle de acesso tecnológico.

---

## 5. Divulgação Responsável e Incidentes

Conforme estabelecido em [`SECURITY.md`](../../SECURITY.md), qualquer vulnerabilidade de segurança deve ser reportada de forma privada aos mantenedores através do canal seguro indicado, com prazo de embargo padrão de 90 dias antes de qualquer divulgação pública.
