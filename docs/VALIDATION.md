# rjtd Validation Record

This record describes the scope and limits of local checks and CI runs.
See [feature status](FEATURE-STATUS.md), [roadmap](ROADMAP.md), and the
[fixture guide](../rjtd-testdata/README.md).

## Saved sheets and viewer compatibility (2026-12-29)

We compared the combined reader and writer with the preceding reader on
56 local originals. The comparison covered all sheets in documents with
up to six sheets and the first and last sheets in longer documents. It
sampled 108 sheets before the change and 105 after it. SVG or page layers
changed in nine documents. The other 47 retained their sheet counts and
sampled output hashes.

For 41 originals, the rendered count or the number of panels in a checked
sheet layout matched the total previously recorded in Ichitaro Viewer
32.0 on Windows. Twelve originals had no usable viewer result. Three
additional drawing controls completed the set. No new Windows run was
part of this comparison.

| Check | Result |
| --- | --- |
| Tables and cards | Two ruled tables went from three sheets to two. A two-card form went from two sheets to one, matching a separate template. These were the only sheet count changes. |
| Paired sheets | A horizontal guide gained a two-panel candidate while retaining its 11 image groups and identical SVG and page layers. A vertical manuscript kept five panels on three sheets after a length change in each of the first four panels, tested separately. |
| Drawing and equation placement | Replacing a title kept one sheet and 334 drawing commands. Four equation snapshots cleared their labels. Selection and SVG coordinates agreed with page layers within 0.05 CSS px across 491 characters in 32 text runs. The second sheet was unchanged. |
| Posters | Two pairs of documents produced matching SVG and layers within each pair. The checks cover recorded paths and solid fills. EMF+ effects and gradients remain unverified. |
| Preservation | Nineteen unchanged saves reproduced the original bytes. Reversal restored the exact manuscript and drawing inputs. Both passed save, reopen, undo and redo checks. In 126 variants with inconsistent records, the affected layout was declined and the input bytes were retained. |

The equation check uses the original document alone. A separate optional
test for a document and reference PDF expects 39 answer-table intervals.
The unpaired document yielded 30 both before and after this change. The
paired-document expectation remains unverified for this input.

