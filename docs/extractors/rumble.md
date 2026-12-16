# Rumble

## Identidade

O extrator `rumble` é o item 12 do [roadmap](../especificacao/30_ROADMAP_100_SITES.md).
Equipe do Savor, contrato v1, estado **`stable`** para vídeos, Shorts e lives. Em 16/12/2026, o
[extrator](../../crates/savor-extractors/src/rumble.rs) está ligado ao registro
local, ao worker e à CLI para players públicos. A [prova com mídia real](../provas/rumble.md)
cobre três MP4 completos e três capturas de live. A retomada pública após a
correção preservou os 4 s iniciais que já tinham saído da janela. Os oito
segmentos em 1080p com áudio coincidiram com a referência independente.
A versão 0.7.0 não oferece download de playlists. Use os links dos vídeos individuais.

## URLs suportadas

Rotas no domínio exato `rumble.com`, por HTTPS. Exemplos fictícios.

| Entrada | Caminho | Resultado esperado |
| --- | --- | --- |
| Incorporação | `/embed/vabc1/` | Consultar o vídeo ou a live do player `vabc1` |
| Página | `/v123abc-exemplo.html` | Consultar o oEmbed e conferir o player antes da mídia |
| Short | `/shorts/v123abc` | Mesma conferência da página comum |
| Playlist | `/playlists/Abc1_xy-Z89` | Recusada antes da rede. Listagem pendente |
| Canal, perfil, busca ou catálogo | `/c/exemplo`, `/user/exemplo`, `/search`, `/live` | Rota incompatível |

O ID começa com `v` e continua com letras minúsculas e dígitos. A página exige
o título no caminho, com letras minúsculas, dígitos e hífens, seguido de `.html`.
O extrator remove os parâmetros e ignora o fragmento.
Não aceita `www`, prefixo de incorporação,
porta alternativa, credenciais, segmentos extras ou separadores codificados.
O worker recusa as demais rotas do Rumble antes dos extratores genéricos
de arquivos, HLS e DASH, inclusive URLs diretas da CDN.

## Tipos de recurso

