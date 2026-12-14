# ADR-0006: Autenticação anônima e Netscape

Status: Aceita
Data: 2026-07-21

## Contexto

Muitos serviços de streaming e provedores de conteúdo exigem autenticação baseada em sessão para liberar transmissões de alta qualidade ou conteúdos restritos a membros. No entanto, armazenar credenciais brutas (usuário e senha) no motor é um risco de segurança relevante.

## Opções

- **Gerenciamento de credenciais completas (login/senha)**: Requer armazenar segredos, resolver captchas e implementar fluxos complexos de login específicos de cada site.
- **Automação de navegador para login ativo**: Alto consumo de recursos e risco de vazamento de dados de sessão.
- **Execução anônima por padrão com importação opcional de cookies no formato Netscape**: Garantir que o comportamento padrão seja totalmente desprovido de estado privado, permitindo injeção explícita de sessão via arquivo `cookies.txt` no formato padrão Netscape.

## Decisão

Adotar o fluxo de **execução estritamente anônima por padrão**. Quando necessário acesso autenticado, o usuário poderá fornecer explicitamente um arquivo de cookies no formato **Netscape** (`cookies.txt`), que será lido e repassado ao `ExtractContext` sem persistência indesejada.

## Consequências positivas

- Zero risco de vazamento involuntário de credenciais ou senhas.
- Conformidade estrita com princípios de privacidade.
- Reuso de um formato universalmente suportado (`cookies.txt`) gerável por extensões de navegador padrão.

## Consequências negativas

- O usuário precisa exportar manualmente o arquivo de cookies do seu navegador para baixar vídeos restritos a contas autenticadas.

## Plano de migração

Implementação do parser e gerenciador de cookies Netscape planejada para a Fase 3 (S0019/S0020).
