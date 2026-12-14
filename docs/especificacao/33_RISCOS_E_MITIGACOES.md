# Riscos e Mitigações

| Risco | Impacto | Mitigação |
|---|---|---|
| Sites mudam frequentemente | Alto | fixtures, canaries, extractors isolados |
| Escopo de 100 sites explode | Alto | gates, fases e uma spec por site |
| Corrupção em retomada | Alto | checkpoints + identidade remota + hash |
| Cookies vazam | Crítico | scoping, redaction e testes de segurança |
| JS malicioso | Crítico | sandbox sem capacidades e limites |
| Plugin malicioso | Crítico | WASM, capabilities e assinatura |
| FFmpeg injection | Crítico | args sem shell e paths validados |
| SQLite contention | Médio | WAL, transações curtas e scheduler único |
| Diferenças de filesystem | Médio | adapter e matriz multiplataforma |
| Dependência de crates instáveis | Médio | abstrações, lockfile e ADR |
| Bloqueios/rate limits | Alto | backoff, rate limit e health transparente |
| Expectativa de bypass DRM | Alto | política explícita de não contorno |
| Manutenção insuficiente | Alto | contribuição, ownership por extractor |

## Revisão

Atualizar a cada fase principal e antes de beta/1.0. Risco novo bloqueante deve entrar no STATUS.
