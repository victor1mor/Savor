# Fluxos de Execução

## Download comum

1. validar solicitação e configuração.
2. normalizar URL sem remover parâmetros semanticamente relevantes.
3. escolher extractor pela maior especificidade.
4. executar resolução com orçamento de rede/JS.
5. persistir resposta bruta sanitizada opcionalmente para diagnóstico.
6. aplicar seleção de formato.
7. gerar e persistir plano.
8. criar jobs e artefatos.
9. reservar job por lease.
10. transferir para staging.
11. verificar tamanho, assinatura e hash.
12. executar operações do media backend.
13. mover atomicamente para destino.
14. registrar archive/deduplicação.
15. emitir conclusão.

## Galeria/playlist

O recurso raiz produz itens filhos paginados. O cursor e a página concluída são persistidos. Limites de itens são aplicados antes de criar jobs. Falha em um item não invalida automaticamente os demais.

## Live

- resolver manifest e estado da transmissão.
- aguardar início apenas quando solicitado.
- registrar janela temporal e sequência de fragmentos.
- persistir checkpoint frequente.
- finalizar por sinal do manifest, timeout configurado ou cancelamento.
- remux do arquivo parcial quando possível.

## Pausa/cancelamento

- pausa preserva staging, manifest snapshot e checkpoints.
- cancelamento gracioso preserva ou remove temporários conforme política.
- cancelamento forçado nunca marca archive.

## Recuperação após crash

Na inicialização, jobs com lease vencido retornam a `waiting`. Staging é comparado com checkpoints. Artefatos finais sem commit no banco são reconciliados por journal de commit.

## URL expirada

Downloader solicita `refresh_media_url()` ao extractor quando autorizado pelo contrato. A identidade do formato deve permanecer compatível; se mudar, o job volta a planejamento.
