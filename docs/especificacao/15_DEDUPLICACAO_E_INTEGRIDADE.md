# Deduplicação e Integridade

## Camadas de identidade

1. `platform + extractor namespace + content_id`.
2. URL canônica normalizada.
3. identidade de artefato: conteúdo + papel + qualidade.
4. BLAKE3 do arquivo final.
5. tamanho e assinatura parcial apenas como pré-filtro.

## Política padrão

- mesmo conteúdo e mesma qualidade: ignorar.
- qualidade superior: baixar e registrar nova versão.
- hash igual em identidades diferentes: reutilização opcional via hardlink/reflink, nunca padrão sem verificar filesystem.
- arquivo existente sem registro: importar após verificação ou escolher novo nome conforme política.

## Verificação

- tamanho esperado quando conhecido.
- magic bytes/MIME coerente.
- BLAKE3.
- probe de mídia quando aplicável.
- duração tolerante a pequenas diferenças de container.
- número de segmentos/representations esperado.

## Corrupção

Arquivo corrompido permanece em staging/quarentena; nunca substitui artefato válido. Evento inclui código e evidência não sensível.
