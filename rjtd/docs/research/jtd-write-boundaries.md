# JTD writing boundaries

Development record for the [experimental writer](../JTD-SAVE.md).
The evidence below concerns control files and local reconstruction. A missing
mapping means the current research cannot justify a writer for it. It says
nothing about the capabilities of Ichitaro or other versions of JTD.

## Supported evidence

- A vertical table continuation has a matching interrupted boundary and an
  explicit `00ff` continuation interval. A missing rule can be an ordinary
  border change. A cell line break has another data line and a continuation
  marker. A fixed pitch item can precede the row's `008f` geometry.
- The controlled field document supplies exact cache records for a web
  link and a page number. The value and the argument are distinct. The
  page-number binding survived removal and restoration. A producer-specific
  property prevented removing the original link, so that edit is refused.
- A single note uses the literal `*1`, a matching body record and a linked
  note stream. Vertical grouping uses two ASCII digits per control.
- Images require a verified frame and embedding association. A readable
  image payload alone does not establish its placement.

The [validation record](../../../docs/VALIDATION.md) separates original
inputs, generated examples and checks against an earlier reader. The
[model tests](../../crates/rjtd-model/src/jtd_save/tests.rs) include
`grid_controls_match_native_intervals`,
`fields_reconstruct_the_observed_cache_bytes` and negative preservation
tests. Original files and their text are excluded from this record.

## Deferred mappings

These are research questions only. The default writer and development
builds share the same serialization rules.

| Operation held back | What remains unknown | Smallest useful comparison |
| --- | --- | --- |
| Strikeout, background highlighting, emphasis dots, tracking, split annotations | Property identifiers, payloads, clear values and ranges | One document per property, toggle it on the middle run and clear it again. Include a neighboring run with a different font. |
| Horizontal groups of other lengths or letters | Length and mode fields outside the two-digit vertical record | In otherwise identical vertical paragraphs compare one, two and three digits, then a mixed Latin group. |
| Numbering, bullets, outline levels, justification and distribution | Links between visible labels, paragraph controls and numbering resources. Alignment values beyond left, center and right | Compare a list to the same plain paragraphs, change level and restart once. Isolate each alignment separately. |
| Multi-column pages, column breaks, different paper per section | Ownership of section flags and their page, paper and line records | Compare a two-page document with and without one section break, then change only the second sheet. Check a column break separately. |
| Horizontal or rectangular cell merges | A wide interval or a missing line cannot distinguish a real merge from an ordinary border change | Compare an unmerged 2×2 grid, hidden edge, right merge, rectangular merge and split. Keep the cells empty, then repeat with text. |
| Manual row height, proportional row pitch, table indents, varying pens in one grid | Which geometry, property and line records represent each setting | Change one row or edge at a time against a fixed-pitch control. Check the height again after wrapping. |
| Multiple notes, custom labels and renumbering | Stable identifiers, ordering and offsets after insertion and deletion | Save one and two notes, insert before the first, then remove the middle note. Compare both body and linked data. |
| Editable drawings and multiple images at a shared anchor | Shape geometry, stacking, shared anchor and object identities | Save a single object, move or resize it, then add a second at the same anchor. Check the embedding and placement records together. |
| Printing date, field evaluation, general bookmark and index updates | Arguments, hidden decorations, dependency links and cache refresh rules | Separate changes to the label, target and evaluated value. Compare a fresh native save with an explicit native refresh. |

## Windows viewer comparisons

The following observations apply to the controlled samples and Ichitaro
Viewer 32.0 on Windows. The tests used copies of files and did not examine
the viewer implementation.

- The 158 local JTD files and 65 controlled native JTD files shared root
  class ID `78597001-1d84-11cf-9713-0020afd806f4`. Clearing that ID on
  a working original caused a version warning. Setting it on a generated
  file alone still produced a read error.
- All 65 controlled originals contained `/\x04JSRV_SegmentInformation`.
  After adding a matching directory, the viewer opened the test body.
  A separate compound file containing the class ID, the directory and a
  single `/DocumentText` stream displayed `ABC 123` correctly.
- In this profile the directory begins with `VDA_DOC\0`. The header is
  240 bytes. Little-endian 16-bit fields at offsets 16 and 18 give the
  96-byte stride and record count. Each record has a UTF-16LE root name
  at offset 0, a 32-bit little-endian byte length at 68 and an observed
  flag at 72. The writer uses the observed flags for supported names.
  A storage such as `EmbedItems` has a zero length and flag. Its children
  have no separate root record. The writer updates only an exact match
  for the directory it generates. Other producers' directories stay intact.
- With the same compact view, body and font table, only two bytes differed
  between a sample with overlapping glyphs and a readable one. The default
  font reference at offsets 5 and 6 of the `0x1006` payload changed from
  `FF FF` to `00 01`, the registered ID. This comparison does not change
  the meaning of resets in individual character runs.
- The extended `0x1002` section of `/DocumentViewStyles` holds typed
  records. The controlled native files ended the list with `FF FF 00 00`.
  With the body, header and other settings unchanged, a 12-byte record
  followed by zero padding failed to open, even with an end marker at the
  far end of the padding. Ending the list immediately after the record
  (16 bytes total) displayed the header and page number. This is a compact
  output rule. The writer preserves all other native settings records.
- The first `0x1002` record's final word alone did not switch off page
  numbers. Using a zero value with a full native settings list still showed
  the number. In the sequential `0x3106` payload, replacing `03 00 09 01`
  with `03 00 08` and keeping the two-byte bottom distance hid the number
  while leaving the header and footer in place. Changing the alignment byte
  in `0x3107` alone moved the number to the left. The writer keeps the
  centred style, the distance and slot 0 so that numbering can be restored.
  These results cover the tested horizontal profile. They do not establish
  the meaning of every flag in the extended settings or of print options.

In the final viewer check, the six previously rejected outputs opened:
two short bodies, a poem, its variable-length re-edit, a vertical example
and a reading program with a table and footnote. A generated document
retained both running texts across an off/on/off numbering cycle. A
three-page native document retained its header and footer on all pages,
hid all numbers and then displayed 1, 2 and 3 again. The restored native
copy had the same logical streams as the input.

The six original Nihime 0.0.1 files were also reopened in Nihime and
edited. Substituting one character and expanding it to two characters
produced 12 copies. All opened in the viewer without a warning. The
short text cases exercise the same-length path that could otherwise
bypass the writer. Unchanged saves still reproduce the original bytes.
Editing or resaving in the full Ichitaro application remains unverified.

## Preservation and re-evaluation

Keep unrelated container entries, unknown properties and source-only
controls intact. Reject a change if that cannot be verified. A new
template-derived document contains only the explicitly selected editable
content. It must never replace a template by implication. A private stream,
an external companion file or a silently flattened value cannot demonstrate
support for any row above.

For a future mapping, record the single-variable source comparison and
check that neighboring data survives. Test a malformed or ambiguous case
and a second edit. Verify the resulting file in Ichitaro, including repair
prompts, layout and a second save, before claiming native compatibility.
