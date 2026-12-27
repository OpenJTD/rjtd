# rjtd-export

Experimental text, Markdown, HTML, JSON, and PDF exporters for OpenJTD
documents.

`rjtd-export` is the export layer of the
[rjtd implementation](https://github.com/OpenJTD/rjtd). It consumes `rjtd-model::Document`;
it does not parse source files directly.

## Developer preview

Version 0.0.3 is an experimental developer preview. All public APIs and output
details may change in any later 0.0.x release.

For the difference between the published 0.0.3 packages and `dev`, see
the [changelog](https://github.com/OpenJTD/rjtd/blob/dev/rjtd/CHANGELOG.md).
The [feature status](https://github.com/OpenJTD/rjtd/blob/dev/docs/FEATURE-STATUS.md)
and [validation record](https://github.com/OpenJTD/rjtd/blob/dev/docs/VALIDATION.md)
describe the development branch.

## Exports

- Plain text through `to_plain_text`.
- Markdown through `to_markdown`.
- Minimal HTML through `to_html`.
- Evidence-preserving JSON through `to_json`.
- Native PDF through `to_pdf` and `to_pdf_with_file_name` on non-WASM targets.

## Public API and PDF errors

`to_plain_text`, `to_markdown`, `to_html`, and `to_json` each take
`&rjtd_model::Document` and return a `String`. `to_pdf` and
`to_pdf_with_file_name` are available only on non-WASM targets and return
`Result<Vec<u8>, String>`.

The PDF `String` error is rendering diagnostics for the current conversion;
it is not a typed error value or a stable error-category contract. Treat its
text as display or logging context, not as a value to parse. On success, write
the returned bytes as a PDF; on error, no PDF bytes are returned.

## Example

```rust,no_run
let bytes = std::fs::read("document.jtd")?;
let document = rjtd_model::parse_document(&bytes)?;
let markdown = rjtd_export::to_markdown(&document);
println!("{markdown}");
# Ok::<(), Box<dyn std::error::Error>>(())
```

## Output limits

The 0.0.3 preview can change line and page breaks in long indexed text
and omit wrapped ruby readings in PDF. On `dev`, the renderer uses
corroborated saved rows and pages and preserves readings across breaks.
The placement of a split group reading remains an estimate.

### Choosing a format on dev

- `to_plain_text` returns body paragraphs. `to_markdown` escapes literal
  source syntax across style runs. `to_html` includes ruby markup.
  Markdown and HTML separate matched control-table cells and rows and
  include a uniquely linked note once.
- The PDF exporter places drawing commands and resources on each page.
  This helps readers find selectable text. Rotated characters and reading
  order still depend on the reader. Export again from the original document
  to update an existing PDF.
- A single linked footnote can wrap below the body on a plain horizontal
  page if the whole note fits. The library can return a PDF without the
  note. The CLI reports that omission on standard error. Use Markdown or
  HTML to check the linked text.

Text-oriented output uses the currently decoded document model. JSON retains
`Candidate`, `Unknown`, and `Diagnostic` evidence, including fields marked
`decoded: false`; those values describe observed source data rather than final
document semantics. PDF and HTML use conservative fallbacks for layout that
has not been decoded. The exporters do not promise pixel fidelity, complete
feature coverage, or lossless round trips for 0.0.3.

## License

Apache-2.0.