The [Windows viewer comparisons](../rjtd/docs/research/jtd-write-boundaries.md#windows-viewer-comparisons)
cover selected compact outputs, 12 edited copies and page numbering.
The combined writer also passed all 20 opt-in save tests with the controlled
inputs below. Full Ichitaro editing, repair behavior and a second native
save remain unverified.

## Experimental JTD saving (2026-12-28)

These are local results for the [development writer](../rjtd/docs/JTD-SAVE.md).
The inputs were native files already held for testing. No private document,
picture or generated copy is part of the test suite. This earlier run
checked reopening in rjtd only. It did not exercise Ichitaro.

| Check | Observation |
| --- | --- |
| 63 JTD files, one JTT and one JTTC | Inserted Japanese, Korean and a supplementary character at the first literal, saved, reopened and removed the insertion. All 65 restored every logical stream in the document container. For JTTC this comparison used the decompressed inner CFB. |
| Previous macOS arm64 CLI from the 0.0.3 package | Read the edited text in all 65 copies. A separate pass appended text to the final literal in all 65 files, replaced one character in 62 and deleted one in 62. Three drawing samples had only line breaks. The CLI text and physical UTF-16 payloads matched the expected changes. |
| Six additional older JTD files | Five accepted a three-unit insertion. In the sixth, one and six units worked but three would discard nonzero padding and were refused. Every accepted case restored the original DocumentText and LineMark bytes where present. |
| Literal-only automatic page starts | Replaced 90 saved lines with three and with 125. Both restored the original LineMark bytes on reversal. The 170-line case exceeded the recorded page capacity and was rejected. No new page geometry was generated. |
| Compression | The system libarchive reader unpacked the edited LH5 member. The previous CLI read the expected text from both the extracted inner CFB and the JTTC file. |
| Existing structure | Checked selected ruby pairs, literal cell content, character properties and PNG changes in inline, wrap and front placement. Tests reject edits that lose the image association. Existing horizontal and vertical directions were retained. Changing direction also affected edit, view, line, page and paper streams in the native comparison pair. The direct page-setup test below covers only the selected view fields. |
| Measured layout | On a controlled native document the explicit line plan changed 201 rows to two and then 350. The reopened page counts were six, one and eleven. The measurements came from the caller. |
| Page setup and running text | Four native page setups retained trailing style groups during geometry and writing changes. Three running-text files and a plain control retained unrelated settings and the body during a header/footer change. |
| Grids and notes | Seven controlled grids matched the checked row and cell shape. In the two multiline cases the reader reconstructed the continuation and distinguished fixed line pitch from inherited pitch. Applying each unchanged row format returned identical file bytes. A separate native body accepted grid insertion and removal while retaining unrelated logical streams. A single linked note accepted a longer value and restored its auxiliary stream on reversal. |
| Field records | On one controlled document the generated hyperlink and page-number records matched their source ranges byte for byte. Removing and then restoring the page-number binding restored DocumentText. Removing a link with an unmapped hidden property was refused. No printing-date record was generated. |
| Generated documents | Checked combined character properties, readings, a two-digit vertical group, explicit breaks, independent orientation, PNG and JPEG frames, vertical cell continuations, border paint and row positions. The writer rejects horizontal spans. See the [development record](../rjtd/docs/research/jtd-write-boundaries.md) for unverified mappings. |
| Font references | Checked the FontV.01 record profile across 63 local JTD inputs. In the 65-file batch, all 62 files with a printable body literal reopened after applying a new family to the first printable character. Three had no such target. Three focused JTD cases also retained all original entries and restored the adjacent style. New synthetic files exercised missing font tables, supplementary characters, multiple ranges and duplicate-name reuse. In a separate local editor check, all 506 family references (502 installed and four bundled) survived a single 49,152-byte file. Font rendering in Ichitaro remains unverified. |
| Synthetic data | Crossed the CFB mini-stream cutoff in both directions, reordered fragmented literal allocations, checked a 60,000-unit indexed body and rejected stale, overlapping, ambiguous, malformed and over-limit edits. |
| Generated SDK | The local Node contract created, edited, saved and reopened a Unicode document. It also checked unchanged bytes for a native input. No hosted viewer deployment was involved. |

On 2026-12-29 the focused model run passed all 39 save tests, including
the controlled inputs. The 65-file reversal check above exercises the first
literal in each document. It does not exercise every edit on every input.
To repeat the run, set `RJTD_SAVE_FIXTURES` to the controlled input directory
and run this command from the Rust workspace.

```sh
cargo test --offline --locked -p rjtd-model --lib jtd_save:: -- --include-ignored --test-threads=2
```

The [native application checks](../rjtd/docs/research/source-text-patching.md#native-gates-and-additional-documents)
remain open for each operation. In particular, stream identity does not
establish correct page breaks, preview caches or object placement.

## Development checks (2026-12-27)

The [Rust Quality run](https://github.com/OpenJTD/rjtd/actions/runs/52117249692)
for [`e93defb`](https://github.com/OpenJTD/rjtd/commit/e93defb52ef121d074b6b6c30e31bf88d15a0dcc)
passed on Ubuntu. Rust 1.88.0 checked the workspace and the model without
default features. Stable Rust ran the workspace tests, separate model tests
without default features, Clippy, documentation and generated WebAssembly
SDK checks. The workspace test run skipped 32 tests marked `ignored`.

The viewer checks below used a local development build in Chromium.
They are separate from CI and from the [hosted viewer](../openjtd.github.io/README.md#build-and-deployment).

| Check | Result |
| --- | --- |
| Open a file during startup | 15 checks passed at normal speed and 15 with a 400 ms delay on the first WebAssembly response. |
| Return HTTP 503 on the first WebAssembly request | Five checks passed for error display, state reset, retry, latest selection and unhandled exceptions. |
| Compare the text tab with the CLI | All 65 controlled documents matched. The viewer produced SVG for all 83 pages. In 33 table cases, the following text came after the cells. |
| Compare page bounds with 0.0.3 | On 22 pages from 13 synthetic inputs, the number of text elements outside the page fell from 28 to zero. This checks page bounds only. |

## Ruby groups at fallback line boundaries (2026-12-29)

For each [public JTD and Ichitaro PDF pair](https://github.com/OpenJTD/corpus/tree/main/samples/native),
export the original JTD and two local copies. Remove only PageMark from one
copy and both PageMark and LineMark from the other. Reopen each copy before
export. The reference is the PDF for the original JTD. The copies test the
renderer when records are missing. They were not opened in Ichitaro.

| Body characters per line | Ichitaro PDF | Both marks | LineMark only | Neither mark |
| --- | --- | --- | --- | --- |
| `rb15-fit-plain` | 40/40/1 | 40/40/1 | 40/40/1 | 40/40/1 |
| `rb15-half` | 39/40/2 | 39/40/2 | 39/40/2 | 39/40/2 |
| `rb15-over` | 37/38/6 | 37/38/6 | 37/38/6 | 37/38/6 |

Before the change all six copies wrapped at 35/35/11. The nine revised
exports matched the extracted body and reading text on each line. The
maximum differences in glyph origins were below 0.265 pt horizontally
and 0.016 pt vertically. The comparison used characters above the 750 pt
cutoff, excluding the footer.

The [named and indexed controls](../rjtd/crates/rjtd-model/src/tests/native_indexed/reflow.rs)
check page flags, rejected marks, source sizes, adjacent groups, combining
marks, page limits and the distinction between saved and estimated rows.
An indexed 60,000-character body produced 1,500 rows on 38 pages in both
missing-mark cases. [Additional tests](../rjtd/crates/rjtd-model/src/tests/native_plain_pitch.rs)
cover an explicit page break followed by ordinary text and a ruby group.
At a body width of 150 mm the controls fit 40 cells of 3.75 mm and 39
cells of 3.76 mm, both with and without saved rows.

In a separate local check of 65 native inputs, all 83 page SVGs and page
layer JSON outputs matched the build before the reflow change byte for
byte. Plain-text exports were unchanged. Page counts matched the paired
native PDFs. These checks establish stability on that set.

The [issue 35 originals](https://github.com/OpenJTD/rjtd/issues/35#issuecomment-8122905773)
were unavailable. Dividing the reading of a base longer than a whole line
remains a proportional estimate. The controls do not establish general
Japanese punctuation or native page-placement rules.

## PDF page text and layout extraction (2026-12-27)

The native exporter places each page's drawing commands in its content stream
and attaches the corresponding resources to the page. It applies the original
transform and clipping rectangle explicitly. The text is drawn once. Nested
Form XObjects retain `/FormType 1`. Larger content streams use LZW when it
reduces their size.

The initial comparison used 65 controlled documents and 21 synthetic inputs,
including a table followed by body text and a page with a footnote. All 115
pages retained the previous default text extraction, including whitespace,
in pypdf 6.14.2 and PyMuPDF 1.28.0. Word coordinates in PyMuPDF and rendered
pixels in PyMuPDF at 1× and 2× and macOS PDFKit at 1× matched. Total size
increased from 1,330,353 to 1,596,338 bytes.

With `page.extract_text(extraction_mode="layout")`, pypdf previously returned
empty text on all 112 pages containing text. It now reads all 112. After NFKC
normalization and whitespace removal, 99 pages matched default extraction
in both characters and order. On 11 pages the same characters appeared in a
different order. On two vertical pages the reader excluded 92 rotated
characters in total. With `layout_mode_strip_rotated=False`, all character
counts matched on both pages, but the order still differed. Three drawing-only
pages remained empty. This comparison does not establish semantic reading order.

### Vertical text, superscripts and long notes

The follow-up used the same 115 pages with the page-stream change as its
baseline. Five pages changed. The other 110 retained identical pixels in
PyMuPDF at 1× and 2× and macOS PDFKit at 1×.

- Both vertical samples kept all 166 characters in source order in ordinary
  pypdf and PyMuPDF extraction after normalization. Small kana and the stops
  `、。` now use upright cells. The default layout mode retained 133 and
  137 characters, up from 118 and 122. It still skips rotated text, including
  brackets and prolonged sound marks. PDFKit kept the characters but changed
  their extraction order. `cat` recovered the two verified horizontal numbers
  in the second sample without changing source breaks.
- The explicit superscript rise uses an estimated 0.46 em, based on a
  4.80 pt rise at 10.44 pt in the control print. The mixed-style sample
  matched the reference layout extraction in all 42 characters and their
  order. Linked note markers retain the separate half-em rise.
- The 50- and 60-letter wide notes now fit on two lines. The separator and
  both lines must clear the body. The CLI still warns when a linked note
  cannot be placed.

On the 112 text pages, 100 layout results matched ordinary extraction after
NFKC normalization and whitespace removal. Ten differed in order alone.
The two vertical pages excluded 62 rotated characters in total. Including
rotations retained every character there, with different ordering.

## Saved horizontal lines for mixed text (2026-12-29)

The [issue 34 follow-up](https://github.com/OpenJTD/rjtd/issues/34#issuecomment-8122904261)
reports early wraps and extra pages. Its 142 cases were unavailable. These
checks use separate controls. The [row tests](../rjtd/crates/rjtd-model/src/tests/native_indexed.rs)
and [shared cases](../rjtd/crates/rjtd-model/src/tests/native_indexed/shared.rs)
generate their streams in memory.

| Input | Result | Comparison |
| --- | --- | --- |
| Named body, 32,767 visible UTF-16 units | 1,024 rows on 26 pages. The final `7fff 0002` is a checked reset. | Supplied model rows and the earlier synthetic rjtd PDF. |
| Ordered QLST, 40,000 units with three grouped readings and punctuation | 1,250 rows on 32 pages. | Supplied model rows and the earlier synthetic rjtd PDF. |
| Both forms at 32,766–32,768 and 65,533–65,536 units with a reading and paragraph breaks | The first set has 1,024 rows on 26 pages and the second has 2,048 rows on 52 pages. The reset crosses both the sign change and zero. | Synthetic model and source-range assertions. |
| Blank last row with its own page start | A trailing LF preserves the empty row on page two. Missing or inconsistent paragraph flags reject the plan. | Synthetic named and QLST bodies. |
| Three [public controls](https://github.com/OpenJTD/corpus/tree/main/samples/native) | Body lengths 40/40/1, 39/40/2 and 37/38/6. All nine body lines and both readings matched. Maximum horizontal origin difference was 0.27 pt. | Ichitaro PDFs, excluding the footer. Baselines agreed to 0.1 pt. |
| 63 local JTDs, one JTT and one JTTC | All 65 page counts agreed with the native PDFs. Plain text and per-page layer text stayed unchanged across 83 pages. | Text compared against `5c09f38`. This checks text and pagination only. |
| Seven local files whose SVG or layer output changed | All 3,231 non-whitespace body characters matched in page order on nine pages. Maximum absolute origin differences fell from 18.44 to 12.86 pt horizontally and from 1.77 to 0.12 pt vertically. | PyMuPDF extraction between 38 and 753 pt from the top. Both `5c09f38` and the revised build were compared with the same Ichitaro PDFs. |

The saved-row diagnostic reports why a candidate was accepted or rejected
without printing text. The layout still estimates glyph advances. Unrecognized
reading formats, fragmented groups and the reported originals need further
native comparisons. The separate local save suite passed all 39 checks,
including reopening edited copies with rjtd and restoring logical streams.
Opening and resaving those copies in Ichitaro remains unverified.

## Indexed pagination and wrapped ruby (2026-12-27)

The originals reported in [#34](https://github.com/OpenJTD/rjtd/issues/34)
and [#35](https://github.com/OpenJTD/rjtd/issues/35) were unavailable.
The checks below use independent fixtures. See [research record 0003](../rjtd/docs/research/0003-document-text.md)
for the conditions under which the model uses saved rows.

| Check | Result | Limit |
| --- | --- | --- |
| Synthetic 60,000 UTF-16 units in three parts, 127 characters plus LF per complete paragraph, 40 cells and 40 rows per page | Exact extracted body with both builds. The 0.0.3 PDF wrapped at 35 characters and had 62 pages. The revised PDF matched all 1,875 expected rows across 47 pages. | The boundaries come from fixture construction. A continuous 60,000-unit control with 40 cells produced 1,500 rows across 38 pages. |
| Local 90-paragraph control with the same body and saved marks repacked into three QLST parts | Five pages became three. The native reference and the new PDF both had 40, 40 and 10 lines. | The comparison omitted spaces in native PDF text extraction. The revised baselines were 1.2–1.4 pt lower. |
| Three [public ruby controls](https://github.com/OpenJTD/corpus/tree/main/samples/native) repacked into QLST parts | Body line endings and reading placement by line matched the native PDFs. Separate 10.5 pt fallback fixtures rendered `よみがなを` on one line or `よみ` and `がなを` on successive lines, each once. | Native controls keep groups together. The split is an estimate. |
| Unmodified local controls, 63 JTD, one JTT and one JTTC | Extraction and page counts matched 0.0.3. All 65 page counts matched the native PDFs. | This check does not compare individual glyphs or images. |

## Implementation checkpoint (2026-10-18)

Scope: `ca4bdf38faca902df3632e33518cb07049c57914` plus the uncommitted portable
interpretation, original-CFB retention, restricted source-patch and hardening
changes. Checks ran locally in a physical source copy because iCloud reads in
the live checkout stalled; 15 final code/API/script files were hash-matched to
the checkout. This is a local development result, not a new remote CI run or
release. Detailed reports and native inputs remain in ignored private storage.

| Check | Latest result | Evidence boundary |
| --- | --- | --- |
| Core unit tests | 106 passed; 2 private-input tests ignored | Ignored assertions did not run |
| Source-only model / resource-limit integration | 31 / 17 passed | No renderer initialization required |
| Default-feature source-patch tests | 3 passed | Same patch profile in another build configuration; do not add as independent cases |
| Portable interpretation / report-tool regressions | 6 / 9 passed | Synthetic contracts and local reproduction, not independent format acceptance |
| Private native text / baseline JSON | 4 exact text matches / 4 byte-identical exports | Two authored texts in one native application version; no visual comparison |
| Original archives | 5 input/inner CFBs; 62 complete stream snapshots matched | Original preservation, not edited serialization |
| Restricted source-patch candidates | 3 reparsed; one changed file byte each; 40 other streams unchanged | JTTC patch rejected; actual native reopen/save/reopen unverified |
| Deterministic malformed-input smoke | 1,048 cases; 4 seeds; generated CFB replay identical | No failure/timeout observed; not coverage-guided fuzzing |
| Publication quality gates | Full workspace formatting/check/tests and all-target Clippy passed; source-only tests, portable checks and Python reporting regressions passed | Public checkout contains no private native inputs; these checks do not establish native fidelity |

Publication preflight repeated the checks in a separate checkout based on `ed0a8ce`,
containing only the 47 reviewed public files and no private native inputs. The full
workspace reported 547 passed and 31 ignored; tests that return early for absent
local samples do not establish private-input coverage. Source-only model tests
also passed. The successful rerun disabled incremental compilation after the
first full build ran out of temporary disk space; that interrupted attempt is
not counted as a passing check.

The sections below retain their dated scope and counts. Earlier 786-case smoke
runs and smaller unit-test counts describe earlier stages, not the latest total.
The 67-pair/85-page batch is the separate 2026-10-07 historical rendering audit;
the four newly authored text inputs do not extend that visual-validation count.
Current capabilities belong in [feature status](FEATURE-STATUS.md), and pending
native gates in the [source-patch profile](../rjtd/docs/research/source-text-patching.md).

## Input and Revision Scope

The 2026-10-07 controlled local native batch contains 67 original/native-PDF pairs and
85 pages. Its checklist has 69 entries; T04/O07 are deferred. These original
inputs and detailed outputs remain private and were not moved to a public corpus.
The 2026-10-07 source-format audit used checkout `3869c48` with equivalent engine
sources on dev `cce9cb2`. That historical documentation checkpoint did not create a new implementation
or release. Later cleanup checks are recorded separately below.

The current 67-case SVG/layer output was checked against the previously
inspected rendering artifacts. PDF text, page dimensions/counts, bounded source
geometry/paint, source spans, and targeted source-profile regressions were
checked within their respective scopes. Updated bold-text, plain fixed-pitch,
and cell-padding cases use their corrected artifacts. Text extraction order
is distinguished from missing characters; printer image tiles and vector
primitive counts are not assumed to equal model object counts.

## What the Results Establish

The existing source-proven work for this input set is implemented, tested,
and present in the dev implementation. It does not prove every native glyph
position, general editing, arbitrary JTD version, or full format semantics.
The implementation CI recorded at
[run 37505779347](https://github.com/OpenJTD/rjtd/actions/runs/37505779347)
passed quality/MSRV gates with 508 tests passed, zero failed, and 31 ignored.
That is a recorded result for `cce9cb2`, not a CI result for uncommitted docs
or proof that ignored private-input assertions ran.

## Known Divergences

| Scope | Verified or retained | Remaining limitation |
| --- | --- | --- |
| P09 notes/ruby | Source note text/link, marker spans, bounded body/ruby typography and a wrapped fallback with a separator for one linked note on a single plain horizontal page | Printed placement, end mode, gap and baseline fields remain unresolved. Multi-page or overlapping notes are not placed. |
| Japanese plain flow | Source rows, margins, indentation, font sizes and fixed pitch | General tracking and wrapped-line distribution unresolved |
| Bookmarks | Names and original directory/position bytes | Address units/normalization and navigation undecoded; universal +29 bias contradicted |
| O01/O02 images | Source image/frame size, mode and clearance | Inline baseline and exact fallback-font wrap split differ |
| General rendering | Bounded source profiles and preserved evidence | Exact native font/printer metrics and arbitrary variants not proved |
| Editing | Basic body operations and facade methods | Source-preserving mutation/save/reopen and general regeneration unfinished |

Across 22 trusted local JTD and reference PDF pairs, including older
formats, fresh exports matched the page counts and MediaBox dimensions
(within 1 pt per axis) on all 39 pages. This excludes the unverified
`46.pdf` pairing. These checks do not establish text, rule or image placement.

For seven of these pairs, the recorded-row renderer placed 37 embedded
pictures on the expected pages in SVG and the layer tree. This includes
11 single-frame GIFs in two columns. Each requires an unambiguous frame
reference, matching dimensions and a bounded payload. Positions, wrapping
and paint order remain candidates. Vector art and classless objects are
outside this check.

Controlled latest-version results do not resolve historical real-world
pagination/orientation counterexamples. Preserve those experiments and verify
applicability by rule and authoring version. Lack of an isolated contrast limits
field-role proof; it does not prove the format lacks the feature.

## Reproduction and Reporting

Use the [fixture tiers](../rjtd-testdata/README.md#verification-tiers). Report
input identity/provenance, authoring version, command, source revision, executed
assertions, skipped inputs, and divergences. Synthetic bytes prove a parser
contract, imported documents have their own authoring path, and native output
comparisons are scoped experiments. Preserve those distinctions.

Detailed local audit records and source-limit probes remain in the ignored
research workspace. A public checkout must not imply it contains those inputs.
The current quality workflow covers format/check/test/Clippy/docs/WASM/package/
notices/dependency audit/MSRV; fidelity and actual browser runtime require their
own checks. No new native input was created during this document cleanup.

## Interpretation/Rendering Cleanup Checks (2026-10-08)

The optional model `rendering` boundary is now checked separately from the
historical 67-pair format audit above. Current local checks passed: workspace
regressions with `local_` exclusion (483 passed, 0 failed, 17 ignored, 52 filtered),
source-only model tests (43 passed), rendering without bitmap decoding (228 passed,
11 ignored, 24 filtered), both Clippy configurations, workspace/source-only MSRV,
WASM, formatting and warning-free documentation. Source stream/record/image
budgets remain tested without rendering; app page-budget checks retain their
rendering configuration.

An independent consumer verified source-only parsing/candidate queries, the
absence of `DocumentCore` and bitmap dependencies, rendering without bitmaps,
and default rendering. Source model inspection was identical with and without
the renderer for 31 existing native cases. These inputs remain private.
The default output comparison uses 31 cases / 49 pages and the pre-cleanup rjtd
output; it measures behavior preservation, not equality with the original office.
Dynamic printing dates are controlled through the existing exporter API when
comparing PDFs across the midnight boundary.

The model/parser, resource-accounting, app state, snapshot and moved coordination
bodies were compared. No new external dependencies, shared-repository changes or
Windows inputs were introduced. Source candidates retain their bounded profiles
and raw/unknown evidence. WASM naming/API cleanup and subsequent-release
preflight remain separate tasks.

## WASM Naming and Compatibility Review (2026-10-08)

`JtdDocument` is the canonical Rust/viewer name. The Rust `HwpDocument` alias and
generated JS `HwpDocument` constructor are retained. `rjtd.mjs` exports the same
constructor under both names. The generated declarations retain all 266 existing
explicit export names; forwarding bodies are unchanged. No public SDK method was
deleted merely because the repository viewer does not use it.

The generated WASM runtime passed constructor/alias identity, all seven viewer
calls, invalid-input/date errors and retained unsupported-export checks. Seven
existing native JTD/JTT/JTTC cases constructed and rendered all pages. Workspace
checks passed with 485 tests, 0 failures, 17 ignored and 52 filtered. Clippy,
MSRV, WASM, documentation, package and distribution-notice checks passed. CI now
builds and exercises the generated SDK. This does not replace a full browser
session or establish editing/round-trip support. Subsequent-release preflight
remains separate work.

## Cleanup Completion Audit (2026-10-08)

The approved local cleanup covers source/render/app ownership, an independently
buildable source model, JTD wrapper naming/compatibility review, and version-aware
release preflight. Format research and editing fidelity remain the open work in
[TODO](../TODO.md). Shared policy/schema repositories and Windows input creation
were left unchanged.

The final boundary audit found JSON style framing still decoded in the exporter.
`UnknownStyle.record_summary()` now owns that source query; the exporter consumes
the model result and serializes preserved evidence. No container/stream/record
parser is invoked by exporters. Existing 31 native-case JSON outputs remain
byte-identical. Parser/model/resource-accounting and moved coordination bodies
were compared; package versions and Cargo.lock dependency versions are unchanged.

Release preflight now derives target/internal dependency versions, rejects an
already-published exact version, and retains credential-free, locked, dry-run-only
and testkit boundaries. Sixteen offline command-boundary cases passed, and
[CI 37651063553](https://github.com/OpenJTD/rjtd/actions/runs/37651063553) passed on
`89a5b9b`. [CI 37648063000](https://github.com/OpenJTD/rjtd/actions/runs/37648063000)
passed generated SDK verification on `265239c`. Package publication, tag movement,
registry ownership and hosted deployment were not performed.

The source/render boundary uses internal modules/features in the existing model
crate. Retained public compatibility stubs still do not establish editing support.
P09 note-area/separator placement, Japanese tracking, bookmark normalization,
inline baseline and general round trips remain unproven. Native regression counts
above describe rjtd output preservation, not complete original-office equivalence.

## Portable Interpretation and Bounded Mutation Checks (2026-10-18)

The [minimum interpretation guide](../rjtd-testdata/INTERPRETATION.md) now selects
six named source-only assertions: three existing style/query checks and three
portable text/range/retained-source checks. Two self-authored logical stream
fixtures have exact byte recipes and SHA256 identities; the CFB wrapper is
synthetic and does not establish native authoring or application compatibility.

On `ca4bdf38` plus the 2026-10-18 working changes, all six checks passed locally
and in a separate source snapshot containing no private inputs or sibling corpus.
The report labels that snapshot with its exported source identity and test/input
hashes. This is local reproduction, not an independent maintainer's format review.
Nine reporting regressions passed, including stale-success report replacement,
missing/ignored tests, partial
process failures, path escape, missing/corrupted native inputs, imported inputs,
and exact text/line-ending mismatch. No native manifest was supplied to these
portable runs: their native tier is explicitly skipped.

The dependency-free `fuzz_interpretation` example built without default rendering
features. The deterministic runner executed 786 cases: three synthetic seeds,
each with six fixed boundary inputs and 256 mutations (PRNG seed 20261018).
No target assertion failure, process failure, or two-second per-input timeout
occurred. The targets cap input at 128 KiB and cumulative decompressed/stream
bytes at 256 KiB, with additional record/image limits. These bounded smoke
checks are not coverage-guided fuzzing or an exhaustive resource/security proof.

Formatting, source-only all-target Clippy and packaged fixture inclusion passed.
The CI workflow now invokes the reports; no new remote CI run, package release,
or deployment was performed in this local pass. Those initial retention assertions
covered selected source streams and unknown auxiliary bytes. The later original
CFB preservation checks below extend retention separately from interpretation.

## New Private Native Text Minimum (2026-10-18)

Four newly authored files from Ichitaro 2026 trial 0.3.3611 were checked after
explicit permission to transfer these exact files into local private research
storage. They represent two authored texts: a paragraph document saved as JTD,
JTT and JTTC, and a separate whitespace/line-break JTD. These are not four
independent authoring versions or a new public fixture corpus.

All original file sizes/SHA256 values matched after transfer. The current-source
CLI's exact UTF-8 output matched independently supplied hashes computed from the
originally authored strings on Windows: 199 bytes for each paragraph variant and
73 bytes for the whitespace case, LF with no final newline. No whitespace
normalization or expected-hash adjustment was used. The combined report required
both portable and native tiers: six portable checks and all four native text
cases passed. All four also parsed successfully through the bounded source-only
model target without renderer initialization.

The existing default CLI artifacts were iCloud `dataless` placeholders. A fresh
build in a physical temporary `CARGO_TARGET_DIR` completed before the final
current-source native checks; the blocked cached-build attempt is not counted.
Inputs, provenance, exact expected hashes and detailed reports remain ignored
and private. Internal author metadata and redistribution rights are unverified.
No original/PDF bytes were added to tracked fixtures. PDFs and note-area contrasts
were not compared; arbitrary-version, visual, editing and round-trip claims do
not follow from this text minimum.

## Original CFB Preservation (2026-10-18)

The model now retains exact input CFB bytes and the already decoded
`/JSCompDocument` inner CFB as immutable, shared originals. This includes unknown
streams, empty storages, raw directory relationships/metadata, unused sectors,
padding and trailing bytes. Existing selective interpretation `raw_streams` and
exports remain separate. Logical stream recovery uses physical directory IDs,
an explicit payload allocation limit and incomplete-chain status.

Container tests passed (14), including duplicate/nameless/unreachable entries,
mini/regular/empty streams, cyclic/truncated/out-of-range chains, oversized
declarations and exact recovery limits. Source-only model unit tests passed (26),
including separate outer/inner unknown streams and unchanged shared resource
budgets. The default model archive tests passed (3), including body edits and
snapshot restore while sharing unchanged original bytes. Changed Rust files
passed formatting and core/model source-only all-target Clippy. The full-tree
format traversal stalled on iCloud file reads and was stopped; it is not counted
as a successful workspace-wide check.

The four private native files above retained all five original/inner containers.
All 62 logical stream snapshots were complete and byte-equal to the existing
path reader. The updated bounded mutation target also checks original-byte
retention and directory-ID lookup; all 786 deterministic cases passed without
assertion failures or per-input timeouts.

The CLI rebuild and revision probe encountered iCloud reads in the live checkout.
The remaining checks used a physical source copy with hashes of all ten changed
implementation/API files recorded locally. Six portable checks and all four
independent exact-native-text checks passed. All four JSON exports were byte-equal
to the pre-change outputs. Interrupted live-checkout attempts are not counted as
successful checks; these final CLI regressions used the recorded source copy.

The input archive adds one input-sized allocation within `max_input_bytes`;
the inner container is moved without another copy/decompression. Clones share
the originals. Lazy CFB inspection still has parsing overhead beyond the per-read
payload limit. Exact original-byte retention does not prove complete recovery of
arbitrarily damaged logical streams, interpretation of unknown fields, encoding
of model edits, or structure-preserving save/reopen in Ichitaro.

## Restricted Source Patches and CFB Hardening (2026-10-18)

The experimental [source-patch profile](../rjtd/docs/research/source-text-patching.md)
now prepares equal-length ASCII alphanumeric substitutions in one original plain
text event. It maps mini/regular sectors without rewriting CFB allocation or
metadata and rejects stale expectations, invalid spans, shared allocations,
damaged chains, length changes and compressed originals. This is a candidate
preparation API, not serialization of fallback app edits or a native Save claim.

CFB inventories now reconstruct paths iteratively, with aggregate path allocation
bounded to eight times the input size; model loading propagates that limit.
Regressions exercise 20,000 sibling entries, excessive nested path growth and
arithmetic overflow. Free/FAT/DIFAT chain terminators no longer report completion.
The lenient DIFAT reader now stops on repeated sectors despite oversized declared
counts; duplicate FAT sector inventories are rejected before expanding the table.
Invalid sector geometry is rejected before chain arithmetic, including mini-sector
offset overflow on 32-bit targets. Patches explicitly use the dependency's strict
mode rather than the standard reader's permissive metadata repair.

Core unit tests passed (106; two private-input tests ignored). Source-only model
unit tests passed (31), resource-limit regressions passed (17), and all three source-patch tests passed with default
rendering features as well. Core/model source-only all-target Clippy passed.
Four synthetic seeds, including a regular text/unknown-stream CFB, passed 1,048
deterministic boundary/mutation cases. Generated CFB seeds must reproduce exactly;
their generator excludes storage creation timestamps. This remains smoke testing,
not coverage-guided fuzzing or an exhaustive memory/security proof.

Three existing private JTD/JTT inputs produced reparsable local candidates with
exactly one changed file byte each. All 40 non-DocumentText streams across those
files and the directory entries remained identical; the original archives were
unchanged. JTTC patching was explicitly rejected. The six portable assertions and
four exact native-text baseline cases still passed; the four baseline JSON exports
remained byte-identical. All checks used the physical
source copy because of live-checkout iCloud read stalls; changed-source hashes
are recorded with the local report.

Actual Ichitaro reopen/save/reopen is unverified. Exact source/candidate hashes,
one-byte recipes and independent expected text hashes are prepared privately so
the existing native originals can be used for that validation. No new native-authoring evidence,
native round-trip result, package release or deployment is claimed.
