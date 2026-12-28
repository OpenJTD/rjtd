# rjtd

Read Ichitaro documents (`.jtd`, `.jtt`, and `.jttc`) in Rust, extract text,
or export pages to PDF. [Open the browser viewer](https://openjtd.github.io/rjtd/)
or [try the CLI](#rjtd-quick-start).

一太郎の文書は[ブラウザ版](https://openjtd.github.io/rjtd/)にドラッグ＆ドロップして開けます。
本文を取り出すには、[CLI](#rjtd-quick-start) をインストールして `rjtd cat 文書.jtd` を実行してください。

`rjtd` is an independent implementation within the OpenJTD research ecosystem.
OpenJTD is the shared umbrella for JTD research, specifications, and validation
materials; rjtd and Tika JTD+ retain their own implementation goals. The
current phase focuses on a Rust toolset that builds the components
needed to get there: container inspection, text extraction, document modeling,
export, and viewer integration. The longer-term technical milestone is a
practical JTD engine that can support faithful layout rendering and editing.

Shared work lives in [OpenJTD/spec](https://github.com/OpenJTD/spec) and
[OpenJTD/corpus](https://github.com/OpenJTD/corpus). Organization policy
discussions use `community`, which remains private during initial setup;
`corpus-private` holds only material permitted for collaborator sharing.
The initial shared policy and manifest formats are drafts for joint review.
This repository's implementation, release flow, and local research records
remain independent.

## Current rjtd Components

- CFB/OLE container inventory for `.jtd`, `.jtt`, and `.jttc` files, including
  lenient fallback handling for malformed files.
- Text extraction from observed `/DocumentText` streams.
- Observed `.jttc` `JustCompressedDocument` and `-lh5-` payload support.
- Embedded `SsmgV.01` / `TextV.01` fragment recovery for files without a named
  `/DocumentText` stream.
- Text-oriented Document Model output as plain text, Markdown, JSON, basic HTML,
  and PDF with limited diagnostic layout projections.
- Diagnostic parsers for `/DocumentTextPositionTables`, `/LineMark`,
  `/PageMark`, `/PaperMark`, and object/control marker research.
- WASM bindings and a static browser viewer with page navigation and a text tab.

## Why OpenJTD matters

Ichitaro's proprietary JTD, JTT, and JTTC formats contain documents that may
need to remain readable beyond the software that created them. OpenJTD pairs
an Apache-2.0 Rust implementation (`rjtd`) with public specification notes,
making format research and compatibility work inspectable and reusable for
digital preservation, accessibility, and interoperability.

The project is intentionally conservative with untrusted documents: `rjtd`
separates observed/decoded behavior from experimental research, preserves
unknown structures where possible, and treats parser crashes, hangs, malformed
output, and excessive resource use as security concerns. It is not yet a
complete renderer or editor; see [Project Status](#project-status) and the
[roadmap](docs/ROADMAP.md) for the current limits.

## rjtd Quick Start

To install the published **0.0.3 developer preview**, run
`cargo install rjtd-cli --version 0.0.3 --locked`. This installs the `rjtd`
command. For the [changes since 0.0.3](rjtd/CHANGELOG.md#unreleased),
run the CLI from a `dev` checkout. Both Cargo manifests specify `0.0.3`.
Include the commit ID from `git rev-parse HEAD` when reporting results
from a source build.

From the repository root, use Rust 1.88 or later and replace the sample path
with a document you can read.

```sh
cd rjtd
cargo run --locked -p rjtd-cli -- info path/to/document.jtd
cargo run --locked -p rjtd-cli -- cat path/to/document.jtd
cargo run --locked -p rjtd-cli -- export path/to/document.jtd --format text
cargo run --locked -p rjtd-cli -- export path/to/document.jtd --format md
cargo run --locked -p rjtd-cli -- export path/to/document.jtd --format html
cargo run --locked -p rjtd-cli -- export path/to/document.jtd --format json
cargo run --locked -p rjtd-cli -- export path/to/document.jtd --format pdf -o output.pdf
```

Use `cat` for source line breaks, `--format text` for body paragraphs and
Markdown or HTML to include a supported linked note. Text formats write to
standard output. PDF requires a file path. Check standard error for
[recovery and omission warnings](rjtd/docs/CLI-DIAGNOSTICS.md#choosing-an-output).

If rjtd helped you open an old Ichitaro file, we’d appreciate a
[star on GitHub](https://github.com/OpenJTD/rjtd).

## Repository Layout

- [`rjtd/`](rjtd/) - Rust toolset and workspace for the current OpenJTD
  components: core engine, CLI, exporters, WASM wrapper, and test helpers.
- [`docs/`](docs/) - charter, architecture, roadmap, and research policy.
- [`rjtd-testdata/`](rjtd-testdata/) - Rust regression fixtures, local sample inputs, and generated PDF artifacts.
- [`openjtd.github.io/`](openjtd.github.io/) - static WASM viewer and GitHub Pages assets.

## Documentation

We maintain the implementation guides and research records in English.
Update the relevant document below and link to it from other pages.
Local Korean working copies (`*.ko.md`) remain ignored by Git.

| Question | Maintained document |
| --- | --- |
| What works, and within which limits? | [Feature status](docs/FEATURE-STATUS.md) |
| What changed since the release? | [Changelog](rjtd/CHANGELOG.md#unreleased) and [release guide](rjtd/RELEASING.md) |
| How do I open a file in the browser? | [Viewer guide](openjtd.github.io/README.md) |
| What was actually checked? | [Validation](docs/VALIDATION.md) |
| What should be done next? | [TODO](TODO.md); [roadmap](docs/ROADMAP.md) owns sequence and acceptance criteria |
| What are the project and code boundaries? | [Charter](docs/CHARTER.md); [architecture](docs/ARCHITECTURE.md) |
| How are the workspace and CLI used? | [Workspace guide](rjtd/README.md); [CLI diagnostics](rjtd/docs/CLI-DIAGNOSTICS.md) |
| How are interpretation checks reproduced? | [Fixture guide](rjtd-testdata/README.md); [minimum interpretation set](rjtd-testdata/INTERPRETATION.md) |
| Where are format claims and implementation evidence? | [Shared RFCs](https://github.com/OpenJTD/spec#shared-rfcs) and [rjtd research records](rjtd/docs/research/README.md) |

To refresh the PDFs in `rjtd-testdata/pdf-output/` from local samples, run
the following command from the repository root.

```sh
scripts/regenerate-pdf-output.sh
```

Keep dated results, sample counts, open hypotheses and counterexamples in
their original context. Record new checks separately.

The [research index](rjtd/docs/research/README.md) distinguishes active profiles
from historical records.

[OpenJTD/spec](https://github.com/OpenJTD/spec) maintains the shared format RFCs.
Submit shared format findings there with claim-level evidence. The
[RFC import ledger](https://github.com/OpenJTD/spec/blob/main/IMPORTS.md)
explains the relationship to the original rjtd drafts. Redistributable shared
inputs live in [OpenJTD/corpus](https://github.com/OpenJTD/corpus).

## Design Reference

JTD source data and reproducible observations govern the model and behavior.
Other office implementations may be consulted when useful and permitted;
their architecture, addressing, dependencies, and API coverage are not project
requirements. See the [architecture](docs/ARCHITECTURE.md) for interpretation,
rendering, and application boundaries.

## Project Status

The development tree reads and renders [supported document profiles](docs/FEATURE-STATUS.md#changes-since-003)
and can [save experimental JTD copies](rjtd/docs/JTD-SAVE.md) with
variable-length Unicode edits. Keep your original. The copies reopen in
rjtd. Native Ichitaro acceptance, full layout fidelity and general editing
remain unverified. See the [validation record](docs/VALIDATION.md) for
tested inputs and known differences.

Interpretation/rendering separation is complete within the current model
features. A [portable minimum interpretation set](rjtd-testdata/INTERPRETATION.md)
now runs without private inputs. Next work expands native/version evidence,
resolves remaining source rules, and verifies edited documents in Ichitaro.
See the [roadmap](docs/ROADMAP.md).

## Contributing and Security

See [CONTRIBUTING.md](CONTRIBUTING.md) for the Apache-2.0 and DCO contribution
terms, clean-room research rules, pull request flow, and sample provenance
requirements. Report possible vulnerabilities privately by following
[SECURITY.md](SECURITY.md); do not disclose vulnerability details in a public
issue or pull request.

## Support

Community help is best effort. For separately scoped paid engineering inquiries,
contact [the maintainer on Upwork](https://www.upwork.com/freelancers/eojinkim).
See [SUPPORT.md](SUPPORT.md) for boundaries; security reports follow
[SECURITY.md](SECURITY.md).

## License

OpenJTD-authored source code and documentation are licensed under the
[Apache License, Version 2.0](LICENSE).

Bundled sample and test-input documents, and other third-party materials, may
be subject to separate rights or terms. This license notice does not grant
rights to those materials.

Generated output may be distributed only when the rights in its input material
allow it; Apache-2.0 does not grant rights in input content represented by that
output. “Ichitaro”, “一太郎”, “JustSystems”, and other third-party names are
used descriptively to identify the document format or compatibility target, not
to imply affiliation with or endorsement by their respective owners. See
[THIRD_PARTY.md](THIRD_PARTY.md) for the boundary for local reference material.
