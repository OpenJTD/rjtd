# CLI Diagnostics

This reference covers selected investigation commands in the development
source tree. Run `cargo run --manifest-path rjtd/Cargo.toml -p rjtd-cli -- --help`
from the repository root for the full current command list. The commands below
assume the `rjtd/` workspace directory. Replace example paths and optional
arguments with your actual permitted inputs.

Outputs are implementation diagnostics, not accepted format semantics.
Bookmark offsets and fixed-bias probes remain undecoded; see
[shared RFCs](https://github.com/OpenJTD/spec#shared-rfcs) and
[implementation records](research/README.md). Current capabilities and test
limits are in [feature status](../../docs/FEATURE-STATUS.md) and
[validation](../../docs/VALIDATION.md).

## Choosing an output

This table describes `dev`, including [changes since 0.0.3](../CHANGELOG.md#unreleased).
Use the arguments in the middle column after `cargo run --locked -p rjtd-cli --`
from the `rjtd/` workspace.

| Goal | Arguments | Result |
| --- | --- | --- |
| Preserve source breaks | `cat document.jtd` | Visible text, including supported pairs of horizontal digits in a vertical line (tatechuyoko). No extra paragraph ending. |
| Read paragraphs | `export document.jtd --format text` | Body text with a newline per paragraph. Includes ruby bases and footnote markers, omits note bodies. |
| Keep a footnote in Markdown | `export document.jtd --format md` | Escapes literal Markdown syntax and appends a uniquely linked note once. |
| Read ruby and follow a note link | `export document.jtd --format html` | Preserves ruby markup and links the marker to an `aside` containing the note. |
| Inspect source evidence | `export document.jtd --format json` | A diagnostic view of the model, including annotations and undecoded data. |
| Render pages | `export document.jtd --format pdf -o output.pdf` | Native PDF built from the model's SVG pages. The output path is required. |

Text formats and JSON write to standard output. Use shell redirection to
save them. The following examples also extract the first page as SVG and
as a JSON layer tree. Page indices start at zero.

```sh
cargo run --locked -p rjtd-cli -- export document.jtd --format md > document.md
cargo run --locked -p rjtd-cli -- page-svg document.jtd 0 > page-1.svg
cargo run --locked -p rjtd-cli -- page-layer-tree document.jtd 0 > page-1.json
```

### Checking saved line and page breaks

```sh
cargo run --locked -p rjtd-cli -- saved-pagination document.jtd
```

This command prints one tab-separated decision from the native line planner.
The result omits the path, document text and reading strings. On successful
inspection, either decision exits with status zero. File and parsing errors
still fail the command.

- `status=accepted` includes `profile`, `rows` and `pages`. For named and
  ordered indexed bodies, `horizontal-0915` uses checked LineMark rows and
  fixed84 PageMark entries. When the PageMark stream is absent,
  `horizontal-0915-estimated-pages` keeps the checked rows and estimates
  page placement from page-start flags, available height and line pitch.
  An invalid PageMark cannot select this profile. `compact` and
  `specialized` use their own rules.
- `status=rejected` includes the first failed check and, when known, a
  zero-based `record` in LineMark. For example, `terminal-reset` means
  the final record failed validation. `ruby-binding` indicates a split or
  mismatched reading group. `page-flag` indicates a disagreement between
  a row and a saved page start.

For horizontal 0915 text, `rows` excludes a final continuation record
that holds only the implicit terminator. An explicit trailing paragraph
break can still produce a blank line. In ordered QLST parts with default
styles, a storage boundary can fall inside a UTF-16 character or ruby
group. A saved line break inside either still fails validation.

The field at byte offset 10 in `/LineMark` remains undecoded. For indexed
text, the planner also accepts an interior row index there when its
page-start flag and the adjacent `/PageMark` ranges agree. The counts at
offsets 6 and 14 and the terminal record must still pass their checks.

The command checks admission to the saved-line planner. For example, a
`missing-line-mark` result can still produce horizontal reflow. In
`page-layer-tree`, `sourceLineBasis` distinguishes
`horizontal-line-mark-estimated-pages` from `horizontal-reflow-candidate`.
Only the former carries a saved `lineMarkRecordIndex`. Compare actual page
breaks and glyph placement with the original application separately.

### Warnings after a successful command

Read standard error separately from the output. A successful conversion can
still produce incomplete text or omit a footnote.

- `cat` and text, Markdown and HTML exports warn on a declared `TextV.01`
  body longer than the available stream or a recognized missing final
  record marker. Keep the source and compare `text-tokens` and `text-map`
  before relying on the recovered ending.
- Text, Markdown and HTML exports warn when the model has figure data and
  no body blocks. Inspect the page or JSON for the available evidence.
- If the CLI warns that a linked footnote was omitted, the PDF has already
  been written. Check Markdown or HTML for the note body. Only a single
  verified note that fits in full on a simple horizontal page can be placed.

## Commands and Diagnostic Meaning

The [document sheet profile](https://github.com/OpenJTD/spec/blob/main/rfc/0008-document-sheets.md)
is available through the source-only model's `Document::document_sheets` and
the CLI's `sheets` command. The list reports observed body and metadata-stream
paths with source-container indices and physical directory IDs. Names and
decimal storage IDs are candidates. The `--text` index is zero-based in the
displayed order and reads the selected named TextV.01 body. The order is by
source container and path. Root-name fields in SheetInfo and original-path
associations in DocItemInfo2 remain raw evidence. The nested DocItemInfo framing
is checked before assigning any names.

With no root body, `cat` accepts a single complete `TextV.01` sheet at
`/ObjectSheets/DocSheet/DOCS_0002/DocumentText` or another canonical decimal
storage ID. `info` reports the selected path. This also applies inside a
supported compressed container. Root styles, layout and notes stay separate.
Several or noncanonical candidates require explicit selection with `sheets`
and `sheets --text`. The model exposes this inventory through
`Document::open_sheet_archive_with_limits` followed by `document_sheets`.
An invalid declared extent fails when read. The reader never joins sheets
through physical fragment recovery.

In `text-tokens`, `truncated-inline` indicates a visible value with a missing
terminator. Its raw map interval ends before the next framing word.

```sh
cargo run -p rjtd-cli -- streams path/to/document.jtd
cargo run -p rjtd-cli -- info path/to/document.jtd
cargo run -p rjtd-cli -- sheets path/to/document.jtd
cargo run -p rjtd-cli -- sheets path/to/document.jtd --text 1
cargo run -p rjtd-cli -- dump-stream path/to/document.jtd /DocumentText
cargo run -p rjtd-cli -- cfb-map path/to/document.jtd
cargo run -p rjtd-cli -- cfb-dir path/to/document.jtd
cargo run -p rjtd-cli -- stream-meta path/to/document.jtd /DocumentText
cargo run -p rjtd-cli -- stream-chain path/to/document.jtd /DocumentText
cargo run -p rjtd-cli -- stream-words path/to/document.jtd /LineMark
cargo run -p rjtd-cli -- stream-word-frequencies path/to/document.jtd /LineMark
cargo run -p rjtd-cli -- line-mark-tags path/to/document.jtd
cargo run -p rjtd-cli -- line-mark-text-context path/to/document.jtd
cargo run -p rjtd-cli -- stream-dwords path/to/document.jtd /PageMark
cargo run -p rjtd-cli -- stream-dword-frequencies path/to/document.jtd /PageMark
cargo run -p rjtd-cli -- stream-text-probe path/to/document.jtd /PageMark
cargo run -p rjtd-cli -- stream-find path/to/document.jtd /PageMark
cargo run -p rjtd-cli -- stream-find-bytes path/to/document.jtd 534f0000
cargo run -p rjtd-cli -- so-records path/to/document.jtd
cargo run -p rjtd-cli -- so-record-clusters path/to/document.jtd
cargo run -p rjtd-cli -- so-record-fields path/to/document.jtd
cargo run -p rjtd-cli -- so-record-geometry path/to/document.jtd
cargo run -p rjtd-cli -- so-record-halves path/to/document.jtd
cargo run -p rjtd-cli -- cat path/to/document.jtd
cargo run -p rjtd-cli -- text-tokens path/to/document.jtd
cargo run -p rjtd-cli -- text-control-context path/to/document.jtd [control-code]
cargo run -p rjtd-cli -- text-control-clusters path/to/document.jtd [control-code]
cargo run -p rjtd-cli -- text-positions path/to/document.jtd
cargo run -p rjtd-cli -- text-position-counts path/to/document.jtd
cargo run -p rjtd-cli -- text-position-count-context path/to/document.jtd
cargo run -p rjtd-cli -- text-position-count-tail-context path/to/document.jtd
cargo run -p rjtd-cli -- text-position-count-clusters path/to/document.jtd
cargo run -p rjtd-cli -- text-position-count-candidates path/to/document.jtd
cargo run -p rjtd-cli -- text-position-count-family path/to/document.jtd
cargo run -p rjtd-cli -- text-position-count-fields path/to/document.jtd
cargo run -p rjtd-cli -- text-position-count-field-deltas path/to/document.jtd
cargo run -p rjtd-cli -- text-position-count-tail-delta-scan path/to/document.jtd
cargo run -p rjtd-cli -- text-position-count-tail-delta-groups path/to/document.jtd
cargo run -p rjtd-cli -- text-position-count-tail-row-deltas path/to/document.jtd
cargo run -p rjtd-cli -- text-position-count-tail-row-context path/to/document.jtd
cargo run -p rjtd-cli -- text-position-count-range-preview path/to/document.jtd
cargo run -p rjtd-cli -- text-position-count-range-boundaries path/to/document.jtd
cargo run -p rjtd-cli -- text-position-count-layout-context path/to/document.jtd
cargo run -p rjtd-cli -- text-position-mark-header path/to/document.jtd
cargo run -p rjtd-cli -- text-position-mark-summary path/to/document.jtd
cargo run -p rjtd-cli -- paper-marks path/to/document.jtd
cargo run -p rjtd-cli -- paper-mark-shape path/to/document.jtd
cargo run -p rjtd-cli -- page-marks path/to/document.jtd
cargo run -p rjtd-cli -- page-mark-shape path/to/document.jtd
cargo run -p rjtd-cli -- text-map path/to/document.jtd
cargo run -p rjtd-cli -- text-position-context path/to/document.jtd
cargo run -p rjtd-cli -- text-position-line-context path/to/document.jtd
cargo run -p rjtd-cli -- text-position-delta-scan path/to/document.jtd
cargo run -p rjtd-cli -- export path/to/document.jtd --format json
cargo run -p rjtd-cli -- export path/to/document.jtd --format md
cargo run -p rjtd-cli -- export path/to/document.jtd --format html
cargo run -p rjtd-cli -- export path/to/document.jtd --format text
cargo run -p rjtd-cli -- export path/to/document.jtd --format pdf -o output.pdf
```

`streams` works on observed `.jtd`, `.jtt`, and `.jttc` CFB samples. It first uses the `cfb` crate and falls back to a narrow lenient FAT reader for malformed CFB files. For `.jttc`, this reports the outer CFB inventory.

`info` reports the detected compound-document shape and key stream sizes.

`cfb-map` reports special CFB sector chains: FAT sector ids, directory chain, mini FAT chain, and the root mini-stream chain. It is useful for detecting malformed files where the root mini-stream chain overlaps the directory chain or other special CFB structures.

`cfb-dir` reports raw CFB directory entries with directory id, object type, size, start sector, left/right/child ids, resolved path, raw name, and name length. It is useful when a suspicious stream needs to be compared with nearby sibling entries or embedded object storages.

`stream-meta` reports CFB directory metadata for one stream, including stream size, start sector, whether the stream is stored in the regular FAT or mini FAT, and the observed mini-stream sizes. This is diagnostic only.

`stream-chain` expands a stream's FAT or miniFAT sector chain, including the chain status, sector ids, and file or mini-stream byte offsets. This is useful when a directory entry may point at stale, foreign, or alternate payload bytes even though its sector chain is structurally complete.

`stream-words`, `stream-word-frequencies`, `stream-dwords`, and `stream-dword-frequencies` inspect any stream as raw big-endian 16-bit or 32-bit values. They are generic reverse-engineering diagnostics and do not imply a record parser.

`line-mark-tags` scans `/LineMark` for the current tag-like `0x1000`, `0x1001`, and `0x1002` words and prints each tag's word index, byte offset, previous four words, and next six words. It is a diagnostic for grouping LineMark records before assigning semantics.

`line-mark-text-context` compares each `/LineMark` tag row with the `/DocumentText` token map. It reports the tag's LineMark byte/unit contexts, whether the immediate next word appears in raw `/DocumentText`, the first raw word hit, and the same surrounding LineMark words printed by `line-mark-tags`.

`stream-text-probe` scans any stream for printable ASCII, UTF-16LE, and UTF-16BE string candidates. It is useful when a stream entry appears to point at stale, foreign, or alternate-encoded payload bytes.

`stream-find` searches for the exact bytes of one stream inside every other readable stream in the same CFB file. It helps trace stale or duplicate stream payloads back to a likely owning stream.

`stream-find-bytes` searches every readable stream for a user-provided hex byte sequence. It is useful for tracing markers such as `SO` (`534f0000`) or coordinate-like field values across object/control streams.

`so-records` scans every readable stream for the observed `SO\0\0` object/control marker and prints the stream path, offset, first little-endian 32-bit fields, and preserved raw bytes. It is diagnostic only.

`so-record-clusters` groups `SO` records by preserved raw bytes and reports counts plus stream-offset locations. It is useful for separating repeated default/control records from singleton geometry-like records before decoding field semantics.

`so-record-fields` expands each `SO` record into little-endian 32-bit fields with signed and low/high 16-bit views. It is useful for comparing coordinate-like values against constants such as `0x00000100` and `0x00000064`.

`so-record-geometry` classifies the first four payload fields after the `SO\0\0` marker as diagnostic geometry candidates. It reports the raw `f1..f4` values, `xyxy` width/height deltas, `xywh` right/bottom sums, and the preserved raw bytes. Class names are deliberately conservative: `geometry-like`, `default-control`, `packed-jseq3-like`, `packed-ffff-preamble`, `packed`, `truncated`, or `unknown`.

`so-record-halves` prints each `SO` payload dword as low/high 16-bit unsigned and signed halves. It is useful for comparing packed SO-like records such as `JSEQ3Contents`, where the current samples repeat the low 16 bits of one packed field in a later dword.

`cat` reads the visible text of the selected body. For supported JTTC files
the reader first expands the `-lh5-` member of `/JSCompDocument`. If no named
body is available, it can recover embedded `SsmgV.01`/`TextV.01` fragments.
Use `info` to identify `cfb-embedded-document-text` recovery.

`text-tokens` reports tab-separated `text`, `inline`, `truncated-inline`,
`skipped-inline` and `control` rows. A `skipped-inline` row can still supply
digits to `cat` when the model verifies the surrounding records and exact
source span. This leaves the token classification intact.

`text-control-context` prints each `/DocumentText` control boundary with its byte/unit range, previous and next map entries, and nearest previous/next control boundary. An optional decimal or hex control code filters the output, for example `0x001c` or `14`. This is diagnostic only and does not assign final control semantics.

`text-control-clusters` groups adjacent `/DocumentText` control boundaries and prints each cluster's entry range, code sequence, byte/unit range, and neighboring map entries. This is diagnostic only and is intended to narrow paragraph/table/object boundary candidates.

`text-positions` prints the initial parsed `MarkV.01` entries from `/DocumentTextPositionTables` as tab-separated `id` and raw offset rows. This is diagnostic only and does not yet drive model generation.

`text-position-counts` prints the observed `TCntV.01` numeric entries from `/DocumentTextPositionTables` as diagnostic rows. The table currently appears as 29-byte records beginning at stream offset `0x0024`.

`text-position-count-context` compares the first two `TCntV.01` fields against the `/DocumentText` token map as both byte offsets and UTF-16 unit offsets. This is diagnostic only; observed samples are mixed and the final coordinate semantics are not decoded yet.

`text-position-count-tail-context` compares the tail `t1/t2` fields against the `/DocumentText` token map as both byte offsets and UTF-16 unit offsets. Current samples show a stronger unit-coordinate signal than byte-coordinate signal, but not a complete rule.

`text-position-count-clusters` groups `TCntV.01` records by their provisional `(start, end)` pair and shows duplicate raw-tail variants. `text-position-count-candidates` prints both `be32@0/4` and shifted `be32@1/5` field candidates; one observed sample uses both candidate families. `text-position-count-family` classifies each record as the current `be0` or `be1-shifted` diagnostic family and prints both candidate offsets plus the remaining raw tail. `text-position-count-fields` expands that tail into `u16be` fields plus any extra trailing byte. `text-position-count-field-deltas` compares the chosen range span with the tail `t1..t2` span and signed deltas without assigning semantic field names. `text-position-count-tail-delta-scan` scans small positive deltas over `t1/t2` as UTF-16 unit offsets to test whether a MarkV-like adjustment improves hits. `text-position-count-tail-delta-groups` summarizes the same scan by `(family,t0,t3,t4,t7)` pattern so that subfamily-specific coordinate behavior can be separated from global offsets. `text-position-count-tail-row-deltas` prints the same score at row granularity with document byte/unit length and chosen/tail spans, which is useful for diagnosing spread-out groups such as `0x0202`. `text-position-count-tail-row-context` adds chosen start/end byte/unit contexts and best-delta tail contexts on the same row. `text-position-count-range-preview` summarizes the `/DocumentText` entries overlapped by the chosen range as byte and UTF-16 unit intervals, including token-kind counts and an escaped text preview. `text-position-count-range-boundaries` adds edge alignment, first/last/previous/next entries, and control-code counts for those same byte and unit intervals. `text-position-count-layout-context` compares the chosen family range against `/LineMark` word/byte offsets and parsed `/PageMark`/`/PaperMark` row/byte offsets.

`paper-marks` prints the observed `/PaperMark` header values and 8-byte `(index, flags)` rows. This is diagnostic only; the row shape is stable in most current local `/PaperMark` streams, but the semantic meaning of the header count values and flags is not decoded yet.

`paper-mark-shape` prints `/PaperMark` stream length, declared CFB size, header values, and fixed 8-byte row candidates. It is a non-failing diagnostic for separating normal `/PaperMark` rows from stale or foreign payload bytes.

`page-marks` prints observed `/PageMark` row families as header values, family name, raw-preserved rows, and any preserved trailing bytes. This is diagnostic only and currently covers fixed 84-byte rows, fixed 84-byte rows with a tail, count-plus-one variable rows, and count-variable rows rather than every local `/PageMark` variant.

`page-mark-shape` prints `/PageMark` stream length, declared CFB size, header values, and candidate row formulas such as fixed 84-byte rows, header-count rows, and 2-byte-trimmed variants. This is a reverse-engineering helper for classifying `/PageMark` variants before broadening the parser.

`text-map` reports byte and UTF-16 ranges, token metadata and matching
`MarkV.01` IDs. A split token occupies one row per physical fragment in
logical order. Only `fragment=1/2` shows the preview for a two-part token.
Physical offsets can decrease between successive rows.

`text-position-context` compares each `MarkV.01` offset against the token map in three ways: raw byte offset, UTF-16 unit offset, and a provisional `unit + 29` probe. `text-position-delta-scan` scores unit deltas `0..64` by unit hits and visible text hits. `text-position-mark-header` prints the raw six bytes between `MarkV.01` and the first entry. `text-position-mark-summary` correlates the Mark header with `/DocumentText`, `/LineMark`, `/PageMark`, and `/PaperMark` metrics. `text-position-line-context` compares the Mark header and entry offsets against `/LineMark` word contexts and nearest tag rows. In the current `a5.jtd` family samples, `unit + 29` often lands on visible heading text, but the delta scan shows it is not unique.

`style-records` prints preserved style stream summaries and record candidates, including family, header candidates, record layout, offsets, codes, payload lengths, and conservative labels. `style-candidates` lists labeled `/TextLayoutStyle` candidates as stable per-document rows for cross-sample correlation. `text-layout-style-records` prints all `/TextLayoutStyle` records with payload digests and previews. `document-view-style-groups` prints `/DocumentViewStyles` group record payload lengths, digests, and short previews. `text-position-style-context` compares `TCntV.01` tail fields against text/page style candidate IDs, record indexes, and `/DocumentViewStyles` group records; `text-position-style-summary` aggregates those hits per tail field; `text-position-count-tail-field-roles` compares tail fields and adjacent pairs against document-text unit/text hits. Parsed `TextRun` values preserve `/DocumentText` byte/UTF-16 source spans, and valid `TCntV.01` entries are preserved as decoded-false `textCountRanges` with byte/unit `documentTextOverlaps` in model JSON and app-core document info. These are reverse-engineering diagnostics, not decoded paragraph style assignments yet.

## How exports use the model

`export` builds a `Document` through the parser. It preserves raw streams,
skipped inline payloads and unknown styles, and recognizes supported
base/reading pairs as `Inline::Ruby`. JTTC source streams come from the
decoded inner container. Recovered embedded text uses `/EmbeddedDocumentText`.

Markdown and HTML separate cells and rows only when the table and visible
runs match exactly. These separators convey reading order without inferring
headers or merged cells. A footnote must link to exactly one matching
marker at the expected source range.

For PDF, `DocumentCore` renders SVG pages and `rjtd-export` writes the
page drawing commands and resources. Re-export older files from the JTD
source to pick up this change. PDF readers can reorder annotations or
skip rotated text in layout mode. Compare with `--format text` when
checking the body and with HTML when checking ruby readings and notes.
See the [PDF comparisons](../../docs/VALIDATION.md#pdf-page-text-and-layout-extraction-2026-12-27).
