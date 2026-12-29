# Saving JTD copies

The development build can write variable-length Unicode text and reopen the
result in rjtd. **Keep the original.** We checked selected outputs in
Ichitaro Viewer 32.0 on Windows. Full Ichitaro editing, repair prompts,
pagination and a second native save remain unverified.
These APIs are experimental and were added after version 0.0.3.

## How to interpret support

The writer uses record layouts observed in JTD files. A new document
combines those layouts into a small container. The container, the choice
of values and the combination of records are implementation decisions.
Reopening in rjtd checks consistency. It cannot establish how Ichitaro
will paginate, repair or re-save a document. The minimum set of streams
required by Ichitaro remains unknown. In particular, a successful read
of a document containing only `/DocumentText` does not establish that
native applications accept it.

New files identify the JTD class and include a native segment directory.
When the writer creates view settings it binds the default face to a real
entry in the font table. The viewer can open a file with an unresolved
default yet draw multiple characters at the same position. Check the
rendered words as well as the opening dialog. See the
[viewer comparisons](research/jtd-write-boundaries.md#windows-viewer-comparisons).

For an existing JTD, an unchanged save still returns the exact input.
An edited copy from the first Nihime writer can gain the missing class,
segment directory, default font and terminated settings. The source must
match the compact view and measured line layout, with an unresolved default
font, an empty class ID, no segment directory and only known root entries.
The writer retains the original text formatting IDs and adds a font entry
only if needed. This path does not repair arbitrary damaged JTD files.

An operation can preserve an existing record without knowing how to
create it. Unmapped controls and streams stay with the original. A
requested change that would discard an unknown property fails. There is
no private editing stream or fallback that silently flattens the draft.
See the [development record](research/jtd-write-boundaries.md) for the
excluded operations and the evidence needed to reconsider them.

## Try it locally

Run `cargo build --locked -p rjtd-cli` from the Rust workspace. The examples
use the resulting `target/debug/rjtd` executable.

```sh
printf '東京😀\n서울' > body.txt
target/debug/rjtd save-jtd --new body.txt -o original.jtd
target/debug/rjtd text-map original.jtd
target/debug/rjtd save-jtd original.jtd --replace 16 '東京' '京都と大阪' --replace 18 '😀' '' -o edited.jtd
target/debug/rjtd cat edited.jtd
```

This produces two lines, `京都と大阪` and `서울`. To edit a complete body,
start with `rjtd cat source.jtd > body.txt`, edit the UTF-8 text, then run
`rjtd save-jtd source.jtd --text body.txt -o copy.jtd`. The CLI strips an
initial UTF-8 BOM and normalizes CRLF and CR to LF. A final LF is real
document content. Paragraph-based `export --format text` adds line endings
and can give a different result.

- Choose an unused output path with the same extension as the input
  (`.jtd`, `.jtt` or `.jttc`). The CLI writes and syncs a temporary sibling,
  then links it to the destination exclusively. A filesystem without hard
  links cannot publish a copy this way. Existing files are never replaced.
- `--new` makes a minimal CFB with a single named `/DocumentText` stream.
  The CLI leaves this file without auxiliary styles or page data. Rust
  clients can add a page setup and an explicit measured line plan.
- `--replace` takes the starting **physical UTF-16 unit** in the original
  `/DocumentText` stream, expected text and replacement. The third column
  of `text-map` gives the start of a run. The example starts at 16 because
  its header occupies 32 bytes. Offsets differ across storage profiles.
  A supplementary character occupies two units. Use an empty expected
  string for insertion or an empty replacement for deletion.
- Pass multiple edits in increasing original coordinates without overlap.
  Reopen a saved copy to compute positions for the next operation. A whole
  text change spanning a control, multiple parts or a protected property may
  require separate, individually verified `--replace` operations.

## Choosing a font

```sh
target/debug/rjtd save-jtd original.jtd --font 16 '東京' 'Hiragino Sans' --font 21 '서울' 'Apple SD Gothic Neo' -o fonts.jtd
```

The physical UTF-16 positions refer to the **original.jtd** example above.
Several disjoint ranges may share a family. Use a separate command and
recompute positions after changing text. Each range must be an exact,
nonempty literal within a single named text run. Line breaks, segmented
bodies and indexed parts are unsupported for this operation.

The writer looks up names without regard to case and reuses unambiguous
IDs. It can create a missing `/Font` stream or append a regular record to
a recognized `FontV.01` table. It retains every original entry, skips
unresolved IDs seen in the body and default style, and restores the
previous font at the end of the selection. Unrecognized record layouts
are refused for additions. The regular record uses an observed metadata
profile. Its fields do not establish exact font substitution or metrics.

Only the family name is stored. The writer does not enumerate, install,
embed or verify fonts. The editor or reader resolves the name locally.
A different face or a missing glyph can change the line and page layout.

## Library interfaces

```rust
use rjtd_model::{Document, DocumentTextEdit, parse_document};

fn main() -> rjtd_core::Result<()> {
    let limit = 8 * 1024 * 1024;
    let bytes = Document::create_plain_jtd("東京😀", limit)?;
    let source = parse_document(&bytes)?;
    let copy = source.prepare_original_text_edits(
        &[DocumentTextEdit {
            unit_start: 16,
            expected: "東京",
            replacement: "京都と大阪",
        }],
        limit,
    )?;
    let reopened = parse_document(&copy)?;
    assert_eq!(reopened.plain_text(), "京都と大阪😀\n");
    assert_eq!(source.save_jtd(limit)?, bytes);
    Ok(())
}
```

| Operation | Input and scope |
| --- | --- |
| `Document::save_jtd`, `DocumentCore::save_jtd` | Serialize supported in-memory paragraph changes. With no edits, return the exact original. Unsupported model changes return an error. |
| `Document::create_plain_jtd` | Create a minimal JTD from literal text and LF breaks, including empty paragraphs. |
| `Document::save_jtd_with_text` | Supply the full body as shown by `cat`. Existing control records and validated vertical digits remain protected. |
| `Document::prepare_original_text_edits` | Insert, delete or replace literal ranges, including existing cell text and the complete base or reading of a recognized ruby pair. |
| `Document::prepare_original_character_style` | Set one supported attribute for a literal range in a named body. Choose a face, size in hundredths of a millimetre, existing font ID, RGB or automatic color. The individual face presets replace one another. |
| `Document::prepare_original_font_edits` | Apply an ordered slice of `JtdFontEdit { unit_start, expected, family }` requests and update the font table in the same transaction. |
| `Document::text_font_runs` | Read resolved name ranges from a named text body in physical UTF-16 coordinates. Unresolved names leave gaps. |
| `Document::prepare_original_png_replacement` | With `bitmap-images`, replace a single confirmed direct PNG with decodable PNG data of the same pixel dimensions. Keep the frame and placement. |
| `Document::prepare_original_style_edits`, `text_style_runs` | Apply and inspect multiple literal ranges. Combine family, size, RGB or automatic color with bold, italic, underline and normal, super or subscript. Omitted properties stay unchanged. |
| `Document::prepare_original_control_edits` | Add or remove a reading above or below literal base text, toggle a forced page break or group two ASCII digits for vertical text. Set left, center or right alignment, first and continuing indents, line spacing and space after a paragraph. |
| `Document::prepare_original_fields` | Bind a literal label to an observed HTTP(S) or page-number cache. Match the previous record exactly before changing a binding. The caller supplies the visible text. No field evaluation takes place. |
| `Document::prepare_original_page_setup` | Set the oriented sheet size, four margins and horizontal or vertical writing for a single modern page setup. Keep unrelated printer and view data. |
| `Document::prepare_original_running_text` | Save plain headers, footers, facing-page variants, cover suppression and the page-number switch in matching header and view profiles. |
| `Document::prepare_original_footnote` | Bind a literal `*1` or revise the only matching linked note. The marker position addresses its first visible character. |
| `Document::prepare_original_pictures` | With `bitmap-images`, supply the complete ordered frame list. Insert PNG or JPEG content, resize an existing matched frame or choose inline, front or wrapped placement. New embeddings omit the source file path. |
| `Document::create_jtd_with_tables`, `prepare_original_table_layout` | Create a named body with tab-separated cells and LF-separated rows. Rebuild eligible grids and line records together. A vertical continuation requires an empty covered cell. Each cell spans one column. Within a cell U+2028 in the API denotes a continuation line. |
| `JtdControlEdit::TableRow` | Set or clear a fixed line pitch on a recognized data row. This controls line spacing inside a row. It does not set a minimum row height. |
| `Document::prepare_original_table_paints` | Apply a uniform pen per grid and matching visible sides at shared cell boundaries. An absent entry preserves that table's paint. |
| `Document::prepare_original_line_layout`, `checked_line_layout` | Write or validate positions from a layout engine. Rebuild line, page and paper marks together, including additional fixed-size page records. |
| `JtdDocument.saveJtd()` | Return edited bytes as a `Uint8Array` in a freshly built WebAssembly SDK. The caller handles file storage. |

The explicit original-source operations use the immutable input archive.
They do not fold in other unsaved model changes. For a sequence of text,
style and picture operations, parse each returned copy before applying the
next step. Pass the final size limit in bytes. The model checks the source
and any decompressed container against the limit. Parsing, verification and
temporary copies need additional memory. The separate
[fixed-size byte patch](research/source-text-patching.md) remains available
when exact physical change ranges are required.

### Saving a formatted document

Use the Rust methods above for rich edits. The CLI and the JavaScript
`saveJtd()` entry point expose a smaller set of operations. Start from a
literal or tabular body. Set the sheet before calculating line breaks.
Read the new physical positions after every change that inserts records.
For example, adding ruby changes the positions of both the base and the
following text. Apply styles only to the verified visible spans.

Supply the final line plan after resolving fonts and measuring content.
The first line and the first line of every later page must set
`page_start`. Include empty paragraphs and mandatory breaks. For grids use
each row's boundary and data start followed by the grid footer from
`editable_table_sources()`. Preserve an existing document if it has an
unrecognized control or page profile. The renderer uses the recorded
breaks and estimates advances, row heights and cell positions. Substituted
fonts, floating objects and different print engines can change the result.

## What the writer checks

- Match original text, UTF-16 boundaries, ordered ranges, supported
  allocations and style coverage. Rebuild named `TextV.01` or indexed
  `QLSTV.01` parts, their lengths and block records. A disjoint indexed
  body can be reordered only when the directory accounts for every block,
  the body is entirely literal, and each edit has a single original extent.
  Retain untouched properties. A prefix insertion inherits the first style.
  An interior insertion inherits the style to its left.
- Adjust supported `/LineMark` offsets, recognized resets and literal
  paragraph breaks. For plain text, reapply automatic page starts only
  where fixed-size `/PageMark` rows exactly explain the original flags.
  Preserve unrecognized terminal values. The literal-only operation stays
  within the available page slots. Long edits can leave stale wraps.
  Use the separate measured operation to grow the slot count. Linked fields,
  embedded previews and search caches can remain stale.
- For a paired vertical manuscript with a verified `0x0909` line grid,
  the last reset follows the declared rows. A length change before the
  recovered panel can update that reset to the negative of the new
  `TextV.01` payload length in UTF-16 units plus two, `-(units + 2)`.
  The writer rechecks the column boundaries, breaks and available space.
  It rejects an overfull column or a length change that alters the recovered
  panel. Unrecognized tails retain their original bytes.
- Require complete, disjoint CFB stream allocations. Resize in a private
  copy, including mini-stream transitions, and compare every unrelated
  logical stream. Reopen the result and verify the edited payload. New
  embedding storages use unrecorded creation and modification times per
  [MS-CFB §2.6.1](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-cfb/60fe8611-66c3-496b-b70d-a504c94c9ace).
  This keeps repeated writes reproducible without resetting timestamps on
  previous storages. Resizing can change sector placement, padding and file size. It does not guarantee
  secure erasure of discarded or cached data.
- For the observed single-member level-1 LH5 `/JSCompDocument` wrapper,
  verify the original checksum and CRC, rewrite the inner CFB, recompress,
  update sizes and checksums, then decompress and compare.

The model refuses to remove an entire indexed part, drop nonzero padding
or reinterpret unrecognized record layouts. Unsupported edits include
arbitrary nested controls, printing-date bindings, horizontal cell spans,
mixed section changes and unverified multi-note links. Split controls, ambiguous positions and unknown
compression wrappers can also prevent a save. The source image path requires
an exact association with the embedding. Keep the input and report any
failure. A flattened body or the unchanged input cannot stand in for an edit.

See the [validation record](../../docs/VALIDATION.md) for the local evidence
and the [native checks](research/source-text-patching.md#native-gates-and-additional-documents)
needed for interoperability claims.
