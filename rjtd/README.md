# rjtd

Rust toolset and document-engine workspace for OpenJTD

## Role

`rjtd` is the Rust toolset for OpenJTD. It analyzes and processes the JTD
document format used by the Japanese word processor Ichitaro, and it provides
the current parser, model, export, CLI, WASM, and app-core integration
components.

This folder is the implementation workspace in `OpenJTD/rjtd`. OpenJTD is the
shared research umbrella; rjtd and Tika JTD+ remain independent implementations.
Shared RFC review takes place in [OpenJTD/spec](https://github.com/OpenJTD/spec).

The overall project charter and ecosystem plan follow the top-level [docs/CHARTER.md](../docs/CHARTER.md).

## 0.0.3 Developer Preview

The five published 0.0.3 crates are `rjtd-core`, `rjtd-model`, `rjtd-export`,
`rjtd-cli` and `rjtd-wasm`. The workspace keeps `rjtd-testkit` internal.
See the [changelog](CHANGELOG.md) for release history and
[RELEASING.md](RELEASING.md) for the publication order.

| Build | What to expect |
| --- | --- |
| [`rjtd-v0.0.3`](https://github.com/OpenJTD/rjtd/tree/rjtd-v0.0.3) | Recovers text, ruby bases and supplementary characters split across indexed body parts. Page breaks can differ from the original and a wrapped reading can be missing in PDF. |
| [`dev` after 0.0.3](CHANGELOG.md#unreleased) | Uses saved horizontal rows and pages when the source ranges agree, keeps wrapped ruby readings and improves table order, notes and PDF text extraction. See [validation](../docs/VALIDATION.md) for the limits. |

The package version is still `0.0.3` on this development revision. To
identify a source build in a report, include `git rev-parse HEAD` and
the command you ran. Use `cargo run` from this directory to test the
checkout even when another `rjtd` is on your path.

Observed `.jtd`, `.jtt`, and `.jttc` files are supported to different degrees.
The implementation is not a complete Ichitaro format specification. Values
named `Candidate`, `Unknown`, or `Diagnostic`, and JSON fields marked
`decoded: false`, retain reverse-engineering evidence without claiming final
semantics. All public APIs and command output schemas may change in later
0.0.x releases.

## JTD Native Engine and Design References

JTD source data and reproducible observations govern interpretation and the
model. Other office implementations are optional references when they help
resolve a concrete problem and their use is permitted. No external project's
model, dependency choices, or API parity is an acceptance criterion.
See the [architecture](../docs/ARCHITECTURE.md).

## Architecture Policy

`rjtd` separates source parsing, model ownership, and output through these layers.

```text
Document File
      │
      ▼
Container Layer
      │
      ▼
Stream Layer
      │
      ▼
Record Layer
      │
      ▼
Document Model
      │
      ├──── Plain Text / Markdown Export
      ├──── HTML Export
      ├──── JSON Export
      └──── App Core / SVG / PDF Export
```

Every feature must be implemented through these layers. No exporter may read source data directly. Exporters must go through the Document Model.

`rjtd-model::DocumentCore` provides loading, page queries, SVG/HTML rendering,
layer diagnostics, and basic body-text editing, search, selection, clipboard,
and snapshots. Source byte/unit spans are retained where parsed. The
`rjtd-wasm::JtdDocument` wrapper exposes the existing viewer browser API.
`JtdDocument` is the canonical name; the Rust `HwpDocument` alias and generated
JS compatibility exports remain after consumer and generated-binding checks.
See the [dated compatibility review](../docs/VALIDATION.md#wasm-naming-and-compatibility-review-2026-10-08).
API count is not a JTD feature-completion criterion.

The [JTD save guide](docs/JTD-SAVE.md) covers the development CLI, model and
WebAssembly APIs. Save supported Unicode edits to a new file and keep the
original until a native application has verified the result.

Many advanced formatting, table/cell, object, header/footer, and note methods
still return defaults, no-hit results, or no-op results. Some setting methods
return success without persisting decoded JTD settings. These compatibility
surfaces do not establish native editing or save support. HWP/HWPX export
returns empty bytes; `exportHwpVerify` reports that conversion is unimplemented.

The CLI and `rjtd-export` can write HTML paragraphs, ruby markup and a
linked footnote. The app's clipboard uses a separate path with limited
rich-text support. See the [output guide](docs/CLI-DIAGNOSTICS.md#choosing-an-output)
for differences between formats.

## Document Model First

Parsers produce a `Document`. Exporters consume the model. For inspection
without rendering, build `rjtd-model` with `--no-default-features`. The
`rendering` feature provides `DocumentCore` and the page APIs. See the
[model feature table](crates/rjtd-model/README.md#build-configurations)
for the available combinations.

## Unknown Preservation Rule

Never discard data that has not yet been analyzed.

```text
UnknownRecord
UnknownBlock
UnknownStyle
UnknownObject
```

This prevents data loss during reverse engineering.

## Default Resource Limits

The public parser surfaces reject source input larger than 64 MiB. LH5 members
reject declared output larger than 256 MiB; above a 1 MiB allowance, output must
also remain within 256 times the packed member size. Browser canvas rendering is
limited to 16,384 pixels per dimension and 64 MiPixels in total.

These are pre-stable safety ceilings, not compatibility guarantees. Stream,
record, embedded-image, and page construction use one `ParseLimits`-backed
resource budget for each limits-aware document load. The default budget caps
1,024 distinct CFB stream paths and 64 MiB of their cumulative accounted bytes;
65,536 retained frame or embedding records and 64 MiB of their record bytes;
1,024 retained images and 64 MiB of their retained payload/envelope bytes;
and 65,536 pages with 1 Mi retained page lines. Embedded-image width, height,
and cumulative header-derived pixels are also bounded at 16,384, 16,384, and
64 MiPixels.

Strict CFB streams are charged from declarations; lenient recovery uses bytes
reachable through the sector chain. Duplicate paths are counted once, and
actual reads are checked against that accounting. Image dimensions
come from PNG, GIF, BMP, or JPEG headers before retained payload/envelope
clones. These limits cover the source data and header dimensions. The
default CLI and export builds also enable `bitmap-images` during rendering.
Budget separately for decoded image memory. The WASM crate requests
`rendering` alone. Process untrusted documents in a constrained environment
and report possible bypasses through the [security policy](../SECURITY.md).

## Workspace Layout

```text
rjtd/
├── crates
│   ├── rjtd-core
│   ├── rjtd-model
│   ├── rjtd-export
│   ├── rjtd-cli
│   ├── rjtd-wasm
│   └── rjtd-testkit
├── docs
├── licenses/wasm
├── samples
├── fuzz
├── tests
└── tools
```

The six crates and their tests live under `crates/`. See `docs/` for the CLI
and research guides and [`licenses/wasm/`](licenses/wasm/) for the WebAssembly
distribution notices. The top-level `fuzz/`, `samples/`, `tests/` and `tools/`
directories are placeholders.

## Commands

```sh
cargo fmt --all --check
cargo check --workspace --locked
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
```

## CLI and Development Documentation

Run these commands from this workspace. The [CLI guide](docs/CLI-DIAGNOSTICS.md)
explains the available outputs, warnings and diagnostic commands.

```sh
cargo run --locked -p rjtd-cli -- --help
cargo run --locked -p rjtd-cli -- info path/to/document.jtd
cargo run --locked -p rjtd-cli -- cat path/to/document.jtd
cargo run --locked -p rjtd-cli -- export path/to/document.jtd --format json
cargo run --locked -p rjtd-cli -- export path/to/document.jtd --format pdf -o output.pdf
```

Current scope is in [feature status](../docs/FEATURE-STATUS.md), executed checks
and divergences in [validation](../docs/VALIDATION.md), future sequence in the
[roadmap](../docs/ROADMAP.md), and actionable tasks in [TODO](../TODO.md).
Detailed source/implementation research is indexed [here](docs/research/README.md).
