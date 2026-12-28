# rjtd-cli

Command-line inspection and export tools for Ichitaro JTD documents.

`rjtd-cli` installs the `rjtd` executable from the
[OpenJTD](https://github.com/OpenJTD/rjtd) Rust workspace. It combines
`rjtd-core`, `rjtd-model`, and `rjtd-export` for end-user inspection and
developer-focused format diagnostics.

## Developer preview

Version 0.0.3 is an experimental developer preview. Command names, output
schemas, and library behavior may change in any later 0.0.x release.

For the difference between the published 0.0.3 packages and `dev`, see
the [changelog](https://github.com/OpenJTD/rjtd/blob/dev/rjtd/CHANGELOG.md).
The [feature status](https://github.com/OpenJTD/rjtd/blob/dev/docs/FEATURE-STATUS.md)
and [validation record](https://github.com/OpenJTD/rjtd/blob/dev/docs/VALIDATION.md)
describe the development branch.

## Role in OpenJTD

`rjtd-cli` is the end-user and investigator boundary: it reads files through
`rjtd-core`, builds document views with `rjtd-model`, and writes output through
`rjtd-export`. Prefer the library crates when embedding OpenJTD; this binary's
diagnostic commands and tabular output are intentionally not a stable API.

## Install

```sh
cargo install rjtd-cli --version 0.0.3 --locked
```

## Common commands

```sh
rjtd --help
rjtd info document.jtd
rjtd cat document.jtd
rjtd text-map document.jtd
rjtd export document.jtd --format json
rjtd export document.jtd --format md
rjtd export document.jtd --format text
rjtd export document.jtd --format html
rjtd export document.jtd --format pdf -o document.pdf
```

For the [development CLI](https://github.com/OpenJTD/rjtd/blob/dev/rjtd/docs/CLI-DIAGNOSTICS.md),
run `cargo run --locked -p rjtd-cli -- cat document.jtd` from the `rjtd/`
workspace. The examples above invoke the installed binary.

## Saving copies on dev

Build from the development workspace. Use
`rjtd save-jtd source.jtd --text body.txt -o copy.jtd` with a UTF-8 file
based on `rjtd cat`. Choose a new path and retain the original.
The [save guide](https://github.com/OpenJTD/rjtd/blob/dev/rjtd/docs/JTD-SAVE.md)
covers `--new`, exact `--replace` ranges and unverified native compatibility.
For a named body, `--font 16 '東京' 'Hiragino Sans'` assigns a family to the
verified literal beginning at UTF-16 unit 16. Repeat the option for disjoint
ranges. Only names are saved. Keep font files on the viewing machine.

## Reading output on dev

- `cat` preserves source line breaks and includes two-digit tatechuyoko
  when the model verifies the paired inline records. `text-tokens` shows
  the original skipped inline values.
- Plain text writes body paragraphs. Markdown and HTML also retain a
  uniquely linked footnote. Use HTML for ruby markup.
- Text formats and JSON go to standard output. Native PDF export needs
  `-o` or `--output`. If the linked note cannot be placed, the command
  can succeed and warn on standard error after writing the PDF.
- Check standard error for incomplete input. Recovery can return a
  readable prefix even if the declared length or final record is damaged.

For split tokens, `text-map` prints physical ranges in reading order with
`fragment=1/2`, `fragment=2/2` and so on. Only the first row previews the
complete token. A physical range can precede the previous row in storage.

The CLI also exposes low-level stream, sector-chain, text-position, style,
layout, and object probes. Those commands are reverse-engineering diagnostics;
their `Candidate`, `Unknown`, and `Diagnostic` classifications are not stable
document semantics. JSON fields marked `decoded: false` retain evidence but do
not assert a completed interpretation.

## Format and output limits

The workspace has exercised the CLI with observed `.jtd`, `.jtt`, and `.jttc`
files. Input larger than 64 MiB is rejected before a full read. JSON fields
marked `decoded: false` preserve evidence without claiming that the associated
layout, style, or object meaning is known. Text and export output can therefore
be partial or use conservative fallbacks.

In 0.0.3, long indexed documents can have different page breaks and PDF
output can omit ruby readings at line breaks. The development branch
addresses both cases for supported inputs. Compare the result with the
original when line or page placement matters.

## License

Apache-2.0.
