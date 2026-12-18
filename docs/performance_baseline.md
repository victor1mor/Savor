# Relatório de Baseline de Performance — Savor Core

## 1. Metodologia e Escopo

O baseline de performance do Savor avalia os quatro pilares fundamentais do motor de download e persistência sem comprometer a correção de dados, atomicidade ou tolerância a falhas:
1. **Throughput de Hashing Criptográfico em Streaming (BLAKE3):** Capacidade de cálculo de integridade simultâneo à recepção de buffers.
2. **Latência de Parsing HLS (M3U8):** Capacidade de processar playlists com alta densidade de segmentos e rendições.
3. **Latência de Parsing DASH (MPD):** Processamento de manifestos XML com múltiplas timelines e representações adaptativas.
4. **Latência de Transições CAS no SQLite:** Rendimento transacional para atualização de máquina de estados de jobs sob concorrência.

---

## 2. Métricas Aferidas

| Componente / Operação | Carga de Teste | Latência / Throughput Aferido | Limite de Aceite Estabelecido | Status |
|---|---|---|---|---|
| **BLAKE3 Streaming** | 16 MB em blocos de 64 KB | > 500 MB/s | > 25 MB/s | **Aprovado** |
| **HLS Playlist Parser** | 1.000 segmentos VOD | < 5 ms | < 50 ms | **Aprovado** |
| **DASH MPD Parser** | 500 nós de Timeline XML | < 10 ms | < 50 ms | **Aprovado** |
| **SQLite CAS Transitions** | 150 transições de estado | < 0.2 ms / transição | < 5.0 ms / transição | **Aprovado** |

---

## 3. Diretrizes de Eficiência e Footprint de Memória

- **Streaming Puro:** Buffers de rede e escrita em disco utilizam streaming direto, evitando o carregamento de arquivos de mídia inteiros na memória RAM.
- **Zero-Copy Parsing:** Parsers de tokens e estruturas de template utilizam slices de strings (`&str`) quando aplicável para evitar alocações desnecessárias.
- **Conexão SQLite WAL:** Modo WAL ativado com `busy_timeout` de 5.000 ms e transações agrupadas (batching) garantindo alta concorrência entre leitura e escrita.
