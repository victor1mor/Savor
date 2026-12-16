# Rumble no Savor 0.7.0

A versão aceita vídeos, Shorts e lives públicas. Playlists do Rumble não são suportadas.

Em 16/12/2026, a CLI local baixou vídeos públicos completos por link comum,
Short e incorporação. Também gravou uma live e confirmou a retomada pela
incorporação. Estado **`stable`** para as modalidades publicadas. A [ficha técnica](../extractors/rumble.md)
descreve as rotas aceitas, as recusas e as provas pendentes.

As consultas usaram `Savor/1.0`, sem conta, cookies ou chave. O armazenamento dos
testes foi temporário. Nenhuma mídia ou URL de entrega acompanha esta prova.

## Página comum e Short pelo oEmbed

O HTML do [vídeo original da ajuda do Rumble](https://rumble.com/v1alix5-rumble-basics-how-to-embed-your-video.html)
havia apresentado HTTP 403 com desafio. A CLI também recusava o endereço
antes da rede por aceitar somente `/embed/`. O teste com respostas simuladas
falhou nesse ponto. O extrator agora envia o endereço comum ao
[oEmbed cadastrado pelo Rumble](https://oembed.com/providers.json). A consulta
retornou HTTP 200 com um único iframe. O ID desse player difere do ID do link
comum. A confirmação da página, do ID numérico, do título e da duração precede
a sondagem da mídia. Não houve novo pedido do HTML bloqueado.

Uma leitura independente escolheu a maior área e, no empate, a maior taxa
entre as variantes MP4 e WebM do JSON do player. O GET direto de cada melhor
MP4 respondeu HTTP 200. Para as mesmas entradas, `download --format best --json`
produziu um arquivo por trabalho, com tamanho e SHA-256 iguais aos da fonte.

| Medida | Página comum original | Short público |
| --- | ---: | ---: |
| Resolução H.264 | 3840 × 2160 | 480 × 854 |
| Taxa declarada em bits/s | 5.049.000 | 1.005.000 |
| Tamanho em bytes | 47.548.973 | 1.624.863 |
| Duração em segundos | 75,325011 | 12,933333 |
| Pacotes de vídeo | 2.257 | 388 |
| Pacotes de áudio AAC estéreo a 44,1 kHz | 3.246 | 559 |

SHA-256 da página comum, igual nos dois arquivos

`e78ed8373c78da59492f1748cd5c7493cbf2c7590cf8d1749e4b65b8544616fe`

SHA-256 do Short, igual nos dois arquivos

`82e2faac0e91c0589982b753c8759c01ff450354a4cb107f55a55146ce9732d5`

O oEmbed do Short informou 1080 × 608 para o quadro de incorporação. A maior
mídia disponível era vertical. O ffprobe confirmou as dimensões da tabela
e os DTS estritamente crescentes, sem corrupção sinalizada ou desvio de
intervalo acima de 1 ms. O FFmpeg com `-xerror` decodificou vídeo e áudio
inteiros. CLI, ffprobe e FFmpeg saíram com código 0 nas duas amostras.

## Vídeo completo por incorporação

O [player do vídeo curto](https://rumble.com/embed/v6zqf9a/) ofereceu dois MP4.
A maior variante era vertical, com 480 × 854 e taxa declarada de 1.000.000 bits/s.
Uma consulta independente ao JSON do player escolheu a maior área e, em caso
de empate, a maior taxa. O GET direto retornou HTTP 200. A CLI com `--format best`
produziu o mesmo tamanho e o mesmo SHA-256 do arquivo inteiro.

| Verificação | GET direto | CLI |
| --- | ---: | ---: |
| Bytes | 4.675.693 | 4.675.693 |
| Duração do MP4 | 37,376 s | 37,376 s |
| Pacotes de vídeo H.264 | 1.120 | 1.120 |
| Pacotes de áudio AAC estéreo a 48 kHz | 1.754 | 1.754 |

SHA-256 comum aos dois arquivos

`eaf0a3efc7a3dc4e38baaa59e22b0b2e8271ce29640bba42e06af02ea36b1554`

O ffprobe mediu 37,333333 s de vídeo a 30 quadros/s e 37,376 s de áudio.
O FFmpeg decodificou as duas faixas completas com `-xerror`. A CLI, o ffprobe
e o FFmpeg terminaram com código 0.

No [player com seis MP4](https://rumble.com/embed/v44pmb5/), `formats --json`
selecionou **3840 × 2160** a 8.356.000 bits/s. O tamanho declarado era
121.190.942 bytes. A sondagem independente encontrou H.264 e AAC estéreo a
48 kHz e decodificou áudio nos primeiros 262.144 bytes. A prova de 2160p é
parcial, sem comparação de hash integral.

## Live pública

O oEmbed da página comum da mesma live retornou HTTP 200 e indicou o player
já conhecido. `formats --json` saiu com código 0 e confirmou 1920 × 1080,
H.264, AAC e 9.011.200 bits/s, sem exibir a URL de entrega. O oEmbed e duas
leituras do player separadas por quatro segundos informaram duração de 21 s.
A janela HLS tinha 118 s. A duração informada não determina a identidade de
uma live. O teste sem rede aceitou 19 s no oEmbed e 21 s no player, mantendo
a mesma URL e os mesmos IDs. As gravações a seguir usaram a incorporação.

O [player da live](https://rumble.com/embed/v1essrt/) anunciou quatro variantes
HLS. Duas tinham 1920 × 1080. A CLI selecionou a maior taxa de pico,
**9.011.200 bits/s**, acima de 6.881.600 bits/s na outra variante de 1080p.
O pedido de 18 segundos produziu 19.200.252 bytes de MPEG-TS em 18,039667 s
de mídia. O FFmpeg decodificou as duas faixas até o fim com `-xerror`.

| Faixa | Duração | Pacotes | Maior desvio entre DTS e duração do pacote anterior |
| --- | ---: | ---: | ---: |
| H.264, 1920 × 1080 | 17,958667 s | 432 | 0,667 ms |
| AAC estéreo, 44,1 kHz | 18,019211 s | 776 | 0,789 ms |

Em cada faixa o ffprobe encontrou tempos de decodificação (DTS) estritamente
crescentes, sem pacotes marcados como corrompidos. Nenhum intervalo divergiu
mais de 1 ms da duração esperada. CLI, ffprobe e FFmpeg saíram com código 0.
O player indicava 30 quadros/s, mas a média medida foi 24. A CLI omite a
taxa de quadros da live.

A janela inicial já continha o trecho. A transferência levou 5,878 s.

### Atualização da janela

Duas leituras independentes com HTTP 200 encontraram 59 segmentos de 2 s
na variante de 9.011.200 bits/s. A janela totalizava **118 segundos**.
Após seis segundos de espera, a sequência inicial avançou três posições.
Os 56 segmentos em comum coincidiram por endereço, duração e ordem.
Nenhuma das janelas continha um marcador `#EXT-X-DISCONTINUITY` entre segmentos.
O contador `#EXT-X-DISCONTINUITY-SEQUENCE` isolado não marca uma interrupção.

Na primeira tentativa de gravar 124 s a conexão com o player expirou antes da
resposta HTTP. A consulta `formats --json` terminou com `RUMBLE_REQUEST_FAILED`
e código 6, sem exibir endereços. Em nova coleta, o player e os manifestos
responderam com HTTP 200. A janela avançou oito posições entre as duas leituras
independentes. Os 51 segmentos em comum mantiveram endereço, duração e ordem.

### Pausa e retomada da live pública antes da correção

**A retomada perdeu os primeiros 4 s já gravados.** A fila conservou o mesmo
identificador ao passar de `Downloading` para `Paused`, voltar a `Downloading`
e chegar a `Completed`. A pausa durou 5,056 s. A CLI saiu com código 0 em
21,442 s, incluindo a pausa. O arquivo final começa dois segmentos depois do
início da gravação. A duração solicitada foi atingida a partir desse novo ponto.

Uma coleta independente da variante de 9.011.200 bits/s obteve 64 segmentos
consecutivos de 2 s, totalizando 135.919.676 bytes. As posições abaixo começam
em 1 no primeiro segmento gravado pela CLI.

| Amostra | Posições na referência | Bytes |
| --- | ---: | ---: |
| Arquivo temporário na pausa | 1 a 5 | 10.594.740 |
| Trecho ausente na saída | 1 e 2 | 4.237.332 |
| Arquivo final | 3 a 64 | 131.682.344 |

Os cinco segmentos iniciais coincidiram byte a byte com o arquivo temporário.
Os 62 segmentos finais coincidiram individualmente, em sequência, sem lacunas
nem duplicação. Três excederam os 59 da janela disponível na retomada.
O SHA-256 do arquivo final e da concatenação independente das posições 3 a 64 foi

`d32fb29040212c18b87088a257b33531e58e8daf558b695139b82404854c4819`

O ffprobe mediu **124,078667 s** de MPEG-TS. O vídeo H.264 de 1920 × 1080 a
24 quadros/s tinha 2.976 pacotes e o áudio AAC estéreo a 44,1 kHz tinha 5.341.
Os DTS cresceram sem recuos ou repetições. Nenhum pacote indicou corrupção
e nenhum intervalo desviou mais de 1 ms da duração esperada. O ffprobe e o
FFmpeg com `-xerror` saíram com código 0, sem erros nas duas faixas.

O [worker](../../crates/savor-core/src/execution.rs) removia o arquivo parcial em
`download_staged_manifest` antes da nova transferência. O [baixador HLS](../../crates/savor-download/src/hls.rs)
iniciava a leitura sem a sequência anterior. A perda também ocorreu no controle
local com janela móvel. Não havia marcador de descontinuidade entre os
segmentos da live.

Para repetir, use uma fila SQLite temporária comum aos processos, um fragmento
por vez e zero retentativas. Inicie `download` com `--format best --live-duration 124`
e colete em paralelo a mesma variante. Após os primeiros fragmentos, confira o
estado com `queue list`, execute `queue pause` e guarde uma cópia do parcial
consolidado. Após cerca de cinco segundos, execute `queue resume` para o mesmo
trabalho. Atualize a referência e alinhe os dois arquivos pelos segmentos
idênticos. Confira também se o arquivo final começa pelo parcial completo.
Recalcule os limites de cinco minutos e 350 MiB se a janela ou a taxa mudar.

### Correção da retomada e prova local

O teste `live_resume_preserves_paused_prefix_once` usa o worker real, uma fila
SQLite em memória e respostas HTTP simuladas. Antes da correção, a pausa guardou
os segmentos 41 a 43, mas a retomada produziu 43 a 47. O teste falhou. Após a
correção, a saída contém **41 a 45**, em ordem e sem repetição. Cada segmento
representa 2 s. Também passou o caso de link HLS direto, que o plano classifica
como vídeo e o manifesto identifica como live.

Ao pausar uma live MPEG-TS simples, o baixador guarda no diretório temporário
a sequência, o tempo acumulado antes do último segmento e resumos BLAKE3,
sem endereços. Na retomada, confere a identidade da variante e baixa novamente
o último segmento para comparar seus bytes. A cópia de trabalho inclui o
parcial verificado e apenas os segmentos seguintes. O limite de duração inclui
o trecho anterior à pausa.

O worker recusou oito situações mantendo o parcial e sem publicar arquivo.
Foram janela sem sobreposição, endereço ou bytes diferentes no segmento comum,
mudança de período, inclusão de mapa de inicialização, novo segmento fora de
MPEG-TS, alteração do codec no plano e parcial adulterado. Esta retomada exige
uma lista de mídia ainda aberta, com segmentos TS inteiros, sem mapa de
inicialização e no mesmo período. O último segmento salvo precisa continuar
disponível para comparação.

Em servidor local, a CLI gravou segmentos sintéticos de 2 s com H.264 a
320 × 180 e 24 quadros/s e AAC estéreo a 44,1 kHz. A janela avançou 4 s.
Nas duas execuções o arquivo começou pelo parcial completo e coincidiu byte
a byte com a referência. CLI, ffprobe e FFmpeg com `-xerror` saíram com código
0. Não houve pacotes corrompidos, recuos de DTS nem desvios acima de 1 ms.

| Pausas | Parciais em bytes | Bytes finais | Duração | Pacotes de vídeo e áudio |
| --- | ---: | ---: | ---: | ---: |
| Uma | 1.033.060 | 1.653.084 | 16,023222 s | 384 e 691 |
| Duas | 1.033.060 e 1.437.636 | 2.077.776 | 20,023222 s | 480 e 863 |

SHA-256 comum à saída com duas pausas e à referência dos dez segmentos

`6e0770e6cdb663ef5f9a64fed8eefca11c4cb0c950f617430b85d35cf06883c3`

Na primeira geração dos segmentos, seis pacotes de vídeo tinham indicação
de corrupção e o FFmpeg falhou, embora a saída coincidisse com a referência.
Os números da tabela usam a origem gerada com
`-segment_format_options mpegts_flags=+initial_discontinuity`, validada antes
da gravação. A marcação pertence ao transporte MPEG-TS. O manifesto permaneceu
no mesmo período.

### Retomada no player público após a correção

Em 16/12/2026, a CLI **preservou os 4 s iniciais que já tinham saído da janela**.
O player público e os manifestos responderam com HTTP 200. Das quatro variantes,
a melhor continuava sendo 1920 × 1080 com pico de 9.011.200 bits/s. A CLI usou
`--format best --live-duration 16`, um fragmento por vez e zero retentativas.

As duas leituras independentes encontraram 59 segmentos de 2 s. A janela
avançou três posições e os 56 segmentos em comum conservaram endereço, duração
e ordem. A gravação começou na segunda posição da primeira leitura. Ao fim da
pausa de 2,427 s, os dois primeiros segmentos gravados estavam fora da janela.
O terceiro, que encerrava o parcial, ainda estava disponível. A fila conservou
o mesmo trabalho nas transições `Downloading`, `Paused`, `Downloading` e `Completed`.

| Verificação | Resultado |
| --- | --- |
| Parcial na pausa | 3 segmentos, 6.359.476 bytes, idênticos ao início da referência |
| Trecho acrescentado | 5 segmentos, 10.593.048 bytes |
| Arquivo final | 8 segmentos, 16.952.524 bytes, 16,033667 s de MPEG-TS |
| Vídeo H.264 | 1920 × 1080 a 24 quadros/s, 384 pacotes, 15,958667 s |
| Áudio AAC | Estéreo a 44,1 kHz, 689 pacotes, 15,998211 s |

O arquivo começou por todos os bytes do parcial. O SHA-256 de cada segmento
coincidiu em ordem com o da coleta independente da melhor variante. Não houve
lacuna nem duplicação. O SHA-256 comum à saída e à concatenação da referência foi

`851057faae3b44a908cf0eda990842bd0dd0ac5d523658dd88a9cc3ac7cb612c`

O ffprobe encontrou DTS estritamente crescentes e nenhum pacote marcado como
corrompido. O maior desvio entre o intervalo de DTS e a duração esperada foi
0,667 ms no vídeo e 0,789 ms no áudio. O FFmpeg decodificou as duas faixas até
o fim com `-xerror`. CLI, comandos da fila, ffprobe e FFmpeg saíram com código 0.
A CLI removeu a área temporária do trabalho. A prova cobre uma pausa com
sobreposição e sem mudança de período.

### Expiração e descontinuidade em servidor local

Para isolar as falhas, um servidor local entregou à CLI um manifesto HLS
direto e dois segmentos sintéticos de 2 s gerados pelo FFmpeg com H.264
320 × 180 a 24 quadros/s e AAC estéreo a 44,1 kHz. A primeira janela continha
o segmento A. A atualização repetia A e acrescentava B após
`#EXT-X-DISCONTINUITY`. O servidor conferiu `Savor/1.0` em todos os pedidos.
O teste exercitou o baixador da CLI, sem usar o player público.
Os resultados a seguir reproduziram o erro antes da correção.

| Resposta simulada | Código da CLI | Resultado |
| --- | ---: | --- |
| B expirado, HTTP 404 | 6 | Um pedido de B, nenhum arquivo final |
| B expirado, HTTP 410 | 6 | Um pedido de B, nenhum arquivo final |
| Atualização do manifesto com HTTP 410 | 0 | Apenas A, 210.560 bytes. A CLI aceitou a captura curta |
| A e B disponíveis, relógios reiniciados em B | 0 | A e B concatenados sem repetição, 419.804 bytes. A duração ficou incorreta |

Com os relógios reiniciados, o ffprobe mediu **2,043344 s** para dois
segmentos de 2 s. Contou 96 pacotes de vídeo e 176 de áudio, com um recuo de
DTS em cada faixa. O FFmpeg com `-xerror` falhou na primeira amostra. Ao marcar
a descontinuidade também no transporte MPEG-TS, o FFmpeg retornou 0, mas os
dois recuos de DTS persistiram. No controle com o segundo segmento deslocado
em 2,05 s, o ffprobe mediu 4,070122 s, sem recuos, e o FFmpeg saiu com 0.

### Correção do reinício dos relógios

O [teste de regressão offline](../../crates/savor-download/tests/hls_live_test.rs)
falhou antes da correção ao medir 2,043344 s. O baixador concatenava os bytes
mesmo quando o segundo trecho voltava ao início da linha do tempo.

Agora o [baixador HLS](../../crates/savor-download/src/hls.rs) acompanha
`discontinuity_sequence` dos segmentos novos entre atualizações. Para uma live
com uma única lista de segmentos `.ts`, sem mapa de inicialização, agrupa os
trechos de cada período e passa seus nomes locais ao demuxer `concat` do FFmpeg.
A operação de remultiplexação usa `-c copy`. O ffprobe confere se a duração
difere em até 250 ms da soma dos `EXTINF` gravados. O baixador compara a
contagem de fluxos e a presença de vídeo e áudio de cada período com a saída
antes de aceitar a junção. O teste também compara o tamanho e o BLAKE3 do
arquivo final com o relatório.

| Verificação local após a correção | Resultado |
| --- | --- |
| Reinício com `#EXT-X-DISCONTINUITY` | CLI 0, 393.296 bytes, 4,066600 s |
| Janela seguinte só com B e contador `#EXT-X-DISCONTINUITY-SEQUENCE:1` | CLI 0, mesmo tamanho e duração |
| Conteúdo comprimido nas duas execuções | SHA-256 de cada um dos 96 pacotes de vídeo e 176 de áudio idêntico ao da origem, na mesma ordem por faixa |
| Relógios e decodificação | DTS estritamente crescentes. FFmpeg com `-xerror` e ffprobe saíram com 0, sem erros |
| Soma declarada de 7 s para os mesmos 4 s de conteúdo | CLI 6, sem arquivo final |
| FFmpeg e ffprobe ausentes durante a junção de períodos | CLI 6, sem arquivo final |
| Fluxo contínuo sem FFmpeg no caminho da CLI | CLI 0, 419.804 bytes idênticos à concatenação direta, 4,070122 s |
| Segmento com 404 ou 410 | CLI 6, um pedido do segmento, sem arquivo final |
| Atualização do manifesto com 404 ou 410 após A | CLI 0, apenas os 210.560 bytes de A |
| Apenas áudio, dois períodos e encerramento do manifesto com 404 | CLI 0, 3,970589 s e 176 pacotes de áudio |
| Apenas vídeo, dois períodos e encerramento do manifesto com 410 | CLI 0, 4 s e 96 pacotes de vídeo |

O maior intervalo de DTS foi de 85,011 ms no vídeo e 23,234 ms no áudio.
A duração inclui o alinhamento dos períodos pela extensão real das faixas.
A igualdade dos pacotes vale para as amostras locais. Os bytes do contêiner
MPEG-TS mudaram. Não houve nova consulta ao player nesta correção.

### Primeira janela vazia e interrupção durante a junção

A [regressão de janela vazia](../../crates/savor-download/tests/hls_live_test.rs)
passou na bateria e isoladamente, com código 0 nas duas execuções. O teste
simula uma primeira janela sem segmentos. As duas atualizações seguintes
entregam um segmento cada, nos períodos 7 e 8. O manifesto termina com 410.
O baixador reconhece o MPEG-TS pelo primeiro segmento recebido.

| Condição simulada durante a junção | Resultado verificado |
| --- | --- |
| A origem tem três fluxos no primeiro período e a saída tem dois | Erro `HLS_DISCONTINUITY_FAILED`, sem promover a saída |
| Pausa durante a remultiplexação | Erro `Paused`, sem promover a saída |
| Parada graciosa durante a remultiplexação | Saída de 376 bytes disponível na área temporária |

Nos três casos, os dois fragmentos originais permaneceram na área temporária.
Esse teste usa respostas HTTP e processamento de mídia simulados. A regressão
de duração com FFmpeg e ffprobe locais também passou na mesma bateria.
O teste de retomada com janela móvel verificou que a nova janela não reutiliza
um segmento antigo no lugar de outro. A recuperação de segmentos expirados
que ainda não tinham sido gravados continua sem prova.

## Integração e privacidade

Após as correções de descontinuidade, passaram **67 testes offline** com código 0
e nenhuma falha. Foram 14 do extrator, três de integração da CLI e 50 de HLS.
A contagem inclui a regressão de janela vazia e os 66 testes anteriores.
Os dois canários públicos ficaram fora da execução.

Após corrigir a retomada, passaram **98 testes focados**, com código 0 e sem
acesso externo. Foram os mesmos 67, mais 15 de transferência direta, 11 do
worker e seus arquivos temporários e cinco de download pela CLI com servidor
local. Os cinco cobrem repetição após 503, HLS em TS e fMP4, DASH e áudio DASH.

Na etapa do oEmbed passaram **24 testes focados** com código 0. Foram 19 do
extrator, dois do binário e três de integração da CLI. Os dois canários de rede
ficaram de fora. Antes dos ajustes falharam os testes de duração variável em
live, de `src` no título e de saída 5 para desafio confirmado. A bateria também
recusou troca de mídia, iframe externo ou duplicado e desafio sem nova tentativa.

Na prova anterior à publicação, o registro local ainda exibia `planned`. Playlists, rotas inválidas, arquivos e manifestos
fora do player foram recusados com saída 2. O teste de transporte simulou um erro
com endereço na mensagem e verificou a remoção do endereço. Um plano com
o endereço removido falhou no worker com `UNRESOLVED_PLAN`. A fila em memória
conservou esse código e uma mensagem genérica, sem os detalhes da transferência.
No controle com outro extrator e um domínio de exemplo fora do Rumble, a URL,
o diretório, o modelo de nome e a mensagem original da fila foram preservados.

As saídas de `inspect`, `formats`, `download --dry-run` e `download` foram
conferidas em texto e JSON conforme os modos disponíveis. O título exibido é
genérico. O endereço de entrega e o diretório local ficam ocultos. O comando
`extractor show rumble` informa a URL pública fixa do canário.

## Como repetir

Com FFmpeg e ffprobe disponíveis, execute a bateria offline em PowerShell.
`--include-ignored` ativa o teste de MPEG-TS local. Os dois filtros
`--skip` excluem os canários públicos, pois `--offline` limita apenas o Cargo.

```powershell
$env:CARGO_PROFILE_DEV_DEBUG = "0"
$env:CARGO_TARGET_DIR = Join-Path $PWD "target"
$env:CARGO_BUILD_BUILD_DIR = $env:CARGO_TARGET_DIR
$env:CARGO_INCREMENTAL = "0"
cargo test -j 2 --offline --locked -p savor-download -p savor-cli -p savor-testkit `
    --test rumble_cli --test rumble_extractor_test --test hls_live_test `
    --test hls_audit_fixes_test --test hls_discontinuity_and_alternate_media_test `
    --test hls_resumption_and_concurrency_test --test hls_retry_test `
    --test hls_vod_download_test --test direct_pipeline_integration_test `
    --test direct_audit_fixes_test -- --include-ignored --skip rumble_public_live `
    --skip rumble_public_mp4 --test-threads=2
cargo test -j 2 --offline --locked -p savor-core --lib -- `
    execution::download_processor_config_tests:: execution::staging_tests:: --test-threads=2
cargo test -j 2 --offline --locked -p savor-cli --test cli_tests -- test_cli_download_ --test-threads=2
cargo test -j 2 --offline --locked -p savor-cli -p savor-testkit --bin savor-cli `
    --test rumble_extractor_test --test rumble_cli -- --test-threads=2
```

### Canários com rede

Os dois canários passaram com saída 0 na etapa inicial, antes dos tempos
de conexão excedidos. Para ativá-los separadamente quando houver acesso público,
use `cargo test -j 2 --offline --locked -p savor-cli --test rumble_cli -- --ignored --test-threads=1`.

O [canário de vídeo](../../crates/savor-cli/tests/rumble_cli.rs) compara
o SHA-256 com a referência direta medida nesta data. Para renovar a referência,
consulte o JSON público do player e baixe apenas o MP4 curto de maior qualidade,
após conferir o tamanho. Calcule o SHA-256 dos bytes originais e compare com
o arquivo da CLI antes de atualizar a referência. Se a oferta da live mudar,
confira o manifesto atual antes de alterar a taxa esperada no teste.

## Limites das duas playlists originais

Em 16/12/2026, uma nova verificação confirmou o desafio nas duas playlists
originais da [ficha](../extractors/rumble.md). Foi feito um único GET anônimo
por endereço, com `Savor/1.0`, sem parâmetros adicionais ou cookies. As duas
consultas terminaram nos cabeçalhos, sem redirecionamento, leitura do corpo
ou nova tentativa. A página comum do vídeo não foi consultada nesta verificação.

| Coleção | GET da página original em 16/12/2026 | Consulta anterior ao oEmbed |
| --- | --- | --- |
| Lista curta | HTTP 403, `text/html`, `cf-mitigated: challenge` | HTTP 404, 29 bytes de HTML, sem desafio |
| Lista longa | HTTP 403, `text/html`, `cf-mitigated: challenge` | HTTP 404, 29 bytes de HTML, sem desafio |

A recusa da página precedeu a enumeração dos vídeos. O 404 do oEmbed
refere-se à incorporação da coleção. Nenhum desses resultados permite
concluir que a lista é privada ou que foi removida. A
[ajuda do Rumble](https://rumble.support/en/help/how-to-use-rumbles-my-library-and-playlists)
descreve acesso por link e ordem manual, sem especificar paginação anônima.

O [cliente do MyVideoArchive](https://github.com/gordon-matt/MyVideoArchive/blob/92a94a8ac8b037b4770bb7a0693cc246163f6bfe/MyVideoArchive/Infrastructure/ServiceCollectionExtensions.cs#L296-L328)
faz requisições HTTP com cabeçalhos que imitam um navegador. Ele inicia com
um `CookieContainer` vazio e pode reutilizar cookies recebidos durante o
acesso, sem importar uma sessão do navegador. A leitura do código não
comprova que o servidor aceite esse cliente nas duas listas, nem que exija
login. O Savor usa `Savor/1.0` sem cookies.

Para cada URL original, `download --format best --json` terminou
localmente com `RUMBLE_UNSUPPORTED_URL`, código 2 e nenhum arquivo, antes
de solicitar a página. Um vídeo individual com título e duração coincidentes
não confirma que ele ainda pertença à lista. Permanecem sem prova o total, a ordem, as
lacunas, a paginação até o fim e a qualidade por item.
