# Template de Especificação de Extractor

Copiar este arquivo para `docs/extractors/<id>.md` antes de programar.

## Identidade

- ID:
- Plataforma:
- Domínios:
- Responsável:
- Versão do contrato:
- Estado: planned/experimental/stable/degraded/broken.

## URLs suportadas

Tabela com tipo, regex/normalização, exemplo sanitizado e resultado esperado.

## Tipos de recurso

Vídeo, imagem, galeria, playlist, perfil, canal, story, live, áudio e embed.

## Autenticação

Anônimo ou Netscape; cookies obrigatórios/opcionais; domínios de envio; comportamento expirado.

## Fluxo de resolução

Endpoints/páginas, paginação, dados extraídos, chamadas JavaScript e limites.

## Formatos

Campos, preferências, qualidade, legendas, thumbnails, capítulos, live e DRM.

## Identidade e deduplicação

Content ID, canonical URL, archive key e variações.

## Erros conhecidos

Região, rate limit, indisponível, privado, removido, age gate e mudanças frequentes.

## Fixtures e testes

- positive/negative URL match.
- parsing offline.
- golden result.
- cookies ausentes.
- paginação.
- formato/DRM.
- refresh URL.
- canary online.

## Critérios de aceite

Lista objetiva; não usar “funciona” sem evidência.
