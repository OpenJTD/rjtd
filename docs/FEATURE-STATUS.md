# rjtd Feature Status

This page covers the `dev` source tree. The [changelog](../rjtd/CHANGELOG.md)
separates the published 0.0.3 preview from [later work](../rjtd/CHANGELOG.md#unreleased).
See [validation](VALIDATION.md) for results on specific inputs and the
[roadmap](ROADMAP.md) and [TODO](../TODO.md) for future work.

## Status Terms

Implemented means a code path exists for its stated profile. Verified requires
a named input set and executed checks. Candidate, diagnostic, fallback,
`decoded:false`, and reference-backed remain limits on interpretation.
Method presence, a generated PDF, or a skipped local test is not fidelity proof.

## Original Milestones

| ID | Area | Current scope | Remaining boundary |
| --- | --- | --- | --- |
| M1 | Container exploration | Observed JTD/JTT/JTTC CFB inventories and bounded malformed-FAT recovery | Not universal container or version coverage |
| M2 | Text extraction | Named and embedded text, ruby base, observed LH5 inner document | General control/paragraph/style semantics remain incomplete |
| M3 | Document model | Source flow/spans, immutable original CFB archives, retained raw/unknown evidence, source-only model and optional rendering/app facade | Experimental [JTD copies](../rjtd/docs/JTD-SAVE.md) for supported edits. Full Ichitaro editing and resaving remain unverified |
| M4 | Exports | Text, Markdown, diagnostic JSON, basic HTML and native PDF | HTML is not full layout; PDF uses bounded source/fallback projections |
| M5 | Format research | Shared RFCs in [OpenJTD/spec](https://github.com/OpenJTD/spec), with evidence and Rust behavior in the local research records | Claim-level evidence and independent review remain required |
| M6 | WASM viewer | Browser-local selection/drop, page navigation, SVG and text | Not a full editor; runtime coverage and deployment availability are separate checks |

## Changes since 0.0.3

| Area | Behavior on `dev` | Limit |
| --- | --- | --- |
| Compact JTD copies | New files include the observed class, segment directory and a resolved default font when view settings are present. Supported edits can upgrade an early compact copy. | [Viewer checks](VALIDATION.md#saved-sheets-and-viewer-compatibility-2026-12-29) cover selected outputs. Other producers' directories are preserved. |
| Paired sheets | Document info reports rendered sheets in `pageCount` and a separate `sheetLayoutCandidate` when saved rows and marks support two panels per sheet. | The candidate has `decoded:false` and is null without matching evidence. The saved logical page count alone cannot determine a layout. |
| Embedded graphics | SVG and page layers can place supported poster paths and equation snapshots from linked frames. Drawing recognition no longer depends on a specific title. | Poster lettering remains graphical. Unsupported records, effects and equation layouts can still use the previous fallback. |
| Saved horizontal text | Named TextV.01 and ordered QLST bodies share 0915 line and fixed84 page checks. With PageMark absent, the renderer can keep checked rows and estimate page placement. [`saved-pagination`](../rjtd/docs/CLI-DIAGNOSTICS.md#checking-saved-line-and-page-breaks) reports the decision. | Glyph positions remain estimates. Conflicting marks, stale edits, broken groups or unsupported styles can force reflow. |
| Horizontal reflow | Supported bodies use the available width, source type sizes and the wider of each ruby base and its half-size reading. A base that fits a fresh line stays together. | Exact native glyph spacing, punctuation rules and the split of an oversized base remain unverified. |
| Ruby and vertical text | Wrapped bases keep their readings. Supported vertical columns keep small kana and Japanese stops upright. `cat` recovers verified two-digit tatechuyoko. | Dividing a group reading is an estimate. Rotated text can disappear from a reader's layout view. |
| Paragraphs and tables | Preserve blank paragraphs bounded by literal text in the same run. Paint supported table cells in source order and separate them from following prose. | Markdown and HTML add separators only for an exact cell match. They do not reconstruct a general table grid. |
| Footnotes | Markdown and HTML retain one uniquely linked note. SVG and PDF wrap it below the body if it fits. | The placement is a fallback for a plain, single-page horizontal document. Printed note geometry remains unknown. |
| Native PDF | Page streams expose selectable text directly. Wide Latin runs, image-adjacent text and superscripts use revised placement estimates. | Page content, reader extraction order and native glyph placement are separate checks. |
| Viewer | Opening a file waits for WebAssembly. A newer selection or close supersedes a pending read. A new selection retries failed initialization. | Updates to `dev` do not deploy the hosted viewer. |

The [CLI guide](../rjtd/docs/CLI-DIAGNOSTICS.md#choosing-an-output) explains
which outputs include annotations and when a command can succeed with a warning.

## Bounded Development Profiles

Source-backed candidates cover paragraph indentation/margins/pitch, font size
and character/font selections; ruled-line text/borders and blank/merged spans;
saved fields, TOC labels/leaders, running regions, paper orientation/cover;
vertical text/tatechuyoko; one PNG frame, simple figure order/fills, saved
JSEQ/GCI equation characters; and JTT/JTTC auxiliary inner streams.

These are bounded rules, not general decoding. Cached numbering/fields/TOC
content does not establish generation or editing. Exact native fonts, glyph
metrics, arbitrary objects/styles, and historical-version behavior remain
limited. See [known divergences](VALIDATION.md#known-divergences).

## Implementation Boundaries

`Document::source_containers()` retains the exact input CFB and any decoded
`/JSCompDocument` inner CFB, including uninterpreted streams, directory metadata,
relationships, padding and trailing bytes. Directory-ID reads distinguish
duplicate, missing or unreachable names and report incomplete sector chains
under an explicit payload limit. Clones and app snapshots share immutable source
bytes. This load-time archive is separate from selective `raw_streams` used by
existing interpretation/output; it does not encode subsequent model edits.

The [experimental JTD writer](../rjtd/docs/JTD-SAVE.md) can resize literal
Unicode ranges in named and indexed bodies, including verified disjoint
literal allocations. It handles selected style runs, line marks and
single-member LH5 wrappers. Rust clients can also write combined character
styles, paragraph settings, ruby, paired vertical digits, a linked note,
stored web-link and page-number labels, plain running text, single-section
page geometry, bounded grids with vertical continuations and matched PNG
or JPEG frames. The [development record](../rjtd/docs/research/jtd-write-boundaries.md)
lists properties that cannot yet be created. A caller-supplied line plan can grow page and paper records.
The CLI publishes new files only. The WebAssembly SDK returns bytes to
its caller. The hosted viewer has no Save operation. General object edits,
automatic native layout and native Ichitaro acceptance remain open.

The equal-length ASCII patch API retains a narrower guarantee about the
physical byte ranges that can change. Resizing preserves unrelated logical
stream content but can change its physical allocation.

`rjtd-core` provides low-level evidence. `rjtd-model` supports source-only
parsing/inspection with `--no-default-features`; optional `rendering` provides
`DocumentCore` and app/rendering state. Defaults retain bitmap rendering.
Bounded source candidate APIs expose raw units, font identity, sections/running
policy and logical row ranges without renderer initialization. `rjtd-export`
provides serialization/PDF. `rjtd-wasm` uses `JtdDocument` with the existing Rust/JS `HwpDocument` compatibility
names. The viewer uses the canonical constructor through `rjtd.mjs`; public
compatibility exports remain after consumer review. See the [model build configurations](../rjtd/crates/rjtd-model/README.md#build-configurations).
