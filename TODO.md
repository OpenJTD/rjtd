# Development Tasks

Execution order follows the [roadmap](docs/ROADMAP.md). Current capabilities
and original M1–M6 IDs are in [feature status](docs/FEATURE-STATUS.md);
measurements and limits are in [validation](docs/VALIDATION.md).
The [complete earlier backlog](rjtd/docs/research/legacy-backlog.md) preserves
all completed experiments, open investigations, and counterexamples. An open
historical item remains unresolved unless its own evidence establishes completion.

## Interpretation Core

- [x] Classify mixed source recognition, rendering, and app-state functions.
- [x] Expose source recognition results through the owned model, preserving flow, spans, raw/unknown data, and resource limits.
- [x] Verify parsing/model inspection without font or rendering initialization.

The implementation cleanup uses internal model/source, optional rendering and app
modules; it does not create a separate renderer crate. Source-only consumers and
generated SDK contracts are checked. Public compatibility methods remain after
consumer review. Unknown format/editing research below remains open.

## Reproducible Interpretation Checks

- [x] Select permitted synthetic minimum fixtures using existing test/diagnostic patterns.
- [x] Record authoring path/version, identity, command, revision, expected observations, and counterexamples for the selected set.
- [x] Reproduce selected checks in an isolated source copy; report private, missing, skipped, and unsupported cases separately.
- [x] Verify a private latest-version native text minimum separately: four files, two authored texts, exact independent hashes and source-only model acceptance.
- [ ] Extend the [portable minimum set](rjtd-testdata/INTERPRETATION.md) with permitted native and independent-version evidence; local synthetic reproduction is not independent format confirmation.

## Rendering and Application Boundary

- [x] Separate saved source line/page instructions from computed fallback layout.
- [x] Move font measurement, output units, SVG/page-layer construction, and paint behind the model boundary.
- [x] Review HwpDocument naming, generated bindings, viewer callers, and unused compatibility methods together.
- [x] Preserve source/model behavior, output regressions, and WASM/browser contracts during moves.
- [x] Preserve table order and wrapped footnotes in the [supported layouts](docs/FEATURE-STATUS.md#changes-since-003).
- [x] Expose selectable text in PDF page streams and [compare reader output and rendering](docs/VALIDATION.md#pdf-page-text-and-layout-extraction-2026-12-27).
- [x] Handle file selection during viewer startup, ignore superseded reads and [check retry after failure](docs/VALIDATION.md#development-checks-2026-12-27).

## Evidence and Coverage

- [x] Read the base text of centered and right-aligned ruby (selectors `0x0009` and `0x0011`) when its annotation follows; see [research record 0003](rjtd/docs/research/0003-document-text.md) for the evidence and what stays open.
- [ ] Decode note-area print/placement/separator fields with discriminating source evidence.
- [ ] Resolve Japanese tracking/distribution, bookmark coordinate normalization, and inline-baseline limits.
- [ ] Expand rules to independent documents and versions; preserve historical pagination/orientation counterexamples.
- [x] Skip accepted `0x001c 0x0010` row header records when reading document text, so that their `0x001d` words no longer drop the text after them and their `0x001f` words no longer add characters; see [research record 0003](rjtd/docs/research/0003-document-text.md) for the evidence and what stays open.
- [x] Read long `/DocumentText` bodies whose `QLSTV.01` index takes several storage blocks or ends in a word above 1; see [research record 0003](rjtd/docs/research/0003-document-text.md).
- [x] Recover split inline values, surrogate pairs and fragmented body allocations in checked QLST streams (#31–33). Retain the physical spans in logical order.
- [x] Use consistent saved line and page boundaries in horizontal indexed text (#34) and preserve ruby readings across line and page wraps (#35).
- [ ] Compare the original `lb1-n60000` and two ruby cases with native PDFs if authorized copies become available. See the [validation record](docs/VALIDATION.md).
- [x] Add bounded stdin/file malformed-input targets and deterministic mutation smoke checks without new dependencies.
- [ ] Expand coverage-guided fuzzing, seed diversity, and resource-boundary regressions where justified; bounded smoke results are not exhaustive robustness evidence.

## Editing and Release Preparation

- [x] Retain exact original CFB bytes, including unrecognized streams and directory relationships; expose bounded directory-ID stream recovery separately from selective interpretation streams.
- [x] Add an experimental equal-length ASCII source patch with exact expected bytes, physical allocation checks, and local reparse/unknown-byte preservation tests.
- [x] Add [experimental variable-length JTD copies](rjtd/docs/JTD-SAVE.md) with local save/reopen and unrelated logical stream checks.
- [x] Write and reopen bounded formatted bodies with measured pages, running text, grids and pictures through the Rust model.
- [ ] Verify each supported edit in Ichitaro, including a second save, layout, caches and unknown content.
- [ ] Review rich clipboard, selection, and hit-test support against established JTD semantics.
- [x] Check the exact candidate and dependency versions in [release preflight](rjtd/RELEASING.md#version-aware-preflight).

Use the [documentation ownership index](README.md#documentation) when integrating
new results: current tasks, capability scope, dated evidence and historical
records have separate owners. Shared policy/schema review and repository
migration are outside this local pass.
