# ltmx index spike results

Corpus: 513 chunks from ~/dev (run 2026-12-22 on hj `develop`)

## Comparison

| query | ltmx top-1 | sqlite top-1 | ltmx us | sqlite us |
| --- | --- | --- | --- | --- |
| SCL-014 typed method enums | HANDOFF.memory-banking.slash.yaml#log-0 | HANDOFF.memory-banking.slash.yaml#log-0 | 3548 | 3090 |
| handoff-detect lazy init manifest-derived names | HANDOFF.atelier.atelier.yaml#log-5 | HANDOFF.atelier.atelier.yaml#log-5 | 3682 | 3472 |
| published obfsck to crates.io | HANDOFF.obfsck.obfsck.yaml#log-0 | HANDOFF.obfsck.obfsck.yaml#log-0 | 3280 | 3239 |

recall@1: ltmx 1.00 sqlite 1.00
recall@3: ltmx 1.00 sqlite 1.00

## Decision

Rule:

- Reuse ltmx if ltmx recall@3 >= sqlite recall@3 AND ltmx glue is <= 150 LOC
  AND ltmx median latency <= 2x sqlite.
- Build in hjlib if sqlite recall@3 > ltmx recall@3 OR ltmx glue > 300 LOC.
- Otherwise keep both arms behind one index port (two adapters).

Applied: **Reuse ltmx.** recall@3 is equal (1.00 = 1.00), the ltmx arm is
54 lines of non-test glue (`src/ltmx_arm.rs:1-54`), and median latency is
~1.1x sqlite (3548 us vs 3239 us), well under the 2x bound.

## Notes

- FTS5 is available in bundled rusqlite (`fts5_is_available` passes), so the
  hjlib arm is viable if the decision is revisited.
- The gold set is only three queries; both arms tied at 1.00. Extend
  `queries.toml` before treating the recall numbers as strong evidence.
- The dense arm uses `HashEmbedder` (deterministic, no Ollama). With a real
  local embedding model the dense contribution would change; the decision
  rule was evaluated on the deterministic setup.
- Plan deviation found while running: `tempfile` had to move from
  `[dev-dependencies]` to `[dependencies]` because `eval::run` uses it in
  non-test code.
