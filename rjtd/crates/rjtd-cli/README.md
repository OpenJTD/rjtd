# rjtd-cli

Command-line inspection and export tools for Ichitaro JTD documents.

`rjtd-cli` installs the `rjtd` executable from the
[OpenJTD](https://github.com/OpenJTD/rjtd) Rust workspace. It combines
`rjtd-core`, `rjtd-model`, and `rjtd-export` for end-user inspection and
developer-focused format diagnostics.

## Developer preview

Version 0.0.3 is an experimental developer preview. Command names, output
schemas, and library behavior may change in any later 0.0.x release.

The source checkout may include unreleased development after the dated 0.0.3
release. See [feature status](../../../docs/FEATURE-STATUS.md) and
[validation](../../../docs/VALIDATION.md) for current scope, and the
[changelog](../../CHANGELOG.md) for the release record. The
[architecture](../../../docs/ARCHITECTURE.md) describes planned interpretation/
rendering separation; this documentation does not implement that migration.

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

`cat` preserves source line breaks and includes two-digit tatechuyoko
values when the document model verifies the paired inline records.
Use `text-tokens` to inspect the original skipped inline tokens.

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

Check conversions against the source. Long indexed documents can have
different page breaks and PDF output can omit ruby readings at line breaks.

## License

Apache-2.0.
