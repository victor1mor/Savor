# Dailymotion

## Identidade

O extrator `dailymotion` identifica vídeos, lives e playlists públicas.
Contrato v1, mantido pela equipe do Savor para a versão 0.4.0.
O estado é `stable`. [Prova e limites](../provas/dailymotion.md).

## URLs Suportadas

| Entrada HTTPS | Exemplo sanitizado | Resultado |
| --- | --- | --- |
| Página de vídeo | `https://www.dailymotion.com/video/x123abc` | Vídeo gravado ou live no ar |
| Link curto | `https://dai.ly/x123abc` | Mesmo vídeo |
| Player incorporado | `https://www.dailymotion.com/embed/video/x123abc` | Mesmo vídeo |
| Playlist pública | `https://www.dailymotion.com/playlist/x123abc` | Lista ordenada |
| Canal, perfil ou pesquisa | `https://www.dailymotion.com/channel/exemplo` | Rota incompatível |

## Identidade e deduplicação

O ID do vídeo define a identidade para deduplicação. A `CanonicalUrl`
usa o endereço de vídeo em `www.dailymotion.com` sem dados de rastreamento.
A playlist recebe o prefixo `playlist_` no ID para evitar colisões com vídeos.

## Tipos de recurso

O extrator distingue `Video`, `LiveStream` e `Playlist`.
Cada vídeo da playlist conserva sua posição e seu próprio endereço canônico.

## Autenticação

Acesso público com `AnonymousAuth` e `Savor/1.0`, sem sessão de conta,
chave de aplicativo ou navegador.

## Fluxo de resolução

O extrator consulta os metadados públicos
do player e identifica as fontes em `qualities`. A seleção padrão procura
a melhor qualidade publicada com áudio e vídeo. O arquivo entregue não
deve ser uma imagem de capa, uma prévia ou uma página HTML.

O extrator pede até 100 vídeos por página enquanto a API indicar que há outra página.
Não há limite fixo de páginas. O total anunciado pode incluir vídeos ocultos.
O Savor interrompe a leitura se a página vier fora de ordem, repetir um ID
ou indicar mais resultados sem fornecer nenhum item.

A CLI baixa os vídeos identificados na melhor qualidade disponível por padrão.
Se a API omitir vídeos, o aviso mostra quantos ficaram sem ID.
Quando o ID é conhecido, a CLI informa o vídeo e a posição na lista retornada.
A falha de um item não interrompe os itens seguintes.

A CLI consulta os endereços de mídia conforme abre espaço na fila.
Se a conexão cair durante uma consulta, repete o pedido uma vez.
Para vídeo gravado, se o CDN recusar uma lista ou parte do HLS com HTTP 403,
404 ou 410, o Savor consulta novamente o player público uma vez.
Só repete a transferência para o mesmo vídeo, sem reduzir a qualidade.

Para lives, os metadados do player devem indicar transmissão ao vivo.
Quando há um estado público, ele precisa ser `on_air`.
O Savor verifica as listas HLS de vídeo e de áudio da variante escolhida.
As faixas separadas são gravadas em paralelo e unidas pelo FFmpeg sem recodificação.

## Formatos

O extrator compara as variantes de vídeo disponíveis, incluindo
as indicadas em manifestos HLS. Resolução e taxa de bits são usadas
quando a fonte as informa. Capítulos, legendas e capas ficam
fora do escopo. O Savor recusa mídia protegida por DRM.

## Erros conhecidos

| Condição | Código da CLI |
| --- | --- |
| Rota incompatível | 2 |
| Duração de gravação igual a zero | 2 |
| Vídeo privado ou login obrigatório | 4 |
| DRM | 5 |
| Vídeo removido, HTTP 404 ou 410 | 6 |
| Playlist vazia, paginação inválida ou live fora do ar | 6 |
| HTTP 429 | 6, com espera indicada por `Retry-After` quando válida |
| Falha do servidor HTTP 5xx | 6 |

Uma diferença no total gera um aviso e permite baixar os vídeos disponíveis.
Uma falha de rede ou de transferência não recuperada resulta em código 6.
Restrições de acesso, região ou idade encerram a tentativa daquele vídeo.

## Fixtures e testes

Os exemplos sanitizados em `fixtures/extractors/dailymotion/` preservam os
campos usados para identificar a mídia. Os testes sem rede verificam a
normalização, a identidade, a paginação, a ordem, a escolha de formato e as recusas.

## Critérios de aceite

Os testes marcados com `#[ignore]` cobrem vídeo, playlist e transmissão ao vivo.
A prova verifica resolução, áudio, integridade e limpeza da área temporária.
Para a live, comparam-se os pacotes de cada faixa no mesmo intervalo da transmissão.
