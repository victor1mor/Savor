# Bilibili no Savor

A versão 0.8.0 aceita um único link de coleção pública em
`space.bilibili.com`. Use `/<espaço>/lists/<id>?type=season` ou
`/<espaço>/channel/collectiondetail?sid=<id>`. Um link de vídeo
abre somente a publicação escolhida. Séries ficam fora do escopo.

## MP4 progressivo em duas coleções

Em 16/12/2026, uma verificação independente leu as duas
[coleções de referência](#download-público-de-uma-coleção) a partir
de `view.ugc_season.sections[].episodes[]`. Cada publicação confirmou
os mesmos três vídeos na mesma ordem dentro de sua coleção.

Para cada vídeo, os pedidos a `/x/player/playurl` com
`qn=127&fnval=1&fourk=1` e `qn=64&fnval=1` indicaram o mesmo caminho
de mídia, tamanho e duração. A resposta ofereceu as qualidades 64 e 16.
O arquivo entregue por `durl` tinha qualidade 64 e formato `mp4720`.
Nas mesmas publicações, o melhor vídeo DASH chegou a 852 × 480.

A leitura anônima usou `Savor/1.0`, a origem HTTPS canônica da página
como referência e intervalos de até 5 MiB. Foram 14 respostas HTTP 206
com `Content-Range` conferido, totalizando **59.684.004 bytes**.
O ffprobe confirmou H.264 a **1280 × 720** e AAC estéreo a 48 kHz
nos seis arquivos. A sequência de hashes dos pacotes de áudio coincidiu
em cada vídeo com a melhor faixa DASH. O FFmpeg decodificou os seis
MP4 inteiros em memória, sem erros. Foram 43.035 pacotes de áudio e vídeo.

| Coleção | Posição | Duração em s | Bytes do CDN | SHA-256 do MP4 |
| --- | ---: | ---: | ---: | --- |
| 1 | 1 | 75,199667 | 3.256.567 | `fd0186912bcb651d6291bab24de04bea736b458a382b19a4f303722fc96405d6` |
| 1 | 2 | 69,546333 | 3.031.416 | `b9f7753aad9521f60c044a58755fb679b6cd77392e097fd2544b643e9a210739` |
| 1 | 3 | 71,786333 | 3.273.109 | `4a6924e43cd09a868fb7056006579e0f2bf88c7e941c5c0ebb767ffe5625c3a3` |
| 2 | 1 | 139,520000 | 13.700.392 | `3249093ae0143f32c67ab7e6c48e8ba845d9e1edfe1201dd41b1ee140d5e6ac7` |
| 2 | 2 | 93,717000 | 11.694.607 | `73a149fa7a4870117fe72ae74db71b4045d1a07b5a0b09eed91cba6fab653041` |
| 2 | 3 | 152,576000 | 24.727.913 | `bf0b866f8ab0e98462d6c447291b44bcd7e7c49f644ac938b6b76961c852797f` |

A tabela mede os arquivos da origem. A enumeração por publicação serve
de referência independente para conferir a ordem do link de coleção.

### Download completo com um link por coleção

Em 16/12/2026, no Windows, `inspect --json` encontrou três entradas
em cada link. Para a primeira coleção usei a rota `lists`. Para a segunda,
`channel/collectiondetail`. Cada chamada recebeu apenas a URL da coleção.

```powershell
savor-cli download $env:BILIBILI_PUBLIC_COLLECTION -o saida --format best --concurrency 1 --json
```

A CLI terminou com código 0 nas duas execuções. Os seis trabalhos concluíram
na ordem da coleção, sem itens indisponíveis. Os seis MP4 tiveram exatamente
os hashes da tabela acima. O ffprobe confirmou H.264 a 1280 × 720 e AAC
estéreo em cada arquivo. As duas pastas de saída ficaram sem `.savor-staging`.
O banco de cada teste ficou sem endereços de mídia ou do espaço do autor.
A prova real cobre duas coleções curtas. A paginação longa foi testada
com respostas locais.

## Qualidade de cada parte

Na validação da 0.8.0 em 16/12/2026, a CLI comparou as faixas disponíveis
de cada parte. O [controle com duas partes](#lista-com-nove-posições-anunciadas)
recebeu respostas diferentes mesmo usando o mesmo pedido de qualidade.

| Parte | MP4 progressivo | Melhor vídeo DASH | Seleção com áudio |
| --- | --- | --- | --- |
| 1 | 1280 × 720 | 852 × 480 | MP4 com AVC e AAC |
| 2 | 640 × 360 | 852 × 480 | Vídeo e áudio DASH separados |

O ffprobe leu o início dos dois MP4. Na segunda parte, tanto `qn=127`
quanto `qn=64` retornaram somente a qualidade 16 no progressivo.
O teste ao vivo inicialmente exigia MP4 em 720p nas duas partes e falhou.
Depois de conferir as ofertas, o teste passou a verificar a resolução e
a combinação de faixas de cada parte. A comparação foi de formatos,
sem download completo das duas partes desse controle.

Os sete testes de rede passaram, incluindo os de coleção, vídeo, partes,
favoritos, CDN e live. A lista com itens indisponíveis produziu 38 planos.
O teste de renovação sem rede também confirma a origem canônica necessária
para obter a mídia.

### Medição pela CLI e comparação com a origem

A versão final repetiu as duas coleções e baixou uma lista pública de
três vídeos verticais com uma única URL. Os nove arquivos saíram na ordem
esperada e totalizaram 76.098.548 bytes. Todos os SHA-256 coincidiram
com os obtidos diretamente no CDN. O FFmpeg decodificou os nove MP4 até
o fim. O ffprobe confirmou AVC e AAC estéreo em cada um. A CLI terminou
com código 0 em cada execução e removeu a área de transferência.

| Favorito | Resolução | Bytes | SHA-256 do MP4 e do arquivo de referência |
| ---: | --- | ---: | --- |
| 1 | 720 × 1280 | 3.727.724 | `5ba7ccfa010a00944c07b9d2b00b59fb32d008414ee1024906d1ea5486a64de9` |
| 2 | 720 × 1280 | 3.809.529 | `9541bc175d458578d5c8eb6b70d86ce53ddaa289a00dd361a0d288e2cf984783` |
| 3 | 720 × 1280 | 8.877.291 | `8f1a46de161b967eb23c822ba762a9bdca5ddf7bbdd652ddb674a4b7c7f3a6ee` |

### Por que a CLI verifica as dimensões

A API devolveu o código 64 tanto para vídeos de 1280 × 720 quanto para
os verticais. No vídeo panorâmico da [coleção de exemplo](../extractors/bilibili.md#playlists),
a CLI mediu 1280 × 640 no índice MP4. Nesse caso, apenas a seleção foi
verificada, sem baixar o arquivo inteiro.

No [controle de continuidade](#dez-entradas-conferidas-pela-cli), o
DASH anunciou o código 16 e a melhor faixa de vídeo tinha 349.595 bit/s.
O pedido independente de MP4 entregou o código 64 no formato `hdmp4`.
Os dois tinham 600 × 338. O ffprobe mediu 1.113.729 bit/s de vídeo e
108.878 bit/s de áudio AAC no MP4. A CLI selecionou esse MP4 e o arquivo
de 2.651.062 bytes coincidiu com a leitura direta do CDN.

SHA-256 do arquivo completo

```text
558d573e6c035bb70fd6c9a7f9cd87ccd612675f8a4f5eed0aa72f4d117e596d
```

O teste local de um progressivo de 1080 × 1920 usa uma amostra sintética. A verificação ao vivo não demonstra
disponibilidade pública de vídeo em 1080p ou superior.

## Histórico dos testes DASH

Nos primeiros testes de 16/12/2026, a CLI no Windows concluiu 16 vídeos ou partes das amostras
em que houve recusas de mídia. A [lista de favoritos](#favoritos-após-a-correção)
entrou por uma única URL. Os vídeos de duas coleções foram fornecidos
em ordem após consulta da API. A CLI expandiu as duas publicações com
várias partes. O ffprobe confirmou os 62.602 pacotes de vídeo e áudio
por SHA-256 e o FFmpeg decodificou os 16 MP4 até o fim.
A [ficha do extrator](../extractors/bilibili.md) detalha os limites de acesso.

## Vídeo público

```powershell
savor-cli download https://www.bilibili.com/video/BV1jc5x6zEuB/ -o saida --format best
```

O [vídeo de referência](https://www.bilibili.com/video/BV1jc5x6zEuB/) ofereceu
seis faixas de vídeo DASH e três de áudio. A resposta indicava `quality=64`.
Só as qualidades 32 e 16 tinham faixas de vídeo DASH. Entre as três
representações de 852 × 480, o seletor escolheu a de maior taxa anunciada.
O JSON de `inspect` marcou `quality_below_reported=true`.

| Faixa escolhida | Taxa anunciada | Duração pelo ffprobe | Pacotes |
| --- | ---: | ---: | ---: |
| Vídeo HEVC, 852 × 480 | 93.787 bit/s | 63,233 s | 1.897 |
| Áudio AAC, estéreo, 44,1 kHz | 148.073 bit/s | 63,251156 s | 2.724 |

Duas execuções terminaram com código 0. O MP4 de 1.954.683 bytes teve
o mesmo SHA-256 nas duas e o FFmpeg decodificou o arquivo até o fim.

```text
80a8c4e6c81843b3ad3ccbf321514c56e219c3db68b9b6b5951c776b154d3504
```

Os pedidos sem intervalo receberam HTTP 403 em Python e na primeira versão
do teste Rust direto `bilibili_cdn_original` (saída 101). O [motor HTTP](../../crates/savor-download/src/http.rs)
já inclui a leitura em blocos de 5 MiB. Usando `Range: bytes=0-5242879`
em consulta independente, o CDN devolveu HTTP 206 para as duas faixas DASH.
O teste Rust ajustado ao mesmo intervalo passou com saída 0. Ele confere
em `Content-Range` que a resposta inclui o último byte de cada faixa.

O verificador escolheu vídeo por área e taxa e áudio pela maior taxa.
Para cada faixa, o ffprobe calculou o SHA-256 dos dados de cada pacote.
Os hashes coincidiram pacote por pacote, em ordem. A última coluna é o
SHA-256 da concatenação binária dos hashes da faixa.

| Faixa | Bytes do CDN | Pacotes iguais | SHA-256 da sequência |
| --- | ---: | ---: | --- |
| Vídeo | 742.589 | 1.897 de 1.897 | `28c94fd0051471618a6bc6598b1b66cd99c3a1a73bd818667f3915742e546073` |
| Áudio | 1.170.924 | 2.724 de 2.724 | `a4da87ab9c4d0484999f3ff44250ede5f199070f2eeae2cdc86d23bfa13caf3c` |

Essa primeira prova mediu o DASH anônimo. Mesmo com o intervalo de 5 MiB,
o MP4 progressivo de qualidade 64 recebeu HTTP 403 nas duas amostras públicas.
Não foi possível confirmar sua resolução ou áudio. Não houve alteração no
motor HTTP nem envio de credenciais.

## Transmissão ao vivo

```powershell
savor-cli download https://live.bilibili.com/6 -o saida --format best --live-duration 12
```

A [sala pública](https://live.bilibili.com/6) respondeu com `current_qn=250`
para as sete combinações de protocolo, formato e codec. Foram solicitados
10000 e, em consulta separada, 400. O resultado acessível nas duas consultas
foi o mesmo código. O núcleo escolheu HLS MPEG-TS com AVC.

### Antes do ajuste

O verificador independente em Python consultou os dados públicos da sala,
selecionou a maior qualidade atual e leu os segmentos em memória enquanto
a CLI gravava. Nas duas primeiras tentativas, os bytes não coincidiram.
Consultas simultâneas à mesma sala e qualidade forneceram duas linhas de
tempo diferentes. Na terceira tentativa, o verificador acompanhou ambas
separadamente. Uma delas continha os cinco segmentos completos da CLI,
consecutivos e na mesma ordem, sem combinar dados de origens diferentes.

| Posição | Bytes | SHA-256 do segmento correspondente |
| ---: | ---: | --- |
| 1 | 282.188 | `4c70d369a8d74b9f2dcf43609213d1c591f4f3999d299b4b3cc74fa5a30c42ac` |
| 2 | 298.356 | `13d701f7c80c04a9df649760946a3ec41cb77aa833cf8624b8d8a6b45a42e768` |
| 3 | 278.616 | `9471ffc4fe40d50217b8bf56ff7aa905c77f28201eb2c38f7f42e30b4db748ec` |
| 4 | 274.856 | `4b7516f242fb1530cc583ae379c96fe7c7e0ee3b4a420f3b44cc506ccfd5b154` |
| 5 | 301.176 | `5cc9882ca15a861c15494ed885cba3b1fde14ac70b92fc0c015f58438be97cf5` |

A concatenação independente e o arquivo TS da CLI foram idênticos,
com 1.435.192 bytes e o mesmo SHA-256.

```text
e82754c77960209bc9efa372e7f3e8f2260499663219b183e64b612819deb76d
```

**Duração solicitada de 12 s.** A janela inicial observada cobria 8,941 s.
Os cinco segmentos somavam 14,895 s pelos campos `EXTINF`. O motor somava
segmentos inteiros até atingir o limite. Quatro segmentos ficaram abaixo
do pedido. A medição dos horários dos pacotes pelo ffprobe encontrou
15,0003 s de H.264 a 1280 × 720 (450 pacotes) e 14,9967 s de AAC estéreo
a 48 kHz (703 pacotes). A CLI e a decodificação completa saíram com código 0.
O tempo gravado pode ultrapassar o pedido. Nas duas tentativas sem igualdade
de bytes, o vídeo mediu 18,0003 e 15,0003 s, respectivamente.

### Limite de 12 segundos

Uma segunda medição, só dos manifestos da mesma sala, encontrou janelas de
três segmentos sem `ENDLIST`. Descontadas as repetições por número de
sequência, os sete `EXTINF` consecutivos foram 2,967, 2,986, 2,967, 2,987,
2,987, 2,967 e 2,987 segundos. A primeira janela somou 8,920 s.

O [teste local](../../crates/savor-testkit/tests/bilibili_extractor_test.rs)
`bilibili_live_twelve_seconds_across_sliding_windows` reproduz as janelas
no downloader real com respostas simuladas. Antes da correção, o teste
falhou com código 101. O arquivo tinha cinco segmentos e 14.894 ms no
lugar dos 11.907 ms esperados. Com a correção, entraram os quatro primeiros
em ordem e o teste passou.

O extrator sinaliza `MediaFormat.extra.hls_start_at_live_edge=true`
para o HLS MPEG-TS da live com áudio integrado e janela deslizante.
O [motor HLS](../../crates/savor-download/src/hls.rs) calcula os intervalos
de bytes da janela inteira e inicia a gravação nos três segmentos mais
recentes. A partir da segunda janela, considera todos os novos segmentos.
Depois de incluir mídia, para quando o tempo restante é menor ou igual
à metade do próximo segmento. A primeira janela também respeita essa
regra de duração.

O [teste de intervalos](../../crates/savor-download/tests/hls_audit_fixes_test.rs)
confere os deslocamentos implícitos, o empate, o primeiro segmento e os
casos sem sinal, com sinal falso, `EVENT` e `ENDLIST`. O ajuste não é
aplicado a faixas separadas.

### Gravações após o ajuste

A mesma sala ofereceu `current_qn=250` nas sete opções. Para cada pedido,
o verificador acompanhou duas leituras independentes da origem e procurou
o TS completo em cada uma, sem misturar segmentos. As três gravações
coincidiram byte a byte com pelo menos uma leitura. No pedido de 4 s,
somente uma coincidiu. Nos outros dois, ambas coincidiram.

| Pedido | Segmentos | Soma de `EXTINF` | Vídeo H.264 | Áudio AAC | Bytes |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 4 s | 1 | 2,986 s | 3,0003 s | 3,008 s | 265.268 |
| 5 s | 2 | 5,953 s | 6,0003 s | 5,9947 s | 472.632 |
| 12 s | 4 | 11,907 s | 12,0003 s | 11,989 s | 980.044 |

Os quatro segmentos do pedido de 12 s eram consecutivos. O próximo
anunciava 2,987 s. Incluí-lo elevaria a soma para 14,894 s.

| Posição | `EXTINF` | Bytes | SHA-256 da origem e do trecho da CLI |
| ---: | ---: | ---: | --- |
| 1 | 2,967 s | 231.804 | `f72d4a997302b76c80d7b85a8ac2fe8a7d863113cc098a3290e0dc1e6fb90207` |
| 2 | 2,986 s | 255.492 | `ce7fb8d1904e328e47c486ec87c92ccabff0968366b19fd28f6679963e6a32c5` |
| 3 | 2,967 s | 255.492 | `a03cf1f888d71b6d366ab3f861190a2f770fd515120b2a2c437d1c34d36eeab5` |
| 4 | 2,987 s | 237.256 | `58f179b2e4c078cc6ef3cb7e88b4f442c7f405c523894865760b5b72977573d0` |

| Pedido | SHA-256 do TS e da concatenação independente |
| ---: | --- |
| 4 s | `8a2ef5b02462ec18d8ddd1b1c6563477f5d5926aa1a231ab2ea22447bbf1a5ae` |
| 5 s | `b50c9ba89a2cf73eae112c2ad4e1916dd527ba74892761a30b039a9513dbb49c` |
| 12 s | `32f820c1511fd537b41625cd3b77f32c2c96ebbe584f2457dd0ba50aa7360a46` |

A CLI, o ffprobe e a decodificação completa pelo FFmpeg saíram com 0 nas
três execuções. O vídeo era H.264 a 1280 × 720 e o áudio era AAC estéreo a
48 kHz. No pedido de 12 s, foram 360 pacotes de vídeo e 562 de áudio. Nenhum
dos três planos persistiu URI de mídia ou deixou arquivos de transferência.

**Limites.** O corte usa segmentos inteiros. O pedido de 4 s ficou cerca
de 1 s abaixo e o de 5 s ficou cerca de 1 s acima. O primeiro segmento entra
mesmo quando ultrapassa a duração pedida. Os tempos de pacote podem diferir
dos valores `EXTINF`. A duração do arquivo também depende da disponibilidade
dos segmentos e do tempo de espera pela atualização da janela.

## Download público de uma coleção

A sequência abaixo registra o diagnóstico histórico das recusas HTTP 403
e a enumeração externa usada nos primeiros testes DASH.

Em 16/12/2026, a [publicação de entrada](https://www.bilibili.com/video/BV1Jx4y197xQ/)
apresentou uma coleção de três vídeos independentes. O teste usou
`Savor/1.0` e apenas as respostas públicas do site. Nenhuma amostra
recusada nas provas anteriores foi reutilizada.

| Verificação reproduzível | Resultado observado | Limite da prova |
| --- | --- | --- |
| Consultar [`view` da publicação](https://api.bilibili.com/x/web-interface/view?bvid=BV1Jx4y197xQ) e repetir para cada BV em `data.ugc_season.sections[].episodes[]` | Uma seção, `ep_count=3`, três BVs distintos, na mesma ordem nas três respostas. Cada vídeo tinha uma parte, `copyright=1`, `rights.download=1`, `rights.no_reprint=1` e `rights.pay=0` | O indicador de download não trouxe um endereço de arquivo. A enumeração foi feita fora da CLI |
| Ler o HTML de cada vídeo e inspecionar os scripts públicos do player e da página referenciados pelo HTML, sem executá-los | HTTP 200 nas três páginas. Não foi encontrado link direto de mídia ou botão de download do vídeo no HTML. No código da página, `download_url` e `downloadUrl` apareceram em fluxos de aplicativos e jogos | Nenhuma ação pública de salvar esse vídeo foi identificada para o visitante. A análise estática não cobre telas de aplicativos |
| Consultar a [Central de Ajuda](https://www.bilibili.com/blackboard/help.html), nos tópicos [player](https://api.bilibili.com/x/web-goblin/help/detail?questionTypeId=297&ps=20&version=1) e [direitos autorais](https://api.bilibili.com/x/web-goblin/help/detail?questionTypeId=368&ps=20&version=1) | Retorno HTTP 200 e código 0. Os tópicos continham 18 e 16 respostas, respectivamente | Não foi identificada instrução de download anônimo de arquivo nesses dois tópicos |
| Consultar `/x/player/playurl` para o BV e o CID de cada parte com `qn=127`, `fnval=4048` e `fourk=1` | Os três pedidos retornaram HTTP 200, código 0, quatro faixas de vídeo e três de áudio por item. Sem indicação de prévia ou DRM | A resposta de reprodução anunciou `quality=64`, mas o maior vídeo DASH foi `32`, de 852 × 480. A outra resolução foi 640 × 360 |
| Ler uma vez cada faixa selecionada pelo seu `baseUrl`, com `Range: bytes=0-5242879` | Uma de seis faixas chegou completa. Cinco receberam HTTP 403 | Nenhum dos três itens teve o par completo. Não houve nova tentativa, troca de identidade ou redução de qualidade |
| Conferir uma [segunda coleção](https://www.bilibili.com/video/BV1Ra4y1w7Si/) com o mesmo procedimento | `view` confirmou três vídeos independentes, de 140, 94 e 153 s. Os três ofereceram 852 × 480 com áudio separado | A primeira faixa de vídeo recebeu HTTP 403. O teste parou nos cabeçalhos dessa resposta. As outras cinco faixas não foram solicitadas |

Na primeira coleção, as taxas e os estados HTTP foram os seguintes.

| Posição | Duração da API | Vídeo 32 em bit/s | HTTP vídeo | Áudio 30280 em bit/s | HTTP áudio |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 75,263 s | 86.616 | 206 | 184.481 | 403 |
| 2 | 69,631 s | 86.872 | 403 | 179.669 | 403 |
| 3 | 71,850 s | 97.399 | 403 | 185.398 | 403 |

O vídeo da primeira posição teve 813.333 bytes. O tamanho recebido
coincidiu com o total de `Content-Range`. O ffprobe leu 1.878 pacotes.

- SHA-256 da faixa de vídeo `a5e176cd5f8cfede8ba82fbc20231abd8bc500bab1699153078bc570da23e187`.
- SHA-256 da sequência de hashes dos pacotes `ee4489ae74dbbf445aeaf8484e6c59a9f2562788a22db8b38fdb430ec884c3b7`.

### Diagnóstico do HTTP 403

As consultas renovadas de `view` e `playurl` responderam HTTP 200 e código
0 para a primeira coleção e o vídeo curto de referência. A API forneceu
os mesmos pares de formatos, com cerca de duas horas até o `deadline`.
Uma leitura independente sem `Referer` recebeu HTTP 206 nas duas faixas
do vídeo de referência e no vídeo do primeiro item da coleção. O áudio
desse item recebeu 403 no endereço primário e na alternativa da mesma
representação, ainda com mais de 7.190 s de validade anunciada.

O [relato sobre o domínio canônico](https://github.com/yt-dlp/yt-dlp/issues/16597)
motivou o teste do contexto público de origem. A página HTTPS consultada
para cada vídeo respondeu 200 e indicou o host canônico `www.bilibili.com`.
Em cada linha abaixo, o cliente independente manteve a URI completa,
`Savor/1.0` e `Range: bytes=0-5242879`. Variou somente o cabeçalho
`Referer` com o valor `https://www.bilibili.com/`.

| Mesma faixa e mesma URI | Primeira leitura | Segunda leitura |
| --- | --- | --- |
| Áudio do item 1 | Com referência, 206 | Sem referência, 206 |
| Vídeo do item 2 | Sem referência, 403 | Com referência, 206 |
| Áudio do item 2 | Sem referência, 403 | Com referência, 206 |

As duas leituras do áudio do item 1 tiveram bytes idênticos. Esse caso
isolado não explica a mudança. O item 2 mostrou a diferença nas duas
faixas. A correção preserva a origem da página canônica nas requisições
DASH validadas. Bastaram os endereços primários. A CLI não troca de CDN
nem assume que todo 403 indique expiração ou exigência de conta.

### Coleção completa pela CLI

O verificador leu `view.ugc_season.sections[].episodes[]` da mesma
publicação de entrada, confirmou os três BVs na mesma ordem e uma parte
por vídeo. A CLI recebeu as três páginas públicas em um único
`download --format best --concurrency 1 --json`. A enumeração foi externa.
Essa prova não cobre o reconhecimento automático de uma rota de coleção.
A segunda coleção passou pela [verificação direta e pela CLI](#outras-amostras-dash-após-a-correção).

Os três trabalhos concluíram com saída 0, HEVC em 852 × 480 e AAC.
As taxas selecionadas foram as da tabela inicial. Cada leitura independente
teve HTTP 206 e `Content-Range` até o último byte. Como na prova do vídeo
curto, comparei a quantidade e o SHA-256 da sequência ordenada dos hashes
binários dos pacotes de cada faixa. Os 5.408 pacotes de vídeo e os 10.150
de áudio coincidiram. O FFmpeg decodificou os três MP4 com saída 0.

| MP4 | Bytes | Vídeo em s | Áudio em s | SHA-256 do arquivo |
| ---: | ---: | ---: | ---: | --- |
| 1 | 2.570.661 | 75,120000 | 75,199667 | `981c5f14eb66b193f7e73837d551a7a7a8d173097d1cc3cebf83a58663f6ff53` |
| 2 | 2.337.570 | 69,480000 | 69,546333 | `7286468784175af602a0f487e4d7538d3ccd1f6e653635d74aa608341e546504` |
| 3 | 2.558.538 | 71,720000 | 71,786333 | `e189f1157a58053b8588025a66aa316a343f23956797ccc02a1d42f094b97358` |

| Faixa | Bytes da origem | Pacotes conferidos | SHA-256 da sequência de pacotes nas duas leituras |
| --- | ---: | ---: | --- |
| 1 vídeo | 813.333 | 1.878 | `ee4489ae74dbbf445aeaf8484e6c59a9f2562788a22db8b38fdb430ec884c3b7` |
| 1 áudio | 1.734.119 | 3.525 | `2533b0e9dab60a68b3ab922dfbef56ac8bcbc1b565c03185cfd67c647ac7e2d0` |
| 2 vídeo | 754.492 | 1.737 | `e559707ccf3847a9a4702598888e31954dd3e70cf4581fbbd659c3dd55ac7e39` |
| 2 áudio | 1.561.921 | 3.260 | `69e2262b6024d672917bf03ddaa67f197d5369f5ce0c5fb84d12937c9a58f31a` |
| 3 vídeo | 873.190 | 1.793 | `c8bfcf87561d8a1941ddf4c7e7b82718c1eac19564162a3342d7c3e256d91aee` |
| 3 áudio | 1.663.635 | 3.365 | `3c8480c582b17ae57a055e7e4f3a0b1cc577684a0c3190820c079d034f76b596` |

<details>
<summary>SHA-256 das faixas brutas do CDN</summary>

| Faixa | SHA-256 do M4S completo |
| --- | --- |
| 1 vídeo | `a5e176cd5f8cfede8ba82fbc20231abd8bc500bab1699153078bc570da23e187` |
| 1 áudio | `42b478abf2b3232f1501e5bbb7f9bed2909ccd74efbfbd731929aff8096c6c5b` |
| 2 vídeo | `f095dbf46b37207e6f9322daa39bccf508adfd6538e9466cb89c8a19e42933fc` |
| 2 áudio | `b05ddd13ad34548dd843522b3d2311fa2fc1e9973a656e67775f6535481e954c` |
| 3 vídeo | `c6fc622a6a62718e2c8859d4738fe757d14c43b05b75517e04f502b99d4c28b4` |
| 3 áudio | `9fb52af0521c7aab4f0b402808d9ce87a12f3bbfd0394682cacd74297684c99b` |

</details>

## Falha parcial da playlist sem rede

O [teste do processador](../../crates/savor-core/src/execution.rs)
`bilibili_audio_403_does_not_publish_a_muted_file_or_drop_the_next_job`
usa SQLite em memória, `MockHttpClient`, a amostra saneada de reprodução e
duas faixas de um segundo geradas pelo FFmpeg. A primeira entrada recebe
o vídeo e uma recusa HTTP 403 no áudio. A segunda recebe ambas as faixas.
O teste falhou com saída 101 quando o motivo não identificava a faixa de
áudio. Passou após a correção, com saída 0.

Também executei a CLI com uma substituição temporária do transporte HTTP
durante a compilação de teste. As respostas locais incluíram a lista,
os vídeos, as partes e os arquivos sintéticos. O restante do processamento
usou a fila, o armazenamento e a junção reais. A substituição foi removida
com os artefatos da compilação.

| Caso | Execuções | Código por execução | Resultado por execução |
| --- | ---: | ---: | --- |
| Áudio recusado no primeiro item, em texto e em JSON | 2 | 6 | Primeiro item falhou, segundo gerou um MP4 |
| Áudio recusado na parte 2 do primeiro item, com concorrência 1 e 2 | 2 | 6 | A parte 1 e o item seguinte geraram dois MP4 |
| Primeiro item marcado como indisponível na origem | 1 | 6 | Aviso de posição e um MP4 do segundo item |
| Todos os itens disponíveis | 1 | 0 | Dois MP4 |
| Planejamento com item indisponível | 1 | 0 | Aviso e um plano, sem banco nem arquivos de saída |

Nas seis transferências em lote, os 13 trabalhos tiveram nove sucessos
e quatro falhas. Os nove MP4 tinham áudio e vídeo pelo ffprobe e todos
decodificaram até o fim no FFmpeg. Nas quatro falhas, o vídeo isolado
ficou na área intermediária `.savor-staging`, sem arquivo final nem
checkpoint de conclusão. Não houve troca para uma resolução inferior.

O texto e o campo JSON `error` identificaram lista, item, parte quando
aplicável, faixa de áudio e 403. A CLI não atribuiu a causa a login.
O identificador da lista e os marcadores de teste de título e URI temporária
não apareceram na saída. Os planos persistidos ficaram sem URIs de mídia.
Essa prova usa dados sintéticos e mantém coberto o caso de recusa definitiva.

### Recusa de uma das duas melhores faixas

Neste teste com ofertas DASH, o modo `best` escolhe o par pelas faixas descritas na resposta pública.
O planejamento exige áudio e vídeo, mas só a transferência comprova se o
CDN entrega ambos. O [teste de seleção](../../crates/savor-testkit/tests/bilibili_extractor_test.rs)
`bilibili_best_requires_real_tracks_not_the_advertised_quality` também
confere que o GET simples e a leitura por intervalo de 5 MiB usam a mesma
faixa de vídeo e que duas recusas preservam o HTTP 403.

Em quatro execuções adicionais sem rede, o transporte simulado oferecia
sucesso para todas as faixas inferiores. A CLI recebeu uma lista de dois
itens em cada execução. Os oito planos guardaram a seleção de vídeo HEVC
de 852 × 480 a 93.787 bit/s e áudio AAC a 148.073 bit/s, sem URIs.
Esses valores vêm dos metadados saneados. A mídia de teste era sintética.

| Recusa no item 1 | Pedidos de mídia do item 1 por execução | Pedidos de qualidade inferior | Saída em texto e JSON |
| --- | --- | ---: | --- |
| Vídeo | Dois de vídeo, nenhum de áudio | 0 | Código 6 com item, vídeo e 403 |
| Áudio | Um de vídeo, dois de áudio | 0 | Código 6 com item, áudio e 403 |

O primeiro item ficou sem arquivo final nas quatro execuções. O segundo
gerou quatro MP4 ao todo, todos com áudio e vídeo pelo ffprobe e com
decodificação completa pelo FFmpeg. A simulação não comprova acesso a
faixas alternativas no CDN nem determina a causa da recusa.

## Favoritos e partes

### Lista pequena com três vídeos independentes

A rota pública `/x/v3/fav/resource/list` informou `media_count=3` e
`has_more=false`. Os três vídeos tinham `copyright=1` e uma parte cada.
`inspect` e `download --dry-run --json` saíram com código 0. A CLI preservou
a ordem e escolheu vídeo AVC de 480 × 852 e áudio AAC em todos os planos.
As durações e taxas abaixo foram anunciadas pela API.

| Posição | Duração | Vídeo em bit/s | Áudio em bit/s | Resultado da CLI |
| ---: | ---: | ---: | ---: | --- |
| 1 | 50,804 s | 253.705 | 24.293 | HTTP 403 |
| 2 | 48,343 s | 274.273 | 34.768 | HTTP 403 |
| 3 | 88,885 s | 290.001 | 29.918 | HTTP 403 |

O terceiro vídeo expôs uma variação da ordem dos três áudios com o mesmo
codec e a mesma taxa. Na primeira execução houve duas recusas HTTP e um
`BILIBILI_MEDIA_CHANGED`. O teste de desempate falhou com saída 101 antes
da correção. O extrator agora ordena os formatos de cada tipo por identificador
para manter a escolha nos empates. As verificações de identidade e qualidade
continuam ativas. Na repetição, os três pares coincidiram com o planejamento.

No terceiro vídeo, os pedidos DASH de `qn` 127, 64, 32 e 16 retornaram
`quality` 64, 64, 32 e 16, respectivamente. Todos ofereceram as mesmas
resoluções de vídeo, 480 × 852 e 360 × 640. A leitura independente com o
intervalo de 5 MiB recebeu HTTP 403 nas seis faixas DASH escolhidas e nos
três MP4 progressivos anunciados como qualidade 64.

`download --format best --concurrency 1 --json` terminou com código 6.
Os três planos persistidos estavam sem URI de mídia. Houve três falhas
e nenhum MP4 final nessa execução anterior à correção.

### Favoritos após a correção

Repeti a mesma lista pública com uma única URL de entrada na CLI.
A consulta retornou três vídeos distintos, uma parte por vídeo e
`has_more=false`. As três durações e as seis taxas da tabela anterior
coincidiram. Com `--format best --concurrency 1 --json`, a CLI concluiu
os três trabalhos e saiu com 0. Cada plano preservou AVC em 480 × 852 e
AAC, nos mesmos formatos 32 e 30280. Nenhum item foi omitido.

Os seis endereços primários forneceram HTTP 206 até o último byte, em uma
leitura independente de cada faixa com a referência canônica. O ffprobe
confirmou os 5.633 pacotes de vídeo e 4.049 de áudio pelo mesmo método da
coleção. O FFmpeg decodificou os três arquivos completos e saiu com 0.
O identificador da lista não apareceu na saída nem no banco. Nas duas
provas, os planos ficaram sem URIs temporárias e nenhum arquivo permaneceu
na área intermediária.

| MP4 | Bytes | Vídeo em s | Áudio em s | SHA-256 do arquivo |
| ---: | ---: | ---: | ---: | --- |
| 1 | 1.792.574 | 50,800000 | 50,804830 | `e72ea0ea791ce6bea9172469dbfff6bf69e6367c54ac5ffbfd382efa9192e780` |
| 2 | 1.891.931 | 48,300000 | 48,343515 | `d9d2733b28580a6f136b548c59571d698b95aa25d11899541332c07a0d253857` |
| 3 | 3.599.640 | 88,866000 | 88,885556 | `37bc7b02b89b5ff67401ef408ed92a976c30cd7a1cef8922408a9f20cb252be8` |

| Faixa | Bytes da origem | Pacotes conferidos | SHA-256 da sequência de pacotes nas duas leituras |
| --- | ---: | ---: | --- |
| 1 vídeo | 1.612.118 | 1.522 | `df7aa4372ce204b6880bc5955380b20074d4b15dab591e0e7c192d316ce7d792` |
| 1 áudio | 155.260 | 1.094 | `d1f635d9726690b42de34ea338481a780a2d49402a9c5a0ac7193a35a4baf044` |
| 2 vídeo | 1.657.003 | 1.447 | `83e4dd7fb3eea5bad07247f5a6f6c5b017b007a673ea7a872af5e62d6a8be5d3` |
| 2 áudio | 211.076 | 1.041 | `e9a8c1764c1c03b1b302f0251c69551d734bd7de9a202ae02e7bbcde7cca3350` |
| 3 vídeo | 3.222.588 | 2.664 | `a64398f6c7f0e483bd2510308535f62bef2e9049221059f84df45a305cab4557` |
| 3 áudio | 333.480 | 1.914 | `936b3401d415414e6b7f3d680c82a2ceb3dc991db1d87d588e5025f186934e9e` |

<details>
<summary>SHA-256 das faixas brutas do CDN</summary>

| Faixa | SHA-256 do M4S completo |
| --- | --- |
| 1 vídeo | `d7c9e88bcd00718f97f9de97f53b21d69e70e1f61cbd82688ff5f94333899375` |
| 1 áudio | `f6f357de30da1d35ab04dfcda99b84c2f2ae3d5c1b4ea9bddd15d0356a853517` |
| 2 vídeo | `fefb580008f8cadf840fb52418a737ee28a1a833b99dd1ac60704d4fa8c671a2` |
| 2 áudio | `810e2d513e6c4e4811540ed48bc475df1f2c6ad63725f71152608f4b749b3669` |
| 3 vídeo | `c5d02110abf8e25a15bf462e92323d5181a0870ecac6dd23ef827fa7d3933ad3` |
| 3 áudio | `e5f53eb4aee0fc5306ec83449f2f3ec09a11e7d92f3eea13539ebd8b83f4d293` |

</details>

### Continuidade e publicações com partes

Antes da correção, a CLI recebeu duas URLs de vídeo no mesmo comando. O
[primeiro vídeo](https://www.bilibili.com/video/BV16x411m7Qa/) teve
750.144 bytes de vídeo disponíveis e o áudio recebeu HTTP 403. A primeira
entrada falhou. A segunda produziu o MP4 de referência com os mesmos
1.897 pacotes de vídeo e 2.724 de áudio, conferidos novamente por SHA-256
contra o CDN. FFmpeg e ffprobe saíram com 0. A CLI saiu com 6 por causa da
falha inicial. Restaram arquivos intermediários da entrada que falhou em
`.savor-staging`. Esse lote verifica a continuidade entre entradas independentes.

Também antes da correção, duas publicações, [uma de duas partes](https://www.bilibili.com/video/BV1iy4y1k7Ro/)
e [outra de quatro](https://www.bilibili.com/video/BV1yA411B7ZX/), geraram
dois e quatro planos distintos. A CLI tentou todas as partes, recebeu HTTP
403 em cada transferência e saiu com 6 nas duas execuções.

### Outras amostras DASH após a correção

O verificador independente retomou a [segunda coleção](https://www.bilibili.com/video/BV1Ra4y1w7Si/),
o primeiro vídeo do teste de continuidade e as duas publicações acima.
Consultou as páginas canônicas e obteve metadados novos de cada parte.
As seis publicações informavam `copyright=1` e `rights.download=1`.
Foram 20 faixas DASH, uma de vídeo e uma de áudio para cada entrada.

Com `Savor/1.0` e a referência canônica, os 24 pedidos de intervalos de
até 5 MiB responderam 206. A verificação de `Content-Range` confirmou
48.950.117 bytes contínuos até o fim das 20 faixas. Nenhum pedido
recebeu 403. Os três vídeos da segunda coleção exigiram dois, dois e
três intervalos, respectivamente. Todos usaram os endereços primários.

O verificador escolheu a maior dimensão disponível e, entre as opções
empatadas, a maior taxa de vídeo. Selecionou o áudio com a maior taxa.
O item de continuidade ofereceu somente a qualidade máxima 16 entre
as faixas DASH. Nas demais entradas, a API indicou 64 e ofereceu até 32.
Os dez pares eram H.264 e AAC. Na tabela, cada par de valores segue a
ordem de vídeo e áudio.

| Vídeo ou parte | Dimensões | Taxas de vídeo e áudio em bit/s | Pacotes de vídeo e áudio | Durações em s |
| --- | --- | ---: | ---: | ---: |
| Coleção, item 1 | 852 × 480 | 469.945 e 154.398 | 3.488 e 6.540 | 139,520000 e 139,520000 |
| Coleção, item 2 | 852 × 480 | 449.851 e 103.153 | 2.247 e 4.393 | 93,624000 e 93,717000 |
| Coleção, item 3 | 852 × 480 | 690.438 e 183.798 | 3.657 e 7.152 | 152,527000 e 152,576000 |
| Continuidade | 600 × 338 | 349.595 e 68.135 | 515 e 743 | 17,166000 e 17,251769 |
| Parte 1 de 2 | 852 × 480 | 630.821 e 319.643 | 1.011 e 1.585 | 33,700000 e 33,813000 |
| Parte 2 de 2 | 852 × 480 | 788.150 e 319.863 | 1.014 e 1.585 | 33,800000 e 33,813167 |
| Parte 1 de 4 | 852 × 480 | 1.078.675 e 74.012 | 855 e 1.336 | 28,500000 e 28,501000 |
| Parte 2 de 4 | 852 × 480 | 231.340 e 24.603 | 88 e 83 | 3,520000 e 3,540667 |
| Parte 3 de 4 | 852 × 480 | 241.364 e 11.113 | 256 e 201 | 8,533000 e 8,575333 |
| Parte 4 de 4 | 852 × 480 | 664.876 e 177.979 | 240 e 373 | 8,000000 e 7,957000 |

<details>
<summary>Bytes do CDN e SHA-256 da sequência de pacotes de cada faixa</summary>

| Vídeo ou parte | Faixa | Bytes do CDN | SHA-256 da sequência antes e depois da união |
| --- | --- | ---: | --- |
| Coleção, item 1 | Vídeo | 8.196.224 | `b547dac0e54f04427767d2b11234a80ea7fbcd26c71b9fbf31707777388f81e2` |
| Coleção, item 1 | Áudio | 2.693.082 | `a1e8815f3564f9d50899608ab07a1e9bf76fed01465ef1b0ca5f518679b8b690` |
| Coleção, item 2 | Vídeo | 5.264.610 | `626f66b18c9cd462ebf03c9d7a35d90aa73ce680b34ee70d14caba392d67b375` |
| Coleção, item 2 | Áudio | 1.208.404 | `255b96575ddd58652ca93b086d2902d0e630afd8379ae1f0a4cc746e5a9c165d` |
| Coleção, item 3 | Vídeo | 13.164.282 | `d9a867385b5993aa4b3bdb572afc3379fa63a873afba8a728ec9281df01e1855` |
| Coleção, item 3 | Áudio | 3.505.810 | `2e4c68873205f1ea1a00ab115f4b2280d97ce2447c547efa81c24f9a27fae3fa` |
| Continuidade | Vídeo | 750.144 | `a901206374427d4625a5d9ac46e2a93e298761ae4608f59b96f9a3fe9b69de05` |
| Continuidade | Áudio | 146.933 | `372c68250d9843f0837050eac74739eafee53180183f91d9ef9e170f72514544` |
| Parte 1 de 2 | Vídeo | 2.657.336 | `1fc7d243f139a9e8a06ceb35ce802c8beaa76ce3a4f089f4b751f9685f4ccaef` |
| Parte 1 de 2 | Áudio | 1.351.012 | `628814325ffb0ab379ad73413cb1b48c7d512170c79a03a42544c628480ff368` |
| Parte 2 de 2 | Vídeo | 3.329.935 | `a3d9183f0972c6a493fd2c1d40502b39dd0096a9eff29ebc795cd57e01ddb014` |
| Parte 2 de 2 | Áudio | 1.351.948 | `afb96a48001c6549fcd0817c61f2d0fa605b00adc20273cef0c8e8a1aa36c949` |
| Parte 1 de 4 | Vídeo | 3.842.783 | `ba77c2afcbeb161b9143f1897574d245dc4097e1936e7c566ac14a190ce1d65d` |
| Parte 1 de 4 | Áudio | 263.678 | `09be67b368f0d87b7d6f0904c4f0ffac0479f71521efdaa2476f458f11bd00d0` |
| Parte 2 de 4 | Vídeo | 101.790 | `3451f2a27c32d73cb1cb08bbe369076faf436e6ac92e59b8633d01ff737a448a` |
| Parte 2 de 4 | Áudio | 10.889 | `f4966cae056804b220f7e923135b21b35bc2d23315f6e3d313cba3388c78df45` |
| Parte 3 de 4 | Vídeo | 257.445 | `b544c234e850119b79524168a36e967aae1c4073879e3cdeee7bfff4ce09bd6c` |
| Parte 3 de 4 | Áudio | 11.913 | `e47af52dd49bbefe6acb7ba88218d9753678c0e1e9862ce62e5f98781c4735a7` |
| Parte 4 de 4 | Vídeo | 664.876 | `a29713e468838b63767a6a3cbb747a9a45c26d42757b76007bd543da1ec3244d` |
| Parte 4 de 4 | Áudio | 177.023 | `2231f31fc25c3206be74a521ae4389f5495c9dbda6ee440d1a324ce83efd8cd8` |

</details>

O FFmpeg uniu as faixas sem recodificar e decodificou integralmente
os dez MP4 locais com código 0. O ffprobe confirmou a mesma sequência
de hashes de 13.371 pacotes de vídeo e 23.991 de áudio, antes e depois
da união. Os arquivos temporários foram removidos.

### Dez entradas conferidas pela CLI

Um único comando `download --format best --concurrency 1 --json` recebeu
seis páginas, sem parâmetros de parte. As três primeiras vieram de
`view.ugc_season` da segunda coleção. As seguintes foram o vídeo do teste
de continuidade e as publicações com duas e quatro partes. A CLI expandiu
as partes e concluiu **dez trabalhos distintos, na ordem da API, com saída 0**.
Nenhuma transferência terminou em 403. As 20 taxas coincidiram com as da
leitura independente. Não restaram arquivos intermediários e nenhum plano
gravou endereço de mídia.

Os dez MP4 da CLI somaram 49.141.904 bytes. Durações, codecs, dimensões e
as 20 sequências de hashes da tabela anterior coincidiram. O FFmpeg
decodificou cada arquivo inteiro com código 0. Para reproduzir a comparação,
abra os MP4 da CLI pelo caminho no ffprobe. O índice `moov` veio depois de
`mdat`. Na primeira conferência, a leitura por `pipe:0` não retornou pacotes
e o verificador saiu com 1. A leitura dos mesmos arquivos com acesso por
posição conferiu os 37.362 pacotes e saiu com 0.

| MP4 da CLI | Bytes | SHA-256 |
| --- | ---: | --- |
| Coleção, item 1 | 10.935.112 | `c9ca936a5f46fd0383b1c5ea483b72550461c34216c17dd1804542ae9d67e6ca` |
| Coleção, item 2 | 6.499.359 | `97d2fad4070ea099d3b5dfac1ec45eeef9c10ce7e9df15bfcf705e19bb224eea` |
| Coleção, item 3 | 16.715.174 | `c675c0d9d55bb6b4fed9488e2eb46ad44de56127c7185154a437535b5c1b2781` |
| Continuidade | 905.980 | `a7da0e039e9a7c0e2d8ce93f113c88dcef612d05473321327fc70adbd542b2d2` |
| Parte 1 de 2 | 4.028.875 | `244b35f22b6ec78759f7105e5d3468ac01321be18255a1c723885d6bc696f4a7` |
| Parte 2 de 2 | 4.702.407 | `25a2567ea1413232089f33fb43aa66afb068de5755416b6ec82114f73c5c908a` |
| Parte 1 de 4 | 4.123.998 | `3fac2750e0e2375b6eb837da32ce6ae48507072ff655a1a61976bd319182e8cd` |
| Parte 2 de 4 | 112.720 | `c539ce1e7047454738f08c59b5d99fada803e8bcc5ae4006ce9538d7cd95369b` |
| Parte 3 de 4 | 272.291 | `04efc4875baf968f3e8cde142ac1c1c81019d8ae32f659d7f3a4e542c5bf6a2a` |
| Parte 4 de 4 | 845.988 | `032be8a10d0f63b5ded43e3f6b8471e4912061a43d60dc7407284c17f5d66aed` |

### Lista com nove posições anunciadas

Nesta lista pública, o teste consultou páginas de 1, 5 e 20 itens.
O total anunciado foi nove. Com uma posição por página, a quinta veio
vazia com continuação. A oitava, sétima entre os IDs devolvidos, tinha
marcador de indisponibilidade e o vídeo respondeu `62002`. A nona ainda
estava disponível. As três leituras entregaram os mesmos oito IDs na mesma
ordem. A causa da omissão sem identificador não foi determinada.

O teste Rust selecionou a maior resolução e taxa por parte, com a melhor
faixa de áudio. A CLI informou os dois avisos e produziu **38 planos distintos**
para os sete itens restantes com `--dry-run --json`. Duas publicações continham
12 e 21 partes. Os 38 planos tinham vídeo e áudio. Nenhuma URI temporária
apareceu no JSON. Não houve transferência integral da playlist.

| Melhor resolução DASH por parte | Quantidade |
| --- | ---: |
| 854 × 440 | 1 |
| 852 × 480 | 16 |
| 734 × 480 | 21 |

Uma [publicação com duas partes](https://www.bilibili.com/video/BV1Zs411o7Ee/)
também resolveu as duas identidades separadamente em 852 × 480 com áudio.
A verificação sem rede percorreu 5.001 vídeos em 251 páginas.

## Acesso, privacidade e erros

Todas as consultas de mídia usaram `Savor/1.0`, sem conta, cookies, chave
ou navegador. A página pública declarava
`no-referrer-when-downgrade`, uma [política para requisições originadas
pelo documento](https://www.w3.org/TR/referrer-policy/#referrer-policy-no-referrer-when-downgrade).
As URIs das faixas vieram da resposta JSON de reprodução. Não encontrei
instrução para enviar a página de vídeo como `Referer` nesse fluxo na
[documentação do player](https://player.bilibili.com/) ou no
[portal de desenvolvimento](https://openhome.bilibili.com/doc).

A verificação de origem acima é experimental. O teste de seleção preserva
uma URI sintética com parâmetros repetidos, escapes e sinal de adição.
Ele falhou com código 101 pela ausência da referência e passou com 0 após
o ajuste. A API e a live HLS seguem sem esse cabeçalho. O teste do cliente
nativo para um destino alheio também falhou com 101 e passou com 0 após a
validação do destino a cada salto. O teste de rede `bilibili_cdn_original`
leu as duas faixas completas com a referência canônica e saiu com 0.

- A CLI recusou parte zero, rota inválida e duração zero com código 2.
  Um vídeo ausente respondeu `-404` em HTTP 200 e a CLI saiu com código 6.
- A saída de `formats --json` preservou as nove descrições sem os endereços.
  As verificações do SQLite local de vídeo e live encontraram zero URIs de
  mídia nos planos. A execução buscou as faixas novamente sem trocar a seleção.
- Após o sucesso, a pasta de saída continha um arquivo e nenhuma área
  `.savor-staging`. Os artefatos dos testes foram isolados no checkout.
- Na pesquisa inicial, outra rota de coleção respondeu `-352`.
  O extrator usa `/x/space/fav/season/list` e confere a identidade,
  o total anunciado e a posição de cada vídeo.

## Como repetir

Os testes de rede dependem do conteúdo público e do CDN em cada momento.
Para testar uma coleção, defina `BILIBILI_PUBLIC_COLLECTION` com um link
público de coleção completa. Use uma pasta vazia para cada execução.

```powershell
savor-cli download $env:BILIBILI_PUBLIC_COLLECTION -o colecao --format best --concurrency 1 --json
$env:CARGO_PROFILE_DEV_DEBUG = "0"
cargo test --locked -p savor-testkit --test bilibili_extractor_test bilibili_online_collection -- --ignored
```

Confira a ordem e o total dos arquivos. Para MP4 progressivo, compare
o SHA-256 integral com o arquivo do CDN na mesma posição.

Para repetir a prova pequena, defina `BILIBILI_SMALL_LIST` na sessão com uma
lista pública curta de vídeos originais e use uma pasta de saída vazia.

```powershell
savor-cli inspect $env:BILIBILI_SMALL_LIST --json
savor-cli download $env:BILIBILI_SMALL_LIST --dry-run --json
savor-cli download $env:BILIBILI_SMALL_LIST -o saida --format best --concurrency 1 --json
```

Nos MP4 montados a partir de DASH, compare as duas faixas como na prova de vídeo público.
Confira os estados individuais mesmo se o código final da CLI for 6.

Os testes de favoritos usam `BILIBILI_PUBLIC_LIST` no processo de teste.
A verificação dos 38 planos espera a mesma composição da amostra. O endereço
da lista não foi mantido. FFmpeg e ffprobe devem estar disponíveis.

```powershell
$env:CARGO_PROFILE_DEV_DEBUG = "0"
cargo test --offline --locked -p savor-core --lib bilibili_audio_403
cargo test --locked -p savor-testkit --test bilibili_extractor_test
cargo test --locked -p savor-download --test hls_audit_fixes_test --test hls_live_test --test hls_vod_download_test
cargo test --locked -p savor-cli --test bilibili
cargo test --locked -p savor-testkit --test bilibili_extractor_test bilibili_online -- --ignored --test-threads=1
cargo test --locked -p savor-cli --test bilibili -- --ignored --test-threads=1
cargo test --locked -p savor-testkit --test bilibili_extractor_test bilibili_cdn_original -- --ignored
```
