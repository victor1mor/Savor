# Dailymotion no Savor 0.4.0

Em 15/12/2026, a CLI no Windows baixou um [vídeo público de demonstração](https://www.dailymotion.com/video/x84sh87) com `Savor/1.0`, sem conta nem navegador.

```powershell
savor-cli download https://www.dailymotion.com/video/x84sh87 -o saida --format best
```

## Qualidade e integridade

A lista principal HLS indicava quatro variantes, nesta ordem.

| Resolução | Taxa anunciada em bits por segundo |
| --- | ---: |
| 1280 × 720 | 2.149.280 |
| 512 × 288 | 460.560 |
| 848 × 480 | 836.280 |
| **1920 × 1080** | **6.221.600** |

Um verificador independente em Rust consultou os metadados públicos do player.
Sem usar o extrator ou o seletor do Savor, escolheu a maior resolução e juntou
os nove segmentos MPEG-TS do CDN na ordem da lista de mídia.

A CLI e o verificador produziram 21.011.444 bytes cada.
Os dois arquivos tiveram o mesmo SHA-256.

```text
d92df0273fbff18ca439c1f196ca7240350b71a7a66b03c1b420791f8268aaea
```

O ffprobe identificou vídeo H.264 em 1920 × 1080, áudio AAC e duração de 25,47 segundos.
O FFmpeg decodificou os dois arquivos até o fim sem erros.
Após o sucesso, a pasta de saída continha um arquivo e nenhuma pasta `.savor-staging`.

## Playlist pública

```powershell
savor-cli download https://www.dailymotion.com/playlist/x30ugd -o saida --format best
```

Em 15/12/2026, a lista pública tinha dois vídeos. A CLI baixou os dois.
O verificador consultou o CDN para cada vídeo e encontrou 288p, 480p e 720p.
A variante de 1280 × 720 tinha a maior resolução e taxa de 2.149.280 bits/s nos dois casos.
O SHA-256 do arquivo de cada vídeo coincidiu com o dos segmentos dessa variante concatenados em ordem.

| Posição | Vídeo | Segmentos | Bytes | SHA-256 da CLI e do CDN |
| --- | --- | ---: | ---: | --- |
| 1 | `x26yi83` | 7 | 19.062.824 | `878f399e4d87f5f1ea05988f1faded8966d3edeb83fde86e9165b8bd117e42c1` |
| 2 | `x26xyup` | 9 | 22.094.700 | `0a088fcddccc0d2f020b110e9be70be2a7794c733fd656f5ad956d75bf100f40` |

Os arquivos MPEG-TS tinham vídeo H.264 e áudio AAC. O FFmpeg decodificou ambos até o fim.
Os testes sem rede verificam a ordem e a recusa de páginas repetidas ou sem progresso.

## Playlists com várias páginas

Em 15/12/2026, a CLI percorreu 11 páginas reais de quatro playlists públicas.
O teste sem rede com 5.001 vídeos chegou ao último item da página 51.
A paginação segue o campo `has_more`, sem um número máximo de páginas.

```powershell
savor-cli download https://www.dailymotion.com/playlist/x1q8v -o saida --format best --concurrency 2 --json
```

Para repetir as outras três listas, troque o ID no fim do link.

| Playlist | Páginas | Anunciados | IDs fornecidos | Baixados | Sem ID |
| --- | ---: | ---: | ---: | ---: | ---: |
| [x1q8v](https://www.dailymotion.com/playlist/x1q8v) | 3 | 249 | 246 | 246 | 3 |
| [x1q8y](https://www.dailymotion.com/playlist/x1q8y) | 3 | 223 | 222 | 222 | 1 |
| [x1q8l](https://www.dailymotion.com/playlist/x1q8l) | 3 | 222 | 220 | 219 | 2 |
| [xsny3](https://www.dailymotion.com/playlist/xsny3) | 2 | 176 | 176 | 176 | 0 |
| **Total** | **11** | **870** | **864** | **863** | **6** |

O site omitiu seis itens, sem identificador, título ou posição.
O motivo da diferença entre o total anunciado e a lista pública é desconhecido.
O vídeo [x2y2e2](https://www.dailymotion.com/video/x2y2e2), na posição 218 da lista pública `x1q8l`,
oferecia uma variante HLS. Os segmentos 15 a 19 de 19 responderam com HTTP 503
também no acesso direto ao CDN. O Savor não publicou um arquivo parcial.

Os quatro comandos iniciais terminaram com código 6 e entregaram 781 arquivos completos.
Depois dos ajustes de recuperação, `inspect --json` confirmou as quatro contagens e os avisos.
A CLI final repetiu individualmente os 83 vídeos que falharam e recuperou 82 deles.
Os totais somam os sucessos por ID, incluindo novas tentativas.

A política `best` selecionou a melhor variante oferecida por vídeo.
O ffprobe encontrou vídeo e áudio nos 863 arquivos. O teste calculou o SHA-256 de cada arquivo.
Em 218 deles, um verificador independente baixou a melhor variante do CDN,
concatenou os segmentos em ordem e obteve o mesmo SHA-256 nos 218 casos.
A amostra incluiu os 201 arquivos com resolução diferente da anunciada ou duração medida
mais curta que a informada, com tolerância de 2,5 segundos ou 2%, o que fosse maior.
O conteúdo das listas e a disponibilidade dos segmentos podem mudar.

## Transmissão ao vivo

```powershell
savor-cli download https://www.dailymotion.com/video/x9rji6o -o saida --format best --live-duration 18
```

A transmissão pública ofereceu até 1920 × 1080 a 7.811.072 bits/s, com áudio separado.
Com FFmpeg, o Savor reuniu as faixas H.264 e AAC em MP4 sem recodificar.
O ffprobe mediu 18 segundos no arquivo de 18.029.810 bytes.

O verificador em Rust baixou simultaneamente as faixas do CDN na maior qualidade.
Quando duas variantes tinham a mesma resolução e taxa, usou a primeira na ordem do manifesto.
O ffprobe calculou o SHA-256 do conteúdo de cada pacote de áudio e vídeo.
Em cada faixa, todos os pacotes da CLI apareceram em sequência no trecho coletado do CDN.
O contêiner MP4 e os horários variam entre gravações.

| Faixa | Pacotes idênticos | SHA-256 da sequência dos hashes binários dos pacotes |
| --- | ---: | --- |
| Vídeo | 900 de 900 | `31d0060621c3cbbed1e53e3c82e349b785d6c45b5999d134d6b94c07259dba02` |
| Áudio | 775 de 775 | `35ea810718616ac0c2c39c7295b30d3880ca858426c6a0395938d8c730566e73` |

Uma segunda gravação com `--live-duration 72` ultrapassou a janela inicial da live.
O ffprobe mediu 72 segundos de vídeo e 71,959 segundos de áudio.
As duas gravações passaram pela decodificação completa e a CLI removeu a área de preparação.

## Como repetir

```powershell
$env:CARGO_PROFILE_DEV_DEBUG = "0"
cargo test --locked -p savor-testkit --test dailymotion_extractor_test
cargo test --workspace --locked -- --ignored dailymotion
```

Os testes ao vivo exigem acesso ao Dailymotion, FFmpeg e ffprobe.
Os vídeos gravados usam os hashes acima. A live precisa estar no ar e oferecer 1080p.
Uma mudança da playlist ou recodificação pelo site exige nova comparação com a origem.

## Cobertura e limites

- A prova ao vivo cobriu uma página de vídeo público gravado com áudio e vídeo juntos no HLS.
- A CLI também resolveu o link curto e a incorporação do mesmo vídeo com `inspect`. Uma rota malformada retornou código 2 e um identificador inexistente retornou código 6.
- Os testes sem rede cobrem link curto, incorporação, escolha entre MP4 e HLS, respostas de erro e recusa de mídia externa. As amostras removem os endereços temporários.
- Os casos de login, remoção, DRM, limite de pedidos e falha do servidor foram simulados. O Savor não acessa conteúdo protegido.
- Não foram provados ao vivo MP4 progressivo, interrupção manual da live, listas com mais de 50 páginas ou disponibilidade em outras regiões. Uma consulta auxiliar em Python recebeu HTTP 403 na lista principal. A CLI e o verificador em Rust concluíram a transferência.
- A leitura segue até a última página informada pelo site. A duração da gravação depende dos segmentos inteiros oferecidos pelo site. Perfis e canais ficam fora do suporte.
