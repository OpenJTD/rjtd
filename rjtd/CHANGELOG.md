# Changelog

This file records user-visible changes to the OpenJTD Rust workspace.

## Unreleased

These changes are on `dev` after [`rjtd-v0.0.3`](https://github.com/OpenJTD/rjtd/tree/rjtd-v0.0.3).
The workspace still uses package version `0.0.3`.

### Experimental JTD copies

- Open new compact files and supported edits of early compact files in
  Ichitaro Viewer 32.0. The writer supplies the JTD class and segment
  directory, resolves the default font and keeps headers and footers
  when switching page numbers off and on.
- Preserve the last panel of a supported vertical manuscript when earlier
  text changes length. Reject changes that would require reflowing it.
  Viewing a document alone leaves the bytes of an unchanged save intact.
- Save variable-length Unicode changes with `rjtd save-jtd`, the model's
  `save_jtd` methods and the WebAssembly SDK's `saveJtd()`. Reopen copies
  in rjtd and check unrelated logical streams. The original stays intact.
- Save font family names with `save-jtd --font` and
  `Document::prepare_original_font_edits`. Read the resolved ranges with
  `Document::text_font_runs`. Existing font records retain their original bytes.
- Use the Rust model for compound styles, paragraph formatting, ruby,
  vertical digit pairs, one linked note, page setup and running text.
  Preserve the saved labels of supported hyperlinks and page-number fields.
- Create checked grids with vertical continuations, cell line breaks, fixed
  row pitch and borders. Reject horizontal spans and manual row heights.
  Add or resize PNG and JPEG frames and apply a caller-measured line and page
  plan. See the
  [save guide](docs/JTD-SAVE.md) for limits and native verification status.

### Reading and export

- Report a supported two-panel sheet in `sheetLayoutCandidate` alongside
  the rendered sheet count and the saved logical page count. Keep section
  boundaries out of the body rows in supported ruled tables.
- Show supported poster graphics and equation snapshots in SVG and page
  layers. Preserve drawing placement when the title text changes. See
  [viewer checks and limits](../docs/VALIDATION.md#saved-sheets-and-viewer-compatibility-2026-12-29).
- Keep checked horizontal lines in named and ordered QLST documents
  even when PageMark is missing. Estimate page placement in that case
  ([#34](https://github.com/OpenJTD/rjtd/issues/34)).
- When lines must be recomputed, use source margins and type sizes for
  supported horizontal bodies. Reserve space for both the ruby base and
  its reading. Move a base intact if it fits a fresh line, and reset the
  width at explicit page breaks. Dividing the reading of a base wider
  than a line remains an estimate
  ([#35](https://github.com/OpenJTD/rjtd/issues/35)).
- Preserve interior blank paragraphs backed by literal text. Recover
  verified two-digit tatechuyoko in `cat` without adding paragraph endings.
  Warn on identified truncation and missing record terminators.
- Separate cells, rows and following prose in Markdown and HTML for
  unambiguous control tables. Escape Markdown syntax across style runs
  and include a uniquely linked footnote once in both formats.
- Check named and indexed horizontal text with `rjtd saved-pagination`.
  Keep saved rows across mixed character widths, supported size changes,
  grouped readings and 16-bit terminal resets. The command reports a
  summary or the first failed check without including document text.

### Rendering and viewer

- Put drawing commands and resources directly on PDF pages so layout
  readers can find selectable text. Preserve clipping and nested graphics.
  Regenerate older PDFs from their source documents to use this change.
- Keep table text between its surrounding paragraphs. Improve wrapping
  of wide Latin text, baseline placement beside images and the position
  of superscripts, small kana and punctuation in their supported profiles.
- Wrap a single linked footnote when the complete note fits below the body
  on a plain horizontal page. The CLI warns if the PDF omits the linked note.
- Share WebAssembly startup across file selections. Ignore late results
  after a newer selection or close, and retry failed startup on the next open.

See the [validation record](../docs/VALIDATION.md) for the tested inputs,
remaining reading-order differences and limits of the layout estimates.

### Documentation

- Consolidate the implementation guides and research records in English.
  The [README](../README.md) keeps a short Japanese guide to opening files
  and extracting text. The viewer's Japanese interface and the shared
  OpenJTD specifications are unchanged.

## 0.0.3 - 2026-12-27

### Text extraction and source ranges

- Read long QLST indexes and follow checked storage references in logical
  order. Recover ruby bases, readings and supplementary characters across
  part boundaries. Reject damaged allocations before scanning unrelated bytes
  for text ([#31](https://github.com/OpenJTD/rjtd/issues/31),
  [#32](https://github.com/OpenJTD/rjtd/issues/32),
  [#33](https://github.com/OpenJTD/rjtd/issues/33)).
- Inspect split tokens with `DocumentTextMap::logical_entries` or
  `rjtd text-map`. The latter prints one row per fragment and shows the
  token preview once. Source edits still require one physical text range.
- Skip framed row headers without treating their metadata as text. Recover
  centered and right-aligned ruby bases, long inline values and the only
  unambiguous nested sheet when the root body is missing.

### Layout and export

- Improve vertical columns, table borders, report pagination and drawing
  placement when saved records corroborate them. Keep fallback layout for
  incomplete evidence.
- Improve ruby wrapping, halfwidth kana measurement in PDF and links to
  footnotes in HTML. Expose the saved logical page count as a candidate
  for comparison with the rendered count.

### Known limits

This is an experimental developer preview. Compare extracted text and output
with the original. Long indexed documents can have different line and page
breaks ([#34](https://github.com/OpenJTD/rjtd/issues/34)). PDF export can
omit readings when a ruby base wraps across lines
([#35](https://github.com/OpenJTD/rjtd/issues/35)).
The split-token and fragmented-storage regressions were checked with
independent synthetic inputs. The private originals were unavailable.

## 0.0.2 - 2026-12-06

The source tag and hosted viewer reached 0.0.2. The five packages on
crates.io remained at 0.0.1.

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
