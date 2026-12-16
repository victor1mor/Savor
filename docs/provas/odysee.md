# Odysee no Savor 0.6.0

Em 16/12/2026, a CLI no Windows usou `Savor/1.0` sem conta, navegador ou chave de site.
A opção `--format best` selecionou o MP4 original para o vídeo e a variante
HLS de maior resolução com áudio para a transmissão.

## Vídeo original

A CLI baixou um MP4 de 6.182.466 bytes com vídeo H.264 em 1280 × 720 e
áudio AAC estéreo a 44,1 kHz. O SHA-256 coincidiu com o download independente
do CDN. O SHA-384 também coincidiu com o hash de origem fornecido pelo Odysee.
A CLI também confere o SHA-384 antes de entregar o MP4. O teste sem rede
rejeita arquivos truncados e alterações de mesmo tamanho.

`4c05d6c1a4de89d389c4410b370ad005647d72c3367454471ca051c28f69f399`

## Transmissão pública

O manifesto ofereceu 1920 × 1080, 1280 × 720 e 854 × 480.
O Savor começou nos trechos recentes, atualizou a lista e gravou cinco
segmentos consecutivos. A captura inclui trechos anunciados depois da
leitura inicial do manifesto. Para os 12 segundos pedidos, a medição pelos
tempos dos pacotes encontrou 12,000 segundos de vídeo H.264 em 1080p e
12,005 segundos de áudio AAC estéreo a 44,1 kHz.

O arquivo TS tem 6.336.164 bytes. A leitura independente dos mesmos
segmentos na variante de 1080p produziu exatamente os mesmos bytes e SHA-256.

`b5dc160c560070222a825226d8800ce68dcbf38c3062caf5c028e362098c4fcf`

A CLI retornou 0 para o vídeo e a live. O FFmpeg decodificou integralmente
as duas faixas de ambos os arquivos, sem erros. A pasta de preparação não
permaneceu na saída.

## Playlist pública

A CLI inspecionou três coleções públicas e identificou 2, 4 e 7 itens,
respectivamente. A prova de transferência completa usou a coleção de dois
itens, de ID `526dafd3c1717b2c0ce0f7d7c3b3af35f821380f`.

O endereço de reprodução respondeu HTTP 429. A [rota oficial de download](https://github.com/OdyseeTeam/odysee-frontend/blob/master/web/src/routes.js)
entregou os dois originais. Na primeira execução da CLI com essa rota,
o primeiro item falhou e o segundo foi baixado. A nova execução terminou
com código 0, os dois itens em ordem e nenhum diretório de preparação.

| Posição | Dimensões | Bytes | SHA-256 da CLI e do download independente |
| --- | --- | ---: | --- |
| 1 | 1080 × 1080 | 2.382.283 | `6d9ddb8293404924146971f356e6fdc4a82ac8073fb8fa97a2110c4a97a62048` |
| 2 | 1920 × 1080 | 4.162.910 | `719d8d4a8a14f8d470bea59ef100014fb24d01fb30be481af7dd9bbb712ebc0d` |

Os dois MP4 continham H.264 com AAC estéreo a 44,1 kHz. O FFmpeg
decodificou os dois sem erro. O SHA-384 coincidiu com o valor publicado
para cada original. Não houve transferência integral das listas de 4 e 7 itens.

Sem rede, a suíte verificou 5.001 itens em 101 lotes, ordem, duplicatas,
itens privados, páginas repetidas ou ausentes e respostas incompletas.
A API pode retornar itens em ordem diferente da lista. O Savor usa as
posições da coleção e avisa sobre os itens indisponíveis.

## Segunda playlist pública

Uma validação independente usou a coleção `0d70d8690f4d5ad7c91fb029df75d214c6c344a3`.
A primeira publicação falhou na extração em duas execuções. O segundo item
foi baixado apesar da falha. Em uma leitura separada do primeiro arquivo, a
resposta terminou com menos bytes que o tamanho anunciado. Não foi possível
estabelecer se essa divergência causou as duas falhas.

Uma nova execução completa da CLI baixou os dois originais na ordem certa,
sem repetição automática. O FFmpeg decodificou as duas faixas. Os dois
SHA-384 coincidiram com os respectivos hashes publicados.

| Posição | Vídeo H.264 | Áudio AAC estéreo | Bytes | SHA-256 da CLI e do download independente |
| --- | --- | --- | ---: | --- |
| 1 | 1080p, 40 s | 48 kHz | 4.102.754 | `06cba26f38794b14ce611e60210e46b909503608fe496417f3cd285403f3d7d7` |
| 2 | 720p, 11,125 s | 44,1 kHz | 852.723 | `83b9b1be4fddae2aa2cd331d36b75967618a686bff317c2cf6093f1d0babe460` |

## Como repetir

Use o link público de cada modalidade, sem parâmetros pessoais.

```powershell
savor-cli download "<vídeo>" -o video --format best --json
savor-cli download "<playlist>" -o lista --format best --concurrency 1 --json
savor-cli download "<live ativa>" -o live --format best --live-duration 12 --json
```

Para os canários, informe em `SAVOR_ODYSEE_VIDEO_URL` a publicação de oito
segundos com o ID `6850a56ae321dc768bf96e33a87fcf9111c37bb8`.
Informe em `SAVOR_ODYSEE_LIVE_URL` uma transmissão pública ativa com H.264 e
AAC juntos e segmentos de até três segundos. A coleção é identificada no teste.
O computador precisa do ffprobe.

```powershell
$env:CARGO_PROFILE_DEV_DEBUG = "0"
cargo test --locked -p savor-testkit --test odysee_extractor_test
cargo test --workspace --locked -- --ignored odysee
```

## Limites

A última rodada de canários precisou de uma repetição. A consulta de um
vídeo da playlist falhou antes da transferência. Na segunda execução, os
três testes passaram com as mesmas verificações de integridade.

O tratamento específico de limite de pedidos na fila se aplica aos MP4.
Nas lives, o baixador HLS respeita o prazo nas repetições dentro do limite
configurado. Um erro HTTP 429 final pode aparecer como falha de transferência
sem o prazo. O teste `hls_refresh_only_for_rejected_media_urls` confirma
que o programa não tenta trocar o endereço do manifesto nesse caso.

O teste da live comprova continuidade durante a atualização do manifesto.
Não cobre uma interrupção longa nem a retomada após reiniciar o programa.
A captura termina no limite de segmento mais próximo. A resolução real pode
diferir da anunciada pela emissora.

Os testes de recusa de login, mídia protegida e falhas HTTP usam respostas
simuladas. Não foram testados vídeos pagos ou privados reais. O Savor não
abre canais inteiros, listas pessoais, WebRTC, lives com áudio separado ou
mídia protegida. Consulte a [ficha do extrator](../extractors/odysee.md).
