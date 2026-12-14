# Autenticação: Anônimo e Cookies Netscape

## Modos

### AnonymousAuth

Nenhum cookie carregado. Headers mínimos e política de privacidade padrão.

### NetscapeCookieAuth

Arquivo de texto no formato Netscape/Mozilla. O usuário fornece explicitamente o path ou um perfil local que referencia uma cópia protegida.

## Parser

- aceitar comentários e linha `#HttpOnly_`.
- validar domínio, include-subdomains, path, secure, expires, name e value.
- rejeitar linhas malformadas com número da linha.
- não normalizar valores de cookies destrutivamente.
- cookies expirados são ignorados e relatados em resumo, nunca em valor.

## Perfis

```toml
[auth.personal]
type = "netscape"
file = "~/.config/savor/auth/personal.cookies.txt"
```

O arquivo de configuração contém referência, não conteúdo. Permissões restritivas são verificadas quando o SO permitir.

## Redação

Headers `Cookie`, `Set-Cookie`, query tokens e valores sensíveis são removidos de logs e diagnósticos.

## CLI

```text
savor auth validate cookies.txt
savor auth import personal cookies.txt
savor auth list
savor auth test personal --url <URL>
savor auth remove personal
```

Importação copia; não modifica o arquivo original.
