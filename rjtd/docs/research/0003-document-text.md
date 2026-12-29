# rjtd research 0003: Text interpretation and rendering

Status: implementation record; not a shared format RFC

## Implementation Scope

Text parsing, source spans, character properties, field/note/TOC candidates, vertical text, ruby, and bookmark names currently cross `document_text`, text-style, and rendering modules. Synthetic bold, substitute-font advances, baseline placement, print-date context, and saved leader paint belong to rendering. General note-area placement and bookmark coordinates remain unimplemented or undecoded.

See [OpenJTD RFC 0002](https://github.com/OpenJTD/spec/blob/main/rfc/0002-document-text.md) for shared format observations and open questions. Rust types, candidate admission,
JSON fields, CLI output, paint approximations, test coverage, and resource
policies are implementation behavior. They do not establish native semantics.

## Reproduction Entry Points

From the repository root, build the CLI with `cargo build --manifest-path rjtd/Cargo.toml -p rjtd-cli`. Use an input whose analysis and disclosure are
permitted. Inspect `rjtd/target/debug/rjtd --help` for each command's required arguments.

```sh
rjtd/target/debug/rjtd text-tokens path/to/document.jtd
rjtd/target/debug/rjtd text-map path/to/document.jtd
```

Some commands require a page number, stream, format, or other argument.
Record the actual full command, input ID/hash, authoring version, implementation
commit, executed/skipped checks, and observed limitations with any result.
Private-corpus checks do not become public reproducibility by being listed here.

## Centered and right-aligned ruby bases are read as text

[OpenJTD RFC 0002](https://github.com/OpenJTD/spec/blob/main/rfc/0002-document-text.md)
links base text with selector `0x0003` to annotations with selector `0x0082`.
The text reader output an inline segment
`001c 0001 0007 0000 0000 <selector> 001d … 001e` (BE-u16 words in hexadecimal)
as visible text for the selectors `0x0001`, `0x0003` and `0x0013` only. In the
samples below, the base of a centered ruby has the selector `0x0009`, and the
base of a right-aligned one has `0x0011`. Both became skipped-inline segments,
and the base text was missing from the output.

rjtd now also reads `0x0009` and `0x0011` as visible text when the base is
followed by the separator `0005 0000 0001 001f` and the opener of the annotation
that the table lists for it, `001c 0001 0007 0000 0001 <annotation> 001d`:

| Ruby alignment | Base | Annotation, ruby above | Annotation, ruby below |
|---|---|---|---|
| Distributed (the default) | `0x0003` | `0x0082` | `0x0882` |
| Left | `0x0001` | `0x0080` | `0x0880` |
| Center | `0x0009` | `0x0088` | `0x0888` |
| Right | `0x0011` | `0x0090` | `0x0890` |

The table lists what generated samples store for each setting. It does not assign
a meaning to the selector values. The 25 samples below have no distributed ruby
and no left-aligned ruby below the base: the values of these three forms come
from other generated samples, and the pair `0x0003` and `0x0082` is also in
RFC 0002.

The visible base still requires the expected adjacent annotation opener for
`0x0009` and `0x0011`. The scanner follows a class-1 value to the next framing
word within the content extent. This removes the previous 256-unit search
limit for those bases.

Evidence:

- Controlled samples: 25 documents made from blank documents with Ichitaro 2026
  (summary-information version string `2026-8/Pro/Government`). They are to be
  submitted to OpenJTD/corpus. Until they are there, the pull request that added
  this section has Sample Catalogs with their text and settings. Made a second
  time from these Catalogs, with the public generator openjtd-specimens 0.58.1
  and a differently dated Ichitaro 2026 executable, all 25 have the same
  `/DocumentText`, byte for byte.

  Seven sets have a left-aligned, a centered and a right-aligned ruby on the
  same body: bases of 5, 8, 12 and 24 characters, and, with the 5-character
  base, vertical text, a red ruby and a ruby in MS Gothic. Two of these sets
  also have the ruby below the base, centered and right-aligned. The stored
  selectors follow the table, and the reference PDF prints the base as body text
  in every sample. The extracted text matches the body of the reference in all
  25; before, the base was missing in the 18 centered and right-aligned ones.
  All of this was predicted before the samples were first made.
- In the private corpus and the samples together, 127 documents have a `0x0009`
  or `0x0011` base: the 18 above, and 109 other samples that cannot be rerun from
  here. In every one, the separator and the annotation of the table follow the
  base, and the output gains exactly the base text. The bases have 1 to 5, 8, 12
  or 24 characters. None of the 158 real-world documents of the private corpus,
  which have seven different version strings, has either selector. Two of them
  have a ruby annotation, and the base text of both was read before.
- All reference PDFs were exported by Ichitaro 2026.

The model promotes the eight pairs above to `Inline::Ruby` when the base,
separator, reading and footer are complete. Both values must be nonempty
UTF-16 text without controls or dropped units. A valid variation selector
stays with its text.
The annotation retains its selector and original bytes. Plain text contains
the base once. A page break after a group includes the base in its character
offset. Unknown combinations stay unpaired.

Synthetic cases include a 10,000-character supplementary base, adjacent
identical values with distinct spans, incomplete records and mismatched pairs.
These tests exercise recovery. They do not establish format limits, placement
in tables or headers, or semantics across versions.

## Historical Evidence

The [complete pre-separation record](https://github.com/OpenJTD/rjtd/blob/cce9cb20611c8c809a7376c8df6130aed14a0437/openjtd-spec/rfc/0003-document-text.md) preserves the original raw
examples, commands, local sweeps, rejected hypotheses, and implementation
history at a fixed commit. It mixes source observations with implementation
behavior and includes superseded capability statements; it is a historical
source, not the current format contract or an executable public fixture pack.
The public shared imports of RFC 0001/0003 retain their own import commits and
status; this local edit does not change them.

## Separation Work

Apply the [interpretation/rendering boundary](../../../docs/ARCHITECTURE.md)
before moving mixed functions. Preserve text, source spans, unknown data,
candidate labels, resource limits, and output behavior in focused regressions.
No Rust modules were moved by this documentation change.

## Row header records are skipped when reading document text

[OpenJTD RFC 0007](https://github.com/OpenJTD/spec/blob/main/rfc/0007-records-and-ruled-flow.md)
records the framing of the `0x001c 0x0010` row header record (`w2` is the length
`L`, and `w[L-4]` to `w[L-1]` are `L`, `0`, `0x0010`, `0x001f`) and that a bare
payload `0x001d` does not by itself identify inline content. The text reader
read the BE-u16 words of these records one by one, and two values changed the
text:

- a `0x001d` with a `0x001e` within the skipped-inline limit opened a skipped
  segment, and the visible text up to that `0x001e` was lost;
- a `0x001f` started text, and the words after it, up to the next control code,
  were output as characters.

Text extraction, the source map and the row inventory share one scanner. A
non-inline frame starts with `0x001c, class, L`, occupies at least seven words
and ends with `L, 0, class, 0x001f` within the text segment. Its contents cannot
start another run or inline segment. This includes unknown classes. An invalid
outer frame does not authorize a length-based skip. Class `0x0001` follows the
separate inline rules above.

For class `0x0010` with at least 13 words the scanner checks `w3=0`, a gapless
sequence of tag, word count and that many values, and a final `0xffff, 0` before
the footer. Only item boundaries are inspected for tags. The JSON flow event
reports `rowHeaderValidation.status` as `structurallyValid` or
`framedButUnverified`. The latter includes a `reason`. Both retain `rawWords`
and `decoded:false`. A failed item check prevents layout from using the fields
but preserves the entire frame and the text following it. Shorter frames carry
no item-list verdict.

The row samples in the original study below have this item structure. RFC 0007
describes a single `0x008f` item with `L = w5 + 12` and a two-item form prefixed
by `0x0020`. The run inventory covers the `0x008f`-first form. Geometry alone
cannot establish that a later item belongs to a run. Here “table row record”
describes the presence of a `0x008f` item. Its meaning remains unverified.

Evidence. Of the generated samples below, 23 are to be submitted to
OpenJTD/corpus. Until they are there, the pull request that added this section
has Sample Catalogs with their text and settings. Made a second time from these
Catalogs, with the public generator openjtd-specimens 0.58.1 and a differently
dated Ichitaro 2026 executable, all 23 have the same `/DocumentText`, byte for
byte. The rest, a private corpus and the other generated samples, is local to
this record and cannot be rerun from here. The private corpus has 158 real-world
documents with a reference PDF. "Controlled samples" below are generated
documents made in sets. One setting is varied within a set; where more than that
differs, the text says so:

- Table row records: controlled samples, tables drawn in Ichitaro 2026 from
  blank documents (summary-information version string `2026-8/Pro/Government`),
  move one quantity through values around 29 and 31. In some sets another word
  moves with it, without taking 29 or 31 itself. In the reference PDF the text
  stays the same. The word-by-word reading loses or adds text at 29 or 31 only,
  and this reading does not. The two values occurred as the record length, as
  the item word count, as the left offset, as a rule length and as a gap length,
  in records of 23 to 69 words and in horizontal and vertical text. Seventeen
  sets show the loss at 29, twelve of them with exactly one setting changed, and
  eleven show the added text at 31, eight of them with exactly one.
- Records without a table row: controlled samples, paragraphs without a table in
  which alignment, indent, tab stops, line spacing, base position and character
  size make the record 22 to 33 words long. The word-by-word reading loses the
  paragraph of the record and the next one at 29 words only, in five sets: two
  change the number of tab stops, one removes each of four settings in turn, one
  adds a character size, and one repeats the tab stops before another `0x001e`.
  This reading matches the reference PDF in all 15 samples, as predicted before
  they were made. These samples are all horizontal.
- `0x001d` and `0x001f` as a value in records without a table row: controlled
  samples with the paragraph indent in columns. In these samples the indents
  asked for are stored as given in the second to fifth of the five words of the
  `0x0026` item: the line start in the second, the line end in the third and the
  fifth, and the first line in the fourth. When no first-line indent is asked
  for, the fourth word holds the line start; no sample asks for both. Twelve
  sets, five of them vertical, move one indent through three values around 29 or
  31, in records of 17 and 23 words (in vertical text, 17 only). At 29 only, in
  five sets, the word-by-word reading loses the paragraph of the record and the
  next one. At 31 only, in seven sets, it adds the word after the `0x001f` as a
  character: `*`, the tag of a tab stop item, or `!` or `#`, a neighboring
  indent of 33 or 35. The text in the reference PDF stays the same, and this
  reading matches it in all 36 samples, as predicted before they were made. The
  sets cover the second to fifth words for both values, except the fifth word
  before a printable word in vertical text, where no tab stop could be set.
- Outside these samples, `0x001d` occurs as a value in records without a table
  row only in two real-world documents, which are near-duplicates, in an item
  other than `0x0026`; the reference has the text that this reading restores
  there. `0x001f` occurs there as the length and as a value, but neither reading
  prints anything after it.
- In the 151 real-world documents and 439 generated samples that have such a
  record and a reference PDF, no character that is not a space was found that
  this reading drops and the reference has, or that it restores and the
  reference lacks. In one document the count of one character was off by one,
  because the output already has an extra copy elsewhere.
- The reading does not look at the version string of the summary information.
  The real-world documents have seven such strings; documents in which the two
  readings differ and this one matches the reference exist for five of them. All
  reference PDFs were exported by Ichitaro 2026.
- Spaces have weaker evidence. When the item word count is `0x001f` and the next
  word is `0x00a0`, the word-by-word reading put a no-break space before the
  row's text. Controlled samples show that no space is printed there, for
  records of 43 words with text after them in the row. Other no-break spaces,
  one carriage return and the spaces inside restored text follow the same
  reading without a controlled sample of their own, and the reference PDFs of
  these documents have no space characters to compare them with. Line breaks are
  restored in 12 real-world documents, and the reference breaks at every one
  that can be compared; one break at an end of the text has nothing to compare
  with. In three places of two documents the text before and after the break
  stands in one row, in table cells with a vertical rule between them; elsewhere
  it stands in different rows. In three documents the character positions alone
  did not settle one break each; those three were checked by eye in the PDF.

Limiting the skip to table row records would give the same text for every
`/DocumentText` of the real-world documents, but two sheet bodies would still
lose text.

Output that changes with this reading: the document model has fewer control
boundaries and no skipped-inline entries in `unknownObjects` from inside these
records, also where the text stays the same, and a table candidate can be added
where a skipped segment used to cover a row. Restored text is laid out by the
existing line composition, which can join it to a neighboring line.

Synthetic tests cover both values as the length, as the item word count and as a
value, records with and without a table row, words that do not read as a list, a
record that no text precedes, source spans, sheet content, and the words that
are still read one by one: a change to each footer word, another record class
and a text segment that ends inside the record.

Unresolved: the meaning of the tags and values; in records without a table row,
either value in an item other than `0x0026` (for `0x001d`, only the two
documents above) or in an indent not given in columns, either value as an item
word count or a tag, a `0x001f` before printable words other than the three
above, a `0x001f` in the fifth word of the `0x0026` item before a printable word
in vertical text, `0x001d` as the length in vertical text, and records with a
length that no controlled sample has (other than 17 and 22 to 33 words; in
vertical text, other than 17); the no-break spaces without a controlled sample;
table row records shorter than 23 or longer than 69 words, which are skipped too
but have no controlled sample (two generated samples of 19 words agree with the
reference, and no other such record was found to lose or add text); words that
match the framing by chance and are not such a record, which would be skipped as
well (every record found reads as a list); and these records in frames,
footnotes and headers, where none was found to do so.

## Preserved Pre-Separation Record

The following original mixed research record retains its detailed observations,
raw examples, experiments, counterexamples, and implementation history. Its
capability, policy, and hypothesis statements describe their historical stage;
read them together with the current scope above. Relative links were rebased.

Status: draft

Observed: 2026-06-18

## Summary

The `/DocumentText` stream contains recoverable body text.

The stream starts with the ASCII magic:

```text
SsmgV.01
```

Initial extraction shows text runs encoded as UTF-16BE after a `0x001F` marker.

Some visible text is also stored inside inline segments delimited by `0x001D ... 0x001E`.

This is enough for a first `rjtd cat <file.jtd>` implementation. rjtd now has a structured `ParsedDocumentText` token layer for observed text runs, inline text, and control boundaries, but it is not yet a complete `DocumentText` record parser.

## Implemented Commands

```sh
cargo run -p rjtd-cli -- dump-stream ../rjtd-testdata/local-samples/a5.jtd /DocumentText
cargo run -p rjtd-cli -- cat ../rjtd-testdata/local-samples/a5.jtd
cargo run -p rjtd-cli -- text-tokens ../rjtd-testdata/local-samples/a5.jtd
cargo run -p rjtd-cli -- text-control-context ../rjtd-testdata/local-samples/a5.jtd 0x001c
cargo run -p rjtd-cli -- text-control-ranges ../rjtd-testdata/local-samples/a5.jtd 0x001c
cargo run -p rjtd-cli -- text-map ../rjtd-testdata/local-samples/a5.jtd
cargo run -p rjtd-cli -- cat ../rjtd-testdata/local-samples/setsuden_05.jttc
cargo run -p rjtd-cli -- cat ../rjtd-testdata/local-samples/ichitaro-20030706231249-success-001-success_data-fujimoto_file.jtd
```

`dump-stream` writes raw stream bytes to stdout.

`cat` reads `/DocumentText`, parses it into `ParsedDocumentText`, and emits the parser's plain-text projection. For observed `.jttc` samples, it first unwraps `/JSCompDocument` `JustCompressedDocument` data and reads `/DocumentText` from the decompressed inner CFB. For observed samples that do not expose a named `/DocumentText` stream, it scans for embedded `SsmgV.01`/`TextV.01` fragments and extracts plausible text lines.

`text-tokens` emits the structured token stream as tab-separated lines:

```text
text	銀河
control	0x001c
skipped-inline	0x0082	20	ごご
text	鉄道\n
```

`text-map` emits the same tokenization with byte ranges, UTF-16 unit ranges, token kind, selector/control metadata, and any `MarkV.01` ids whose raw offsets fall inside each token range. It is a diagnostic bridge between `/DocumentText` and `/DocumentTextPositionTables`.

`text-control-context` emits each control boundary with its byte/unit range, neighboring map entries, and nearest previous/next control boundary. It accepts an optional decimal or hex control-code filter, such as `0x001c`.

`text-control-ranges` emits the intervals before, between, and after control delimiters. Without a filter every mapped control boundary is a delimiter; with a filter such as `0x001c`, only that control code splits the stream, while other controls remain counted inside the interval. Each row includes previous/next delimiter metadata, entry index span, byte/unit span, token-kind counts, control-code counts, and a short text preview.

## Current Structured Token Parser

### Named Text Segment Boundary

Observed streams with `SsmgV.01` at byte 0 and `TextV.01` at byte 20 have a
big-endian `u32` content length at byte 28, measured in UTF-16 units. Content
starts at byte 32; the style section follows those declared units. This is the
same boundary used by the DocumentText style-section parser.

The body scanner, style diagnostics and sheet reader share the length field.
A sheet query requires a complete named body in the chosen stream and returns
an error for a truncated header or extent. Normal document recovery can still
read the complete UTF-16 units available in a truncated body.

Visible text can begin immediately at byte 32 without a `0x001f` marker. The
controlled `PAGE 01` family and independent local `sample_macro` / `toolbox`
documents expose this case. Treating the low header word as a raw-vs-record
format selector loses that initial text. The parser and source map therefore
enter text mode at the named segment's start and stop at its declared end,
bounded by the available complete units. This also prevents style-tail marker
bytes from becoming body text. Lengths use both words of the `u32` field.

A verified QLST index can also bound a single body without a leading text
marker. This case has synthetic coverage only. Other unbounded streams retain
marker-based recovery. Physical-file
embedded-fragment recovery cannot assume contiguous logical stream bytes, so
it retains the existing bounded salvage scan rather than trusting a fragment's
declared logical length to discard later recoverable text. Raw bytes remain
preserved in the document model.

### Token Decoding

The current parser:

1. Reads `/DocumentText` as big-endian 16-bit units.
2. Starts text at a validated named segment's beginning or after `0x001F`.
3. Stops a text run on C0/C1 control boundaries, except tab, LF, and CR.
4. Recovers selected visible inline segments wrapped by `0x001D ... 0x001E`.
5. Preserves decoded pieces as `TextRun`, `InlineText`, `SkippedInlineText`, and `ControlBoundary` elements.
6. Produces `cat` output from the structured parser's plain-text projection.

Valid UTF-16 surrogate pairs are decoded together in body, visible-inline, and
preserved skipped-inline text. Source ranges remain measured in UTF-16 units,
so a supplementary character occupies two units. A pair cannot cross the
declared text-segment boundary; malformed units retain boundary behavior.

Plain `cat` output omits `SkippedInlineText`. The model keeps its selector,
decoded text and raw UTF-16BE bytes. Paired readings belong to the ruby.
Other values remain `UnknownObject` entries with source tag `0x001d`.

For an unframed `0x001D`, recovery still needs `0x001E` within 256 UTF-16
units. In visible text, another framing word ends that search. Inside opaque
metadata the original bounded salvage rule remains in effect. A longer
skipped value needs the class-1 opener and the complete
`0005 0000 0001 001F` footer after its terminator. A damaged visible class-1
value stops at the next framing word or content boundary. The CLI labels it
`truncated-inline` and the model does not assign a visible source span.

Embedded fallback uses the same heuristic after locating raw `SsmgV.01` fragments. It is intentionally limited:

- Recovery requires the absence of a root body, a supported compressed container and nested sheet bodies.
- Exact duplicates of cleaned fragments retain the first physical occurrence in source order.
- Detection can stop at the first usable fragment.
- Each fragment ends at the next `SsmgV.01` marker or 64 KiB, whichever comes first.
- A character filter drops implausible noise lines.
- The document model records the source as `/EmbeddedDocumentText`.

## Observed Font Size Sources

Controlled font changes expose property `2` as a big-endian `u16` size in
hundredths of a millimeter: `370` corresponds to approximately 10.5 pt and `494`
to 14 pt. The `053_font_size_table_plus` cell ranges and the
`054_font_size_paragraph_plus` / `082_plain_paragraph_font_size_plus` body ranges
carry the larger value. Reference PDFs use 10.44/14.04 pt, consistent with
printer quantization; exact device rounding is not decoded here.

The supported `/DocumentViewStyles` sequential `0x1006` record profile has a
20- or 21-byte payload beginning `1f 00 00`, with the default size at payload
bytes 3–4 in the same units. Other record profiles remain unsupported. Property
`2 = 0` restores the default. Missing, malformed, mixed, or uncovered property
ranges must not be mistaken for a uniform explicit size; reserved values
`0xfffd..0xffff` are not rendered as giant fonts.

The model renderer now carries supported explicit/default sizes into SVG/PDF
and layer-tree text runs with their basis. Text advance and line wrapping still
use fallback metrics; this is not full font shaping or layout fidelity.

## Bounded Character Style and Font Candidates

Controlled character runs preserve property boundaries in UTF-16 source units;
a surrogate pair is never split. Rendering separates these runs without
changing the model's plain text, source flow, or raw style bytes.

The observed property `20` profiles are `0x84000000` (bold), `0x90000000`
(italic), `0x80000010` with property `13 = 1` (single underline),
`0x80000c00` (upper quarter), and `0x80000400` (lower quarter).
`0` and `0x80000000` are admitted ordinary profiles. Quarter scripts additionally
require both one-byte properties `4` and `5` to equal `50`; they use half width
and height. Other combinations, widths, and flags remain unsupported.

Property `3` selects a unique `/Font` entry by its `u16` ID. `0xffff` restores
the default ID at bytes 5–6 of the supported sequential `0x1006` payload;
an unset property uses that same default. Missing or duplicate IDs and
reserved values do not select an arbitrary font. A range can return to the
default between explicit selections even inside a single paragraph.

SVG/PDF and layer-tree runs retain candidate flags and `decoded:false` evidence.
The horizontal renderer shares the largest unscaled size as a line baseline,
places upper-half scripts at the fallback em top, and keeps lower-half scripts
on that baseline. Regular-only faces receive synthetic bold stroke (0.025 em)
and italic shear (0.25). These paint choices and script placement are renderer
approximations, not decoded font metrics or native device geometry. The PDF
backend and browser supply glyph advances through the existing model rendering
API so adjacent style runs use their selected or substitute fonts' widths.
Layer positions and wrapping still use fallback metrics; native whitespace,
exact print quantization, combined style profiles, and vertical script placement
remain unproven. Synthetic bold may produce repeated searchable text in PDF.

## Auxiliary Footnote Text Preservation

The model now retains `/Footnote`, `/FootnoteLink`, and `/MarkTag` streams
unchanged, including malformed and unsupported forms. They are separate from
body text; a footnote's cached editor tail must not enter the body projection.

A bounded 44-byte, one-entry `/FootnoteLink` profile contains big-endian `u32`
addresses at bytes 10–13 and 18–21. Adding the 16-unit text header bias places
the first at the note's `0x001f` text marker and the second at its body context
record. Both addresses, matching cached marker strings, and complete 13-unit
records are checked together. The note context has word 7 `0x0030`, ID word 8
`0`, followed by an otherwise matching closing context with ID `0xffff`;
the linked body context has word 7 `0x0010`, ID `0`. Only the intervening note
text is exposed as `footnoteTextCandidates`, with its marker, note/body source
spans, raw link addresses, and `decoded:false`/placement/link-role limits.

The candidate reader is capped at 64 KiB of auxiliary text and requires unique
streams. Truncated or mismatched addresses, other link profiles, duplicate
streams, or other note contexts retain raw evidence without a guessed match.
This preserves source text; it does not establish general note numbering,
multiple-note linking, note-area geometry, marker scaling, or bookmark semantics.
Native note placement and field evaluation remain separate unresolved work.

## Visible Inline Ranges and Explicit Page Boundaries

An explicit `0x000c` remains a control boundary but no longer terminates text
reading inside a validated named `TextV.01` segment. Both the token parser and
source map retain the following pages. Unbounded marker-only input keeps its
previous conservative stop behavior.

A standalone `0x0010` between visible runs also preserves text mode within
this extent. In two landscape documents the control occurs at eight physical
line ends. Resuming there recovers 100 and 88 non-whitespace characters in
reference PDF order. It remains a control in the map. This does not assign a
break type or alter the boundaries of framed class `0x0010` records.

Some older `SsmgV.01` streams place a `QLSTV.01` index at ID zero after
multiple body parts. Use its UTF-16 lengths only when the terminal directory
accounts for every 256-byte storage block exactly once and the IDs and
lengths agree. The index itself must occupy contiguous blocks at the end.
Read each body part in its declared block order, excluding local style tails
and padding. If the header and terminal index agree but the allocation is
incomplete, overlapping or out of bounds, the document reader reports an
error. A marker inside an untrusted block cannot establish visible text.

The scanner reads a split surrogate pair or delimited inline value as one
token. `DocumentTextMap::logical_entries` retains the ordered physical
ranges. The single-range map and source patcher cannot represent these
tokens. Split metadata frames remain opaque. Style resolution still requires
ordered, contiguous parts with valid tails. Layout profiles that rely on
increasing physical offsets decline interleaved allocations.

Independent synthetic checks for [#31](https://github.com/OpenJTD/rjtd/issues/31),
[#32](https://github.com/OpenJTD/rjtd/issues/32) and
[#33](https://github.com/OpenJTD/rjtd/issues/33) move the boundary through
a ruby pair and a supplementary character, then permute storage blocks.
They verify logical text and physical byte ranges. The original private
documents were unavailable for comparison.

For [#34](https://github.com/OpenJTD/rjtd/issues/34), source inspection and
rendering now share the `0x0915` row checks. A named `TextV.01` body has
one span. For ordered QLST parts, saved intervals address concatenated
payload units. An end at a seam precedes the style tail. The following
start skips to the next payload. Source spans and style lookups keep
physical offsets. A final opaque event can contain a ruby footer and
padding together. Only the exact footer inside the payload is admitted.

The last row covers an implicit terminator. In the indexed controls the
following record has flag 2 and a 16-bit value of `−(visible units + 2)`
modulo 65,536, counting line feeds and excluding ruby readings and frames.
The record can look like a positive line length. Both storage forms check the
declared counts, coverage and terminal flag. Indexed bodies require the
exact reset. Three short named controls also exhibit other negative stops.
Two 49-unit bodies end with `−2` and one 139-unit body ends with `−142`.
Those remain admissible only while the visible length plus two still fits
the magnitude of a negative signed 16-bit value. A zero or positive stop
must match exactly. Writers keep their separate original-stream checks.

Each line feed must match a saved paragraph boundary. An empty source line
occupies a row. After a final line feed, a saved empty row has both
physical boundaries at the payload end. The terminator contributes no
text. A change to paragraph order, text or ruby binding can
invalidate the plan. The renderer checks fixed84 page ranges against row
flags, pitch and body height. Stored capacity can extend beyond the last
header index. Every entry that owns text must be within that index.
The source-only range API preserves the named body's historical final
offset including its implicit terminator. Indexed ranges end at the
physical payload. Neither form assigns text to an implicit terminator.

The [#30 report](https://github.com/OpenJTD/rjtd/pull/30) describes QLST
storage in long documents saved by Ichitaro 2026. An index of up to 30
body blocks fits in one storage block; a longer one spans several contiguous
storage blocks and is read in the same way. The word after the last
(length, ID) pair stays opaque. In the 69 private documents examined by the contributor, which have
2, 3, 5, 6, 8, 23, 30 to 33 and 100 body blocks, it was always between 0 and
N - 1 for N body blocks, so an index with a larger value is rejected. Six of the
69 are real-world documents; each has an index of one storage block and a last
word of 0 or 1. Other block counts are assumed to use the same layout.

Core inline map ranges include `0x001d`/`0x001e`. Model text ranges now exclude
those wrappers when their length equals the complete visible UTF-16 string
plus two units; malformed or non-contiguous inline strings have no guessed
text span. Raw map/flow ranges remain unchanged. Physical-line admission also
checks the visible bytes and translates UTF-16 offsets to character offsets,
rejecting boundaries inside a surrogate pair.

The existing fixed-84-byte source-page path now admits complete selector-1
cache groups, the controlled heading context (`0x0010`, 13 units, subfield
`0x002e`, values 1–3), and the observed 13-unit numbered-marker context
(`0x0000`, subfield 10, `391/0x2010`). It applies them only to non-ruled
horizontal flow. Unknown contexts, incomplete wrappers, section styles, and
vertical text retain their fallbacks. This preserves stored marker text and
source line/page assignment; it does not decode editable heading/list semantics,
TOC leaders, dynamic fields, or native whitespace/tracking. Portrait/landscape
page ranges use the shared model layout path; native landscape Japanese
character spacing is still unresolved.

## Bounded Saved TOC Rows

A controlled `/DocumentText` TOC region uses paired 12-unit class `0x0020`
records with word 4 `0x0030`/`0x0031`. Their other observed fields and order must
match, and there must be exactly one pair. A source line containing only that
setting record and its line terminator consumes no text pitch. Ordinary blank
or space-only content does not inherit this rule.

Within this region, the observed 17-unit title context and optional 18-unit leader
context (`1` or `100` raw variant) can pass the existing physical source-page
path. Two visible text runs separated by exactly those contexts provide saved
TOC title/page-label metadata through `tocEntries`, with source spans and
`decoded:false`. Incomplete, duplicate-section, or unknown contexts keep the
fallback and raw evidence. Metadata is cached content, not a decoded generation,
heading-level, bookmark, or editable TOC model.

General horizontal tab stops and exact leader metrics are unproven; the bounded saved leader projection is described below. Page assignment
and text pitch now follow the shared model path, while page labels retain
fallback horizontal placement. Raw context fields remain available for further
analysis; no reference-PDF coordinates are used to place the region.

## Bounded Field Cache Bindings

The controlled JTD, JTT, and JTTC inputs share three class-0 field profiles:
28-unit printing date (`0x0033`), 15-unit page number (`0x0035`), and 12-unit
external link (`0x0048`). Complete selector-1 value wrappers and selector-0
argument wrappers must be contiguous with the record; dates require `DATE`,
page numbers require `PAGENUMBER`, and HTTP(S) links require their target plus
an empty secondary argument. Other record fields and profiles stay raw.
`textFieldCandidates` exposes the cache, argument, and record/value spans with
`decoded:false`. This does not establish a general field expression engine.

A validated `YYYY/MM/DD` printing date is a model render context, not a mutation
of cached text or raw data. `DocumentCore::set_print_date` supplies it to SVG
and layer output; the WASM wrapper and viewer supply the local browser date.
Native Unix PDF export obtains the local date from the platform `date` command
only when a supported printing-date field exists. The explicit
`to_pdf_with_file_name_and_print_date` API supports reproducible output on all
native targets; without a date provider or supplied context, caches remain.
Page-number caches are preserved without general renumbering.

The controlled external-link profile binds the record's first-unit color and
underline properties to its visible cache. SVG carries the escaped HTTP(S)
target, and layer output retains field/cache evidence. Complete field groups
also pass physical source-page admission. Bookmark positions, other date
formats/types, arbitrary targets, editable field semantics, and PDF link
annotations remain unsupported. Geometry and font metrics retain their
existing candidate/fallback limits.

## LayoutBoxText Content

`/LayoutBoxText` also contains length-delimited `TextV.01` blocks. Their bounded
content is mapped in text mode from its beginning, including leading text and
UTF-16 surrogate pairs. Only visible text and inline entries enter the
body. Preserve skipped annotations in the raw stream. A complete grouped ruby
record with both matching caches can paint the reading separately.

For older physical rows, match complete references within each row against
type-2 `/Frame` IDs, the `/LayoutBoxText` directory IDs and the `/LayoutBox`
record count. A zero-length entry still owns its ID. Children inherit the
parent page. Duplicate ownership, cycles, nesting beyond one level or
inconsistent extents prevent this projection. Within `0x6668`, the
`0x6004`, `0x6006` and `0x6009` properties supply candidate default size,
insets and line gap respectively. Keep physical UTF-16 offsets into the
original stream. Six local documents exercise per-page frame text counts
and exact source slices. Wrapping, alignment, glyph metrics and exact
positions remain provisional.

A control-only block must not fall back to treating every printable control
payload word as text. The first block of `054_font_size_paragraph_plus` contains
object references, not a title; the former fallback emitted spurious `0ԇ`
fragments. That fallback has been removed. Text recovery does not by itself
prove the geometry or ownership of the later cell-text blocks.

## Inline Segment Observation

The local samples show repeated inline segment contexts:

```text
001C 0001 0007 0000 0000 0003 001D <visible base text> 001E
001C 0001 0007 0000 0001 0082 001D <phonetic annotation> 001E
```

The first form appears to hold visible ruby base text, such as `午后`, `天気輪`, `捕`, and `切符`.

The second form appears to hold phonetic annotation text, such as `ごご`, `てんきりん`, `と`, and `きっぷ`.

Plain `cat` output currently emits the visible base text and skips the phonetic annotation text.

Template samples also show:

```text
001C 0001 0007 0000 0000 0001 001D <visible placeholder text> 001E
001C 0001 0007 0000 0001 0000 001D <template instruction text> 001E
```

Plain `cat` output emits visible placeholders, such as `○○○`, and skips template instruction text.

Skipped inline segments are still preserved for reverse-engineering. For example, local `a5.jtd` exposes rows such as:

```text
skipped-inline	0x0082	20	ごご
skipped-inline	0x0082	26	てんきりん
skipped-inline	0x0082	22	きっぷ
```

## Control Boundary Observation

`text-control-context` and `text-control-ranges` were added after `TCntV.01` range diagnostics showed that `0x0202` chosen byte ranges repeatedly include `/DocumentText` controls. Across the 61 current local samples, the context command runs without errors and 60 files contain mapped control boundaries.

Top observed control codes:

| Control code | Rows | Files |
| --- | ---: | ---: |
| `0x001c` | 51,971 | 60 |
| `0x000e` | 6,621 | 41 |
| `0x001d` | 1,156 | 32 |
| `0x0000` | 682 | 57 |
| `0x000c` | 166 | 24 |
| `0x0090` | 99 | 13 |

The two controls most relevant to the current `TCntV.01` work have different local context profiles:

| Code | Most common previous/next map-entry kinds | Count |
| --- | --- | ---: |
| `0x001c` | text -> text | 16,717 |
| `0x001c` | text -> control | 10,329 |
| `0x001c` | control -> text | 7,191 |
| `0x001c` | control -> control | 6,561 |
| `0x000e` | control -> control | 3,338 |
| `0x000e` | text -> control | 1,832 |
| `0x000e` | text -> skipped-inline | 844 |
| `0x000e` | control -> text | 356 |

This makes `0x001c` the strongest current generic delimiter candidate. It often separates visible text runs from other visible text or from control clusters. `0x000e` appears more control-cluster-like and often sits directly next to another control boundary, or before skipped inline content. These are observations only; neither code has a final semantic name yet.

Synthetic tests cover:

- text-run extraction after `0x001F`;
- bytes before the first text marker are ignored;
- C1 control values such as `0x0090` are treated as boundaries;
- visible inline ruby base text is emitted while phonetic annotations are skipped;
- visible template placeholders are emitted while template instructions are skipped;
- `ParsedDocumentText` preserves observed text runs, inline text segments, and control boundaries before plain-text projection;
- `text-control-context` reports previous/next map entries and nearest previous/next control boundaries, including optional code filtering;
- `text-control-ranges` reports control-delimited intervals and preserves non-delimiter controls inside filtered ranges;
- skipped phonetic/template inline segments are preserved as `SkippedInlineText` tokens and document-model `UnknownObject` payloads;
- observed ruby base plus phonetic annotation pairs are promoted to document-model `Inline::Ruby`, preserving annotation text and raw payload while visible text output uses the base text;
- unbounded inline starts do not consume the rest of a large control or binary region as `SkippedInlineText`;
- `/JSCompDocument` payloads with `JustCompressedDocument` are decompressed when they match the observed `-lh5-` profile;
- invalid synthetic compressed payloads fail clearly;
- a unique, complete sheet can supply a missing root body under the [sheet selection rules](../CLI-DIAGNOSTICS.md). Physical recovery runs only when no sheet candidate exists.

## Local Sample Results

| Sample | `/DocumentText` bytes | `cat` output characters |
| --- | ---: | ---: |
| `46.jtd` | 239844 | 39281 |
| `a5.jtd` | 240104 | 39348 |
| `a6.jtd` | 239324 | 39394 |
| `b6.jtd` | 239324 | 39333 |
| `ichitaro-success-report-20030316045810.jtd` | 14604 | 5997 |
| `shinsyo.jtd` | 239064 | 39319 |
| `fax02.jtt` | 1864 | 159 |
| `raihoumemo01.jtt` | 6804 | 273 |
| `syojo01.jtt` | 1084 | 74 |
| `setsuden_05.jttc` | 564 | 38 |
| `setsuden_06.jttc` | 564 | 39 |
| `ichitaro-20030706231249-success-001-success_data-fujimoto_file.jtd` | embedded | 641 |
| `ichitaro-20030706231543-success-001-success_data-iwata_file.jtd` | embedded | 8178 |

The extracted text begins with:

```text
銀河鉄道の夜				宮沢 賢治

目次
```

The samples appear to contain 宮沢賢治「銀河鉄道の夜」 text.

After inline base-text recovery, the table of contents begins with:

```text
一、午后の授業
二、活版所
三、家
四、ケンタウル祭の夜
五、天気輪の柱
```

Template `.jtt` samples also expose `/DocumentText` and can be read by the same command.

The `.jttc` samples do not expose `/DocumentText` directly. They contain `/JSCompDocument` streams beginning with:

```text
2600 4a75 7374 436f 6d70 7265 7373 6564 446f 6375 6d65 6e74
```

This decodes to the length-prefixed marker `JustCompressedDocument`, followed by an LHA `-lh5-` member in the observed payload. Decompressing that member yields an inner CFB file with its own `/DocumentText` stream.

The observed `.jttc` template samples are mostly blank/control-heavy after plain text extraction. They currently produce no non-empty document model blocks.

Two local `.jtd` samples open as `cfb-embedded-document-text`. They do not expose a named `/DocumentText` stream, but raw file bytes contain repeated `SsmgV.01` and `TextV.01` markers. The recovered text includes visible document content such as:

```text
参加者募集中団体名氏　名
ハイキングクラブ会報・第２０号
```

## COM Text Export Observation

Plain-text export via `JXW.Application` COM automation (`TaroLibrary.SaveDocument`, `filterNo=10`) produces output that uses box-drawing characters from the Unicode U+2500 series to represent Ichitaro table structure. This independently corroborates the DocumentText control code assignments observed in local samples.

### Table Cell Delimiter Corroboration

COM text export uses U+2502 VERTICAL LINE (`│`) as a column delimiter between adjacent table cells:

```text
項目│値
合計│100
```

This matches the observed DocumentText control code `0x001c` (51,971 occurrences across 60 local sample files), confirming its role as a table cell boundary. The code is defined in rjtd-core as:

```rust
pub const TABLE_CELL_DELIMITER_CONTROL: u16 = 0x001c;
```

### Table Row Delimiter Corroboration

COM text export uses the following box-drawing characters for horizontal table borders:

```text
┌─┬─┐   (top edge)
├─┼─┤   (inter-row divider)
└─┴─┘   (bottom edge)
```

Characters used: U+2500 (`─`), U+250C (`┌`), U+251C (`├`), U+253C (`┼`), U+2514 (`└`), U+2524 (`┤`), U+252C (`┬`), U+2510 (`┐`), U+2534 (`┴`)

This matches the observed DocumentText control code `0x000e` (6,621 occurrences across 41 local sample files), which appears frequently in control-cluster context (`control -> control` most common pairing). It is defined in rjtd-core as:

```rust
pub const TABLE_ROW_DELIMITER_CONTROL: u16 = 0x000e;
```

### Page Break Corroboration

COM VBA scripts use `Chr(12)` (ASCII form feed, `0x0C`) as the page break character when searching or splitting exported text. This confirms DocumentText control code `0x000c` (166 occurrences across 24 local sample files):

```rust
pub const DOCUMENT_TEXT_PAGE_BREAK_CONTROL: u16 = 0x000c;
```

### Confidence Level

These corroborations are strong but not exhaustive:

- The VBA → box-drawing → DocumentText control mapping is consistent with all observed data.
- Multiple document types (`.jtd`, `.jtt`) were covered by the VBA automation corpus.
- The `基本` tab mode is required for correct full-body export; other tab modes may produce structurally different DocumentText content.
- Semantic naming (TABLE_CELL_DELIMITER vs TABLE_ROW_DELIMITER) is now confirmed by independent cross-format evidence rather than control-code pattern analysis alone.

## Known Gaps

- The inline segment rules are still heuristic and based on observed local samples.
- The structured token layer is not yet a full record parser and does not recover styles, full ruby semantics, tables, or layout objects.
- Embedded fragment recovery is heuristic and should be replaced by proper object/stream boundary parsing.
- `DocumentText` record boundaries are not decoded yet beyond observed token/control boundaries.
- `0x001c` and `0x000e` are high-priority delimiter candidates, but their exact record/table/object/paragraph semantics are not decoded.
- The relationship between `/DocumentText` and `/DocumentTextPositionTables` is now testable through `text-map` and `text-position-context`, but the stable coordinate rule is not yet proven.
- JTTC support is limited to the observed `JustCompressedDocument` plus single `-lh5-` member profile.
- The initial LH5 decoder does not yet validate LHA header checksums or CRC values.

## Next Steps

- Decode true `DocumentText` records beyond the current token layer.
- Identify record or token meanings around `0x001C`, `0x000E`, `0x001D`, `0x001E`, and `0x001F`.
- Use `/DocumentTextPositionTables` to recover missing or reordered text if it participates in text layout.
- Identify the container/object boundary that owns embedded `SsmgV.01` fragments.
- Expand `JustCompressedDocument` documentation as more `.jttc` samples are observed.
- Recover paragraph boundaries and style references from surrounding streams instead of deriving model blocks from plain-text line breaks.

## Bounded Modern Vertical Text

The controlled modern sequential view family uses the same `0x1001` stock-size
profile for horizontal and vertical text. Its `0x1002` payload keeps the margin
quad at offset 2: the 32-byte horizontal form has `0x40` at offset 10; the
33-byte vertical form has `0x50,0x01` at offsets 10/11. Both have the same
ten repeated `0x02bc` words and zero suffix after the direction portion.
Duplicate size/margin records, unknown flags, or explicit page styles do not
select this global profile. The edit section `0x2000` changes with caret state
and is not a writing-direction discriminator. Legacy first-record heuristics
remain diagnostic only.

Plain text uses validated LineMark source columns and the existing PageMark
font-plus-gap pitch across the horizontal axis. The controlled `0x1006` tail
value `0x0266` with the known `0x100b` profile corresponds to the native UI's
60% character spacing. The bounded renderer applies that spacing to Japanese
runs; this association does not establish a general numeric-unit formula.
Latin and whitespace advances, fallback font metrics, and vertical glyph
substitutions remain approximate. Source column boundaries are preserved.

A class-zero 12-unit record `[1c,0,12,0,47,0,5,0210,12,0,0,1f]`, followed by
an empty index-0 selector-1 cache and an index-1 selector-`0x0101` two-digit
cache, identifies the controlled no-fit tatechuyoko candidate. Complete
contiguous wrappers and terminators are required. The numeric value becomes
a source-linked TextRun while its original skipped cache and raw controls
remain preserved. SVG/PDF and layer output place this pair horizontally in
one vertical cell; ordinary `123` retains the normal vertical orientation.
Other lengths, nonnumeric caches, fit modes, ruby, and incomplete records are
not promoted by this rule. JSON exposes both record/value spans with
`decoded:false`; geometry and font/spacing interpretation remain candidates.

The controlled global landscape profile now reuses the same `0x0266`/known
`0x100b` 60% spacing association as vertical text. Japanese fullwidth runs
receive the spacing; Latin runs retain backend advances. Source LineMark rows
and PageMark pitch own pages/baselines. SVG/PDF and layer data share source
ranges and candidate spacing. This remains a bounded uniform-font/plain-flow
projection; other spacing values, rich/table/field/section profiles, exact
Latin/whitespace metrics and general numeric-unit interpretation stay unresolved.

## Bounded saved TOC leaders

Within the previously framed saved TOC scope, the exact 17-unit title context
`[1c,0,17,0,9,375,31,0090,0,2,f81e,0,0,17,0,0,1f]` and optional 18-unit
leader record `[1c,0,18,0,21,0,23,0090,K,2,a77c,0,0,0,18,0,0,1f]` retain
three corroborated variants: `K=1` solid, `K=100` dotted, or no leader record.
Every record must be followed contiguously by the complete empty cache
`[1c,1,7,0,0,1,1d,C,1e,5,0,1,1f]`, with `C=5` after the title context and
`C=3` after a leader record; the literal title and numeric saved
label must bind to the same source row and metadata entry.

The controlled title context reserves one fullwidth separator cell. With a
leader, the label ends at the source body's right margin; without a leader it
stays after that separator beside the title. Backend glyph advances determine
text widths, and source LineMark/PageMark data determines pages and baselines.
SVG/PDF and layer output preserve text spans and leader-record spans. Unknown
contexts/caches, rich or vertical rows, missing physical source rows, and
conflicting widths retain fallback text. The model is never rewritten.

This is a bounded source-associated rendering candidate. Solid/dotted selection
is corroborated by native creation settings and output; the fullwidth gap,
right anchor, leader vertical position, stroke width and dot pitch retain
`decoded:false`/`geometryDecoded:false`. Leader metrics use a backend-neutral
approximation, without native-PDF coordinate fitting. Arbitrary tab stops,
heading navigation, TOC regeneration and editing remain unproven.

## Bounded linked footnote marker and ruby source

The single-link footnote candidate now retains both marker source spans. In the
controlled horizontal profile, the visible body marker has property 1 value 1
and property 20 value `0x80000000`, while its note-area marker references 2.
Explicit size/scale overrides are absent. The unique SsmgSlots TextLayoutStyle
has the corroborated two `0x5555` records at `0x114`/`0x214`, matching kind,
character and paragraph subrecords. Slot 1's exact `0x5004` profile includes
`-50`, `60`, `50`, `50` fields and the half-size upper marker; slot 2 retains
the normal profile. Only that complete link/span/reference/style association
reuses the existing upper half-size renderer. Other references, scales and
incomplete profiles retain normal fallback text and all raw data. SVG/layer
output names the inherited script basis; JSON retains the note-marker span.
This does not establish a general property-1 inheritance decoder.

The controlled no-layout-mark body profile has two literal paragraphs, one
source newline, default size 370 and the known `0x100b` 600 line-gap profile.
It contains only the known note and optional grouped-ruby records, has no
other object/table/section data, and each paragraph fits one line. Source and
model text must agree. SVG and layer placement use the 60% gap association
without adding a fallback blank paragraph row. Edits, wrapping, unknown gap
values or other layouts retain fallback; numeric units and geometry remain
candidates. The note area's baseline and separator placement remain unproven.

Ruby promotion retains the base TextRun's source span instead of discarding it.
JSON and layer source data expose that span, and SVG/PDF reuse source font
sizes and backend base advances. Source-font ruby uses a half-size annotation
and an em-relative upper baseline as rendering candidates; manual annotations
without source font data retain the prior fallback.

The controlled grouped-kana record is
`[1c,0,12,0,5,0,517,512,12,0,0,1f]` with complete contiguous selector-3 base
and selector-`0x0082` annotation caches. The source base and annotation must
agree with the model, and annotation font/scale overrides must be absent.
For fullwidth kana fitting the measured base width, the renderer distributes
the remaining width between cells, with half a gap at either edge. It retains
`data-group-ruby-candidate` and decoded-false geometry.

Saved horizontal rows require each group to fit a single physical row
and payload. The scanner and row checker share the known selector pairs
`1/80`, `3/82`, `9/88` and `11/90` (hex), including the lower reading
variants with bit `0800`. The framed kana check includes the prolonged
sound mark. The SVG renderer keeps the side and alignment for these pairs
and limits distributed reading spacing to the controlled `0082` selector.
Alternative selector combinations with this framing have synthetic coverage.

Row membership is independent of estimated advances. Each row can use a
different uniform font size. A mixed-size row uses individual advances and
allows space for its largest size. The default size sets the minimum pitch
contribution. Uncovered font ranges, split surrogate pairs and incompatible
sizes inside a single ruby base reject the candidate.

For equal-cell painting the renderer divides the body width by the number
of whole ems that fit. Only eligible fullwidth text can establish a grid
for adjacent rows. A full continued row supports that pitch. Consecutive
continued rows of the same measure can also distribute one spare cell.
An isolated short line supplies no such evidence. A grouped reading reserves
the larger of the base width and half-size reading width. On a continued
grid line, spare width is shared between groups and ordinary characters.

Mixed rows use estimated advances in SVG and the layer tree. PDF export
can replace base estimates with measured glyph widths. A wider reading
reserves space around the base. When advances exceed the body width the
candidate scales the row horizontally, including the reading. The baseline
estimate of 7/8 em below the row top applies to both kinds of row.
These layout estimates remain `geometryDecoded:false`. Exact glyph positions,
line justification and native tracking remain open.

The [OpenJTD corpus](https://github.com/OpenJTD/corpus/tree/main/samples/native)
provides three JTD and Ichitaro PDF pairs. Counting body characters per
line gives 40/40/1 for `rb15-fit-plain`, 39/40/2 for `rb15-half` and
37/38/6 for `rb15-over`. The readings have five and seven kana over two
base characters. The saved intervals reproduce these breaks. In a local
PDF comparison, the largest differences in the extracted body and reading
origins were below 0.27 pt horizontally and 0.02 pt vertically. This
comparison covers these three pairs only.

For a checked horizontal body with no PageMark, the renderer keeps the
validated 0915 intervals. A page-start flag starts a new page, and the
available height can force another break. The two recognized `0x100b`
profiles with a 600 gap use an estimated 1.6 em pitch. Other profiles
use the application line height or the default font size, whichever is
larger. An invalid PageMark still rejects the saved plan.

When no saved plan is usable, the renderer can recompute lines from a
complete horizontal body with source margins, matching text and covered
styles. An intact pair without the outer grouping record may take this
path. It cannot establish a saved row. A reset of property 2 to zero has
the same default-size meaning as in ordinary text. An explicit nonzero
size on the reading remains unsupported. Uniform fullwidth paragraphs
use whole cells. The cell count uses hundredths of a millimetre to avoid
losing an exact fit to pixel rounding. Mixed runs use estimated advances and
source sizes. An explicit page break resets the measure before the next
character. These estimates supply no LineMark record index.

For [#35](https://github.com/OpenJTD/rjtd/issues/35), if fallback wrapping
splits a base of `B` characters, the boundary after character `i` uses
`floor(i × R / B)` of the `R` reading units. Attached kana voicing marks,
combining accents and variation selectors stay with the preceding character.
Using the same boundary on adjacent lines or pages emits each unit once.
The original annotation, its side, the base spans and the stored type size
are preserved. This is a rendering estimate. The three native pairs above
keep each group together and cannot establish the native split point.

## Bounded selected-page character spacing

The previously validated single-style portrait/landscape/portrait association
also owns the middle page's controlled spacing. Only page 2 with the known
apply/reset, three fixed84 page entries, stock swap and equal source margins
is admitted. The global view must independently identify horizontal writing;
the existing global-only direction guard for explicit styles remains intact.

The unique `0x4006` subrecord has length 26, prefix `0000c10000`, the same
hundredth-millimeter font size as the global default at bytes 5..7,
`8000003f000266` at 7..14, 100/100 scales at 14..18, and suffix
`8000800002800000`. The unique `0x400a` profile is `c300000d000050400100`.
This corroborates the same controlled 60% spacing association as the global
view profile; it does not decode a general numeric formula or style inheritance.

The shared tracking projection uses physical source rows and backend Latin
advances, while Japanese cells retain the 60% spacing candidate. SVG/layer
output distinguishes `page-layout-style-4006` from `document-view-style-1006`.
Unknown size/scale/spacing/line profiles, writing direction or layout/margin
associations retain fallback. Other pages retain their prior rendering.
Geometry, glyph baselines, whitespace and printer quantization remain candidates.

## Bounded standalone paragraph pitch

The controlled plain paragraph uses a 16-word class `0x0010` record:
`001c 0010 0010 0000 0020 0004 0008 P 0000 0000 ffff 0000 0010 0000 0010 001f`.
Unlike the previously admitted table/body profile, its second pitch pair is
absent (`0,0`), rather than a repeated attribute. The controlled `P=1000`
corroborates the saved 10mm paragraph line advance. This remains a bounded
hundredth-millimeter pitch candidate, not a general paragraph decoder.

Only a complete standalone profile immediately preceding a model paragraph's
preserved source span is admitted, with global horizontal writing and no rule
grid. All such records must have paragraph bindings. Physical LineMark ranges
supply wrapped rows; the candidate advance follows that paragraph's source
bounds and stops at its end, rather than leaking to later paragraphs. Existing
repeated table attributes retain their checks. Source text, spaces, raw records
and PageMark values remain unchanged. SVG/PDF and layer data share the source
page plan; resource preflight counts those physical rows.

Unknown fields, incomplete source/line coverage, vertical or grid mixtures and
lost source bindings retain fallback. Other paragraph profiles, exact glyph
metrics and printer quantization remain unresolved. Geometry stays decoded-false.

## Bounded control-cell padding typography

In the admitted horizontal control grid, leading ASCII spaces have their own
source character properties. A controlled 14pt cell selection starts after the
first cell's three padding spaces, but includes the padding of subsequent cells.
Their property-2 ranges therefore differ even when every visible label is 14pt.

The existing two-grid-unit space advance now scales by the padding's source
font size relative to the document default. The visible label's font size is
resolved independently. Default padding retains its prior position exactly.
This is a bounded placement candidate; it does not decode general space units,
proportional-font metrics or cell ownership. No reference-PDF position is used.

SVG and layer data retain the raw cell source range and additionally name the
padding prefix range, space count and candidate width. Raw text, original spaces,
source records and line metrics are preserved. Mixed/uncovered padding font
ranges, malformed font values or explicit width/height scale properties retain
fallback. Other cell typography remains unresolved; geometry stays decoded-false.

## Bounded bookmark name directory

The controlled `/MarkTag` stream starts with `MarkV.01`, a BE-u16 entry count,
then entries containing a neutral BE-u32 directory value, BE-u16 name length
in UTF-16 units, and UTF-16BE name text. Complete consumption, valid UTF-16,
bounded count/name/stream sizes and non-control names are required. Other shapes
stay raw. Model/JSON name candidates retain record byte ranges and the original
directory value; that value is not promoted to an address or text coordinate.

`/DocumentTextPositionTables` is now retained raw as well as being used for
existing count diagnostics, including the decompressed JTT/JTTC container path.
The controlled named-marker table also places a six-byte ID/value item directly
after `MarkV.01`. The existing position parser treats those first bytes as a
header; their association with the first directory name needs independent
context before changing general position diagnostics. No fixed `+29` probe is
promoted to decoded navigation, page/paragraph coordinates or editing semantics.
Bookmark names are readable while positions and general bookmark behavior remain
undecoded; visible text and rendering are unchanged.
