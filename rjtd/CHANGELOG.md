# Changelog

This file records user-visible changes to the OpenJTD Rust workspace.

## 0.0.2 - 2026-12-06

### Document sheets

- Add source-level sheet body and metadata inventory with bounded nested
  DocItemInfo name candidates and selected-body text via `rjtd sheets`.
  Native sheet order and original-path associations remain unresolved.

### Source preservation

- Add experimental equal-length ASCII source text patches for direct uncompressed
  DocumentText: reject stale spans, shared allocations, damaged chains and
  unsupported edits; preserve all bytes outside explicit physical ranges.
  Native application reopening and layout/cache regeneration remain unverified.
- Report invalid CFB chain terminators and bound directory path reconstruction;
  traverse deep sibling/storage trees without recursion, stop DIFAT cycles and
  reject duplicate FAT-sector inventories before expanding the table.

- Retain exact original CFB input and the already decoded compressed inner CFB
  as immutable, shared model evidence, including arbitrary unknown streams and
  directory relationships. Keep interpretation streams and existing exports unchanged.
- Add bounded logical stream recovery by physical directory ID with incomplete
  chain diagnostics, including duplicate, nameless and unreachable entries.
  This preserves load-time originals; serialization of model edits remains unfinished.

### Validation tooling

- Extend mutation checks with a regular-stream CFB seed, generated-seed replay,
  original-source patch invariants, and explicit source-snapshot selection.

- Add a hashed, self-authored synthetic minimum interpretation set with source-only
  assertions, an exact-text optional native tier, and explicit missing/skipped/unsupported reporting.
- Add dependency-free stdin/file malformed-input targets and deterministic mutation
  smoke checks. Coverage-guided fuzzing and native layout fidelity remain separate work.

### Packaging and documentation

- Publish the Rust crates and the browser viewer from the same workspace version.
- Update the locked `pin-project-lite` dependency and refresh the WASM distribution notices.
- Separate the forward roadmap, feature status, validation record, and active
  development tasks; retain complete historical research/backlogs.
- Clarify source interpretation, rendering, and application boundaries and
  keep external implementation references optional.
- Use [OpenJTD/spec](https://github.com/OpenJTD/spec) for shared format RFCs
  and [OpenJTD/corpus](https://github.com/OpenJTD/corpus) for shared public
  fixtures. Remove the duplicate specification, sample, and probe folders and
  retain the English and Japanese implementation research records.
- Write generated sample PDFs to the ignored `rjtd-testdata/pdf-output/` directory.
- Distinguish the completed initial release record from future release preparation;
  version-aware release preflight is implemented and does not publish packages.

Current development scope is in [feature status](../docs/FEATURE-STATUS.md).
The limitations below describe the dated 0.0.1 release, not every later checkout.

## 0.0.1 - 2026-07-14

### Added

- Initial crates.io releases for `rjtd-core`, `rjtd-model`,
  `rjtd-export`, `rjtd-cli`, and `rjtd-wasm` under Apache-2.0.
- Low-level CFB and JTD-family stream parsing with evidence-preserving
  diagnostics.
- Experimental document model, text-first rendering, export, CLI, and browser
  binding surfaces.
- Default input, LH5 decompression, and browser canvas resource ceilings for
  untrusted documents.
- Support exercised against observed `.jtd`, `.jtt`, and `.jttc` files.

### Known limitations

- Format coverage is evidence-driven and incomplete across Ichitaro versions.
- Values and output fields marked `decoded: false`, `Candidate`, `Unknown`, or
  `Diagnostic` are not final semantic interpretations.
- Stream, record, embedded-image, and page-level budgets remain incomplete.
- Advanced layout, styles, tables, embedded objects, and editing use
  conservative fallbacks and are not lossless round-trip guarantees.
- All public APIs and command output schemas may change in later 0.0.x
  releases.

`rjtd-testkit` remains an internal workspace crate and is never published.
