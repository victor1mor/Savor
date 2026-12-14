# Política de Segurança do Savor (SECURITY.md)

O projeto **Savor** prioriza a segurança, a privacidade dos dados do usuário e o manuseio responsável de credenciais. Esta política define as diretrizes para reporte privado de vulnerabilidades, a postura técnica de segurança e o compromisso com a privacidade.

---

## 1. Versões Suportadas

A primeira versão pública é a 0.1.0.
Para relatar problemas, informe a versão exata e o sistema operacional.

---

## 2. Reporte de Vulnerabilidade

Se você identificar uma potencial vulnerabilidade de segurança no Savor, **não abra uma issue pública**.

### Canal Privado de Comunicação
- Use o **Private vulnerability reporting** do GitHub. Na aba **Security** deste repositório, selecione **Report a vulnerability**.
- **Formato da Mensagem:** Envie uma descrição detalhada da falha, passos para reprodução com provas de conceito sintéticas (PoC) e o impacto potencial.

### Regra Estrita de Não Exposição de Segredos
> [!CAUTION]
> **NUNCA** inclua cookies reais, tokens de sessão, credenciais de proxy, headers `Authorization` ou dados privados de usuários em relatórios de segurança, fixtures ou arquivos de exemplo. Use dados estritamente sintéticos.

---

## 3. Prazos e Janela de Divulgação

- **Confirmação de Recebimento:** Até 48 horas úteis.
- **Triagem e Avaliação:** Até 7 dias úteis.
- **Correção e Release:** Correções de severidade alta/crítica são priorizadas em releases emergenciais (hotfix).
- **Divulgação Coordenada:** Solicitamos que o reportador mantenha sigilo até o lançamento do patch oficial e advisory de segurança.

---

## 4. Controles Técnicos de Segurança e Privacidade

### A. Proteção de Credenciais e Redação de Logs
- Todos os logs, traces (`tracing`) e ferramentas de diagnóstico (`savor doctor`) passam por um filtro central de **redação obrigatória**.
- Cookies de autenticação Netscape, tokens OAuth e credenciais de proxy são mascarados automaticamente (`[REDACTED]`).

### B. DRM e Proteção de Conteúdo (ADR-0009)
- O Savor detecta e classifica sinalizadores de DRM (`ContentProtection` em HLS/DASH).
- O motor **não contorna, não remove e não implementa quebra de DRM** ou extração indevida de chaves de criptografia.
- O download prossegue unicamente quando há representações ou variantes de mídia legitimamente acessíveis e desprotegidas ofertadas pela plataforma.

### C. Prevenção de SSRF (Server-Side Request Forgery)
- No modo daemon (`savor-daemon`), a API HTTP opera por padrão vinculada unicamente à interface de loopback local (`127.0.0.1` / `::1`).
- Requisições originadas de clientes remotos não autenticados são bloqueadas para faixas de IP privadas e reservadas (RFC 1918 / RFC 4193 / link-local).

### D. Isolamento e Sandboxing
- **Subprocessos:** Invocações ao `FFmpeg` / `ffprobe` usam passagem direta de vetores de argumentos sem interpolação de shell (`sh -c` ou `cmd.exe`), prevenindo command injection.
- **JavaScript Runtime:** Execuções de scripts de desofuscação ocorrem em sandbox isolado sem acesso a sistema de arquivos, rede, variáveis de ambiente ou chamadas de sistema.
- **Plugins WASM:** Modulos WebAssembly executam sob o `Wasmtime` com permissões de capabilities explicitamente concedidas via WIT.

---

## 5. Ausência de Telemetria

O Savor não coleta nem envia métricas de uso, URLs pesquisadas, histórico de downloads ou identificadores de máquina para servidores externos.
