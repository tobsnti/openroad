## Summary

<!-- What does this change do, and why? Link the ticket: Closes #NN / Part of EP-XX. -->

## Evidence

<!-- How do you know it is correct? File paths, packet_dump lines (redacted),
     corpus-probe hit rates, docs/formats or docs/net-*.md citations, screenshots
     of the relevant scene where visual. -->

## Gate and data

<!-- Quote the output, do not claim it. -->

- `Tor: make gate full <seconds> gruen` + the quoted output of its parts
- Data touched, or a data/DB/corpus run as the evidence? Add the stamp line from
  `python3 scripts/stamp.py --manifest <path>/manifest.json --pk2 <hex> --tests <prefix>:<ran>/<listed>`
  (`cargo run -p tools --bin data_manifest -- <data folder>` writes the manifest,
  `-- --pk2 <PK2 folder>` prints the PK2 stamp). Without it a data-dependent test does not count.
- New feature or a move: `Beruehrung: Server <n> / Client <m>` or `Umzug: foreign references before/after`

## Definition of Done

- [ ] `make ci` green (fmt, workspace build + warning policy, opcode ledger, address
      ratchet, script tests, supply chain, `cargo test --workspace`)
- [ ] Visual/gameplay change verified in a scene (`make run <scene>`) — or n/a
- [ ] Docs updated where behavior/formats/protocol changed (`docs/`, `docs/formats/`, `docs/net-*.md`)
- [ ] No SRO assets added, linked, or committed; no credentials in dumps/docs
- [ ] External source used? Cite it and its license class (`CONTRIBUTING.md` / `AGENTS.md`)