`Video` para gravação ou reprise disponível e `LiveStream` para transmissão em curso.
`Playlist` continua pendente. A [ajuda do Rumble sobre lives](https://rumble.support/help/how-to-setup-a-livestream)
prevê que a reprise possa ficar oculta.

## Autenticação

O worker fornece um repositório de cookies vazio e usa apenas `Savor/1.0`.
Sem conta, chave, navegador ou execução de scripts. Interromper diante de
verificação de acesso ou proteção.

## Fluxo de resolução

1. O HTML do vídeo indicado na
   [ajuda sobre incorporação](https://rumble.support/en/help/rumble-basics-how-to-embed-your-video)
   recebeu HTTP 403 com desafio do Cloudflare. O Rumble oferece uma consulta
   separada no [registro oEmbed](https://oembed.com/providers.json). Para páginas
   e [Shorts](https://rumble.support/help/upload-shorts), enviar a URL original
   sem parâmetros em `url` para `/api/Media/oembed.json`. Aceitar apenas a
   resposta de vídeo 1.0 do provedor `Rumble.com`, com endereço oficial e um
   único iframe de `/embed/<id>/` no domínio exato. Nunca executar o HTML.
   Não buscar a página comum em caso de erro.
2. Com o ID público do player, consultar `/embedJS/u3/?request=video&ver=2&v=<id>`
   via `ExtractContext.http`. O [código público de referência](https://github.com/yt-dlp/yt-dlp/blob/master/yt_dlp/extractor/rumble.py)
   orientou a pesquisa. O player `/embed/v5pv5f/` e o JSON responderam HTTP 200.
   O extrator valida título, `vid` numérico, `live` e fontes em `ua`. Só admite
   destinos HTTPS em `rumble.com` ou subdomínios de `rumble.cloud`. Recusa mudança
   da URL final e parâmetros nos endereços de mídia.
   Na resolução por oEmbed, o título deve coincidir com o JSON do player.
   Para vídeos gravados, exigir também a mesma duração. Nas amostras,
   `vid` corresponde ao ID do iframe sem o `v`, lido
   em base 36. O campo `a.pause_ads_params.url` reproduz o link solicitado.
   Esse campo é usado apenas para comparação e não é seguido. A ausência ou
   divergência impede a transferência. A estrutura interna do player pode mudar.
3. Para gravar ao vivo, exigir `live=2` e a lista HLS de `ua.hls` com
   `meta.live=true`. O núcleo exige uma janela com segmentos e sem `#EXT-X-ENDLIST`.
   A CLI atualizou o manifesto e gravou 124 s, superando a janela de 118 s em 6 s.
   Na prova de retomada após a correção, a CLI gravou 16,033667 s sem perda
   nem duplicação. O último segmento do parcial ainda constava na janela.
   Com `live=0`, exigir mídia gravada. A amostra `v1amumr` trouxe
   `livestream_has_dvr=true` e MP4 até 1080p. Só os metadados foram consultados.
   Tratar estado intermediário ou desconhecido como indisponível.
4. Para playlists, a etapa futura é montar `children` a partir da listagem pública. Preservar
   posições em `CollectionInfo` e resolver a mídia de cada item ao entrar na fila.

### Playlists em 16/12/2026

A [documentação oficial das playlists](https://rumble.support/en/help/how-to-use-rumbles-my-library-and-playlists)
distingue a biblioteca pessoal, que exige login, das listas públicas e não
listadas, que admitem acesso pelo link. A página de uma lista privada deve
informar essa restrição. O autor pode reordenar vídeos manualmente. A ordem de
atualização das listas de um canal não determina a ordem dos itens de cada lista.
O guia não fornece uma interface de paginação anônima. A
[API de lives](https://rumble.support/help/how-to-use-rumble-s-live-stream-api)
oferece eventos da transmissão e depende de uma chave do criador. Não foi usada.

| Fonte | Evidência | Limite |
| --- | --- | --- |
| Página da [lista curta](https://rumble.com/playlists/UCISCKJrpUI) | HTTP 403, HTML e `cf-mitigated: challenge` | Sem listagem direta |
| Listagem indexada da mesma página | Seis posições numeradas com durações de 116, 154, 96, 170, 68 e 246 segundos, nessa ordem | Retrato do índice público. Pode estar desatualizado |
| [Player individual](https://rumble.com/embed/v44pmb5/) | Página incorporada e JSON com HTTP 200. Título e duração de 116 s coincidem com a posição 1 | Sem ID da coleção, itens ou cursor nos campos consultados. A coincidência não comprova o vínculo |
| [Lista longa da PragerU](https://rumble.com/playlists/EfdteRooZzU) | O índice atribuiu 253 vídeos à série da [instituição presente no Rumble](https://www.prageru.com/follow-us-on-social-media) | HTTP 403 com o mesmo desafio. Sem contagem independente |

A página comum do vídeo e as duas listas acima devolveram HTML com HTTP 403
e [o cabeçalho de desafio do Cloudflare](https://developers.cloudflare.com/cloudflare-challenges/challenge-types/challenge-pages/detect-response/).
O cabeçalho identifica a verificação de acesso, sem explicar o que a provocou.
Em 16/12/2026, uma [nova verificação das duas playlists](../provas/rumble.md)
confirmou HTTP 403 com `cf-mitigated: challenge` em um único GET anônimo por
URL original. A leitura parou nos cabeçalhos. O índice exibia aviso de
restrição em uma terceira lista. Não se pode deduzir privacidade de um 403.

O [cadastro público oEmbed](https://oembed.com/providers.json) inclui o domínio
do Rumble e a rota de Shorts. Para cada uma das duas listas originais, a
consulta a `/api/Media/oembed.json` devolveu HTTP 404 com 29 bytes de HTML,
sem desafio, lista ou cursor. O resultado se refere à incorporação dessas URLs.
Não determina se a coleção foi removida ou se é privada.

Ficaram sem prova a lista completa, a continuação até o fim, a ordem e os
itens indisponíveis. A paginação de canais não serve como evidência para playlists.

Uma perda real de qualidade entre a playlist e o link individual continua
sem medição. O acesso por player não comprova a resolução da lista.

## Formatos

Em gravações, comparar MP4 e WebM por área e taxa em kbit/s. Somente o melhor
candidato é sondado. O núcleo aceita MP4 quando encontra `vide` e `soun` nas
faixas do `moov`. Lê até 4.096 bytes iniciais e, se necessário, uma segunda
faixa de até 2 MiB. Recusa WebM vencedor, tamanho divergente ou áudio ausente,
sem escolher uma qualidade inferior.

Na live, o seletor HLS usa a resolução e o `BANDWIDTH` do manifesto. O extrator
retorna a variante escolhida após consultar a janela e ler 1.880 bytes de um
segmento. A tabela de programas MPEG-TS precisa declarar H.264 e AAC juntos.
Uma tabela dividida entre pacotes, áudio separado e fMP4 ficam fora do núcleo.
Esse teste identifica as faixas declaradas. A prova de pacotes usa o ffprobe.
O campo `fps` do player informa 29,97 quadros/s para o vídeo de 2160p e
30 quadros/s para a live. O trecho da live mediu 24 quadros/s. O extrator
agora conserva `fps` positivo e finito somente no vídeo gravado.

| Amostra pública | Oferta observada | Verificação parcial com ffprobe |
| --- | --- | --- |
| Vídeo `v5pv5f` | MP4 em 360p, 480p e 720p. WebM em 480p | MP4 de 1280 × 720, H.264, AAC estéreo a 48 kHz |
| Vídeo `v44pmb5` | MP4 em 360p, 480p, 720p, 1080p, 1440p e 2160p | MP4 de 3840 × 2160, H.264, AAC estéreo a 48 kHz |
| Live `v1essrt` | HLS em 360p, 720p e duas variantes de 1080p | 1920 × 1080, H.264, AAC estéreo a 44,1 kHz |

No MP4 de 720p, dois pedidos HTTP 206 leram 131.072 bytes iniciais e 249.034 finais
de 57.283.801. O bloco `moov` declarou 234,067 s de vídeo e 234,069 s de áudio.
Não houve decodificação integral.

Depois de tempos de conexão excedidos, os dois players voltaram a responder.
No MP4 de **3840 × 2160**, o player informou 121.190.942 bytes e
`meta.bitrate=8356`. Duas leituras HTTP 206 com `Content-Range` conferido
confirmaram o cabeçalho de 4.096 bytes e o `moov` de 128.220 bytes a partir
da posição 32. As faixas declararam 116,0159 s de vídeo e 115,947 s de áudio.
Em outra leitura dos primeiros 262.144 bytes, o ffprobe contou 11 pacotes de
vídeo e 15 de áudio. O FFmpeg decodificou um quadro de áudio em 4.096 bytes PCM.
Ambos terminaram com código 0, lendo apenas os trechos em memória.

Na live, as taxas HLS foram 1.460.800, 3.581.600, 6.881.600 e **9.011.200 bits/s**.
As duas maiores eram de 1080p. A janela de 59 segmentos de dois segundos
totalizou 118 s. Avançou três posições em seis segundos de espera e preservou
56 segmentos na mesma ordem. O manifesto omitia os codecs.
O mapa de programas começou no byte 376 da amostra de 1.880 bytes e identificou
H.264 e AAC. Os intervalos `0-1879` e `1034000-1226511` do mesmo segmento
permitiram ao ffprobe contar dois pacotes de vídeo e um de áudio, com saída 0.
Na coleta anterior foram sete e onze, respectivamente. A captura pela CLI
durou 18,039667 s, com 432 pacotes de vídeo e 776 de áudio.

## Identidade e deduplicação

Identidade `rumble:rumble:<id-do-player>` para página, Short e incorporação.
Normalizar para `https://rumble.com/embed/<id>/`, sem rastreamento.
Em `refresh_media_url`, repetir a consulta pública e exigir a mesma identidade,
`vid`, formato, resolução e taxa. A coleção futura usará `playlist_<id>`.

## Erros conhecidos

Mapeamento de resolução conforme `exit_code_for_error` da CLI atual.

| Condição | Categoria | Saída |
| --- | --- | ---: |
| Rota incompatível ou duração inválida | `Unsupported` ou `Input` | 2 |
| HTTP 401 ou exigência explícita de login | `Auth` | 4 |
| DRM identificado | `Drm` | 5 |
| Verificação de acesso confirmada por `cf-mitigated: challenge` | `Extract` | 5 |
| HTTP 403 sem motivo confirmado, restrição regional ou etária | `Extract` | 6 |
| Divergência de identidade entre oEmbed e player | `Extract` | 6 |
| HTTP 404 ou 410, JSON inválido ou live fora do ar | `Extract` | 6 |
| Formato sem áudio utilizável | `Format` | 6 |
| HTTP 429 | `RateLimit` | 6 |
| Conexão expirada ou falha HTTP 5xx | `Network` | 6 |

Um 403 isolado não comprova login, remoção ou bloqueio regional.
O cabeçalho `cf-mitigated: challenge` encerra o pedido com
`RUMBLE_ACCESS_CHALLENGE`, sem repetição. Em 429, respeitar `Retry-After` válido.

Nos testes locais da CLI, um segmento com 404 ou 410 interrompeu a transferência.
Um 404 ou 410 na atualização do manifesto após um segmento baixado conservou
o trecho disponível com saída 0. Para uma live simples em `.ts` com mudança de
período, o baixador usa FFmpeg sem recodificar e confere as faixas e a duração
com ffprobe. A [prova local](../provas/rumble.md) cobre um reinício de relógios
após a atualização do manifesto. A live pública observada não teve essa mudança.

## Fixtures e testes

As [amostras sanitizadas](../../fixtures/extractors/rumble/) reproduzem
os campos medidos nos JSON e no manifesto público de 16/12/2026.
IDs, títulos e endereços são fictícios.
As amostras não contêm mídia, dados de conta ou endereços de entrega reais.

| Arquivo | Resultado esperado na seleção sem rede |
| --- | --- |
| `public.json` | Entre quatro fontes MP4 e WebM, escolher o MP4 de 1280 × 720 |
| `2160p.json` | Entre seis MP4, escolher 3840 × 2160 e verificar as duas faixas no `moov` de 128.220 bytes |
| `live.json` | Encontrar a lista principal por `meta.live=true`, mesmo com duração positiva e DVR desativado |
| `master.m3u8` | Preservar as duas variantes de 1080p. Escolher a de 9.011.200 bits/s pelo manifesto |

O JSON da live usava `1081` e `1080` como nomes das duas entradas de 1080p.
As taxas `8192` e `6256`, multiplicadas por mil, reproduzem `AVERAGE-BANDWIDTH`.
A seleção compara `BANDWIDTH`. As URLs das variantes do manifesto pertenciam
a um subdomínio de `rumble.cloud` e diferiam das URLs do player. As 768 permutações
das ofertas de 4, 6 e 4 variantes mantiveram a seleção por área e taxa.
Foram conferidos campos, tamanhos, correspondência entre JSON e manifesto
e URLs fictícias. Cinco endereços fora do padrão foram rejeitados em memória.

Uma simulação local em Python, sem rede, verificou 6 rotas positivas e 22
negativas, 5 amostras JSON, 6 seleções de formato, 6 estados de live, 5 casos
de paginação, 3 de renovação e 13 cenários de erro. O mapeamento de 11 categorias
foi conferido no código da CLI. Esses testes exercitaram a proposta em memória.
Os [testes locais](../../crates/savor-testkit/tests/rumble_extractor_test.rs)
usam o cliente HTTP simulado do SDK, caixas MP4 sintéticas e tabelas MPEG-TS
de fluxos gerados localmente com FFmpeg. Exercitam `ResolvedResource` e a seleção
do plano `BestQuality`. Os [testes da CLI](../../crates/savor-cli/tests/rumble_cli.rs)
verificam o registro, as recusas e a proteção da saída. Dois canários
`#[ignore]` cobrem a mídia real. Consulte a [prova e os comandos](../provas/rumble.md).

```powershell
$env:CARGO_PROFILE_DEV_DEBUG = "0"
cargo test --offline --locked -p savor-testkit --test rumble_extractor_test
cargo test --offline --locked -p savor-cli --test rumble_cli
```

### Como validar a playlist na próxima etapa

1. Se o acesso público mudar, consultar a lista curta uma vez com `Savor/1.0`.
   Conferir status, tipo de resposta e presença de itens da coleção. Parar no
   desafio, na recusa ou no limite de pedidos. Não usar o índice como fonte de download.
2. Comparar total, ordem e IDs do momento com os links individuais da própria lista.
   Para a lista longa, seguir a continuação publicada até o fim, sem teto de
   páginas, e guardar a posição em `PageCursor`.
   Registrar quantos itens cada página acrescentou. Recusar cursor repetido
   e continuação sem progresso. Não inferir parâmetros de página pelo total.
3. Repetir sem rede com seis posições e a segunda indisponível. Esperar as
   posições 1, 3, 4, 5 e 6. Se o site só anunciar seis e entregar cinco sem
   indicar a lacuna, avisar que falta um item sem atribuir posição.
   Ambos os casos e 253 itens em sete páginas **simuladas** passaram em memória.
4. Para cada ID confirmado, comparar as variantes da lista e do link individual
   no mesmo intervalo. Conferir resolução, taxa, áudio e integridade da melhor
   fonte. Na simulação de `v44pmb5`, escolher o primeiro MP4 deu 360p e limitar
   a 1080p excluiu 1440p e 2160p. Se a melhor variante falhar, registrar o erro
   do item e prosseguir sem baixar uma qualidade menor silenciosamente.

## Critérios de aceite por modalidade

- Resolver página e incorporação para a mesma identidade. Comparar o vídeo
  completo com a melhor fonte pública, verificar hash, áudio e decodificação.
- Gravar a melhor live além da janela inicial. Medir duração e comparar
  pacotes de áudio e vídeo com o mesmo intervalo da origem.
- Fora da versão 0.7.0, para aceitar playlists, percorrer uma lista pública com várias páginas. Conferir ordem, total,
  omissões e melhor qualidade com áudio por item.
- Confirmar recusas e renovação sem perda de qualidade ou arquivo parcial,
  seguindo a [prova do Dailymotion](../provas/dailymotion.md).
