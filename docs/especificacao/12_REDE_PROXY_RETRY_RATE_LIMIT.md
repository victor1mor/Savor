# Rede, Proxy, Retry e Rate Limit

## Cliente

Pool HTTP reutilizado por perfil de rede. DNS, TLS, redirect, proxy e timeout são políticas explícitas.

## Proxies

- HTTP CONNECT/HTTPS.
- SOCKS5 quando o adapter escolhido oferecer suporte testado.
- proxy global, por host e por job.
- credenciais redigidas.

## Retry

Backoff exponencial com jitter e teto. Respeitar `Retry-After`. Não repetir automaticamente operações não idempotentes sem autorização do extractor.

### Exemplos transitórios

408, 425, 429, 500, 502, 503, 504, reset, timeout e leitura incompleta.

### Permanentes por padrão

400, 401, 403, 404, 410 e parsing incompatível; o extractor pode classificar com contexto.

### Como está no código (desde 03/12/2026, S0246b)

Vale para os três baixadores (`HLS`, `DASH` e download direto), em `crates/savor-download/src/retry.rs`:

- **Status repetidos:** `408`, `425`, `429`, `500`, `502`, `503`, `504`.
- **Erro de rede repetido:** só os transitórios do `savor-net`: `HTTP_TRANSPORT` (conexão recusada ou caída, tempo esgotado, corpo interrompido) e `DNS_TIMEOUT`. Não são repetidos: redirecionamento inseguro ou em excesso, corpo acima do limite, DNS sem endereço, URL inválida e bloqueio SSRF.
- **Erro de montagem do pedido não é erro de rede:** quando o `reqwest` recusa montar o pedido (cabeçalho com caractere proibido, endereço que não vira URI, cliente que não monta), o `savor-net` devolve `HTTP_REQUEST_INVALID`, da categoria de entrada (código de saída de uso inválido), e ninguém repete. Antes da S0246b, parte 3, ele saía como `HTTP_TRANSPORT` (texto `builder error`) e era repetido até o limite.
- **Leitura incompleta:** no download direto, queda no meio do corpo ou corpo mais curto que o anunciado viram nova tentativa que pede só o resto com `Range`.
- **Quantas vezes:** `download.retries` da configuração (padrão `8`, ou seja, até 9 tentativas; `0` desliga). Variável `SAVOR_DOWNLOAD_RETRIES`.
- **Espera:** 0,5 s, dobrando a cada repetição, teto de 30 s, variação de ±25% (pior caso com o padrão: cerca de 92 s por pedido).
- **`Retry-After`:** respeitado (em segundos ou data HTTP) quando maior que a espera própria; acima de 60 s, desiste na hora com erro claro em vez de esperar.
- **Erro final:** diz quantas tentativas foram feitas (`depois de N tentativas`).
- **Simultaneidade de pedaços:** `download.fragment_concurrency` (padrão `4`, variável `SAVOR_DOWNLOAD_FRAGMENT_CONCURRENCY`) vale para HLS e DASH. Enquanto espera para repetir, o pedaço segura a vaga: repetir não abre mais conexões.

## Rate limit

Token bucket global e por host. Limite de bytes/s separado de limite de requests/s. Políticas específicas de site não podem ultrapassar o teto do usuário.

## Impersonação

Não faz parte do núcleo inicial. Headers configuráveis e coerentes são permitidos; falsificação avançada de fingerprint exige ADR e adapter isolado.
