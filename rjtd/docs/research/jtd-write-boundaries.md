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
