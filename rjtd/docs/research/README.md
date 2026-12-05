# rjtd Research and Implementation Records

These records own CLI commands, Rust APIs, model/JSON contracts, rendering
approximations, regressions, and resource limits. Each numbered record starts with its current
scope and then preserves the detailed pre-separation mixed research record.
Historical capability, policy, and hypothesis statements are not current
format contracts. Original observations and counterexamples are retained,
along with fixed-commit links to the prior documents.

[OpenJTD/spec](https://github.com/OpenJTD/spec#shared-rfcs) maintains the shared format RFCs.
The [import ledger](https://github.com/OpenJTD/spec/blob/main/IMPORTS.md) explains how the original
drafts relate to the shared series. The research record numbers below retain
the original rjtd numbering. See the
[interpretation/rendering design](../../../docs/ARCHITECTURE.md) for implementation boundaries.

## Active Implementation Profiles

| Profile | Contract or reproduction guide | Executed evidence |
| --- | --- | --- |
| Portable interpretation and malformed inputs | [Minimum interpretation set](../../../rjtd-testdata/INTERPRETATION.md) | [Dated checks](../../../docs/VALIDATION.md#portable-interpretation-and-bounded-mutation-checks-2026-10-18) |
| Immutable original CFB retention | [Model source archive API](../../crates/rjtd-model/README.md#primary-rust-api) | [Original CFB preservation](../../../docs/VALIDATION.md#original-cfb-preservation-2026-10-18) |
| Restricted original-source text replacement | [Source-text patch profile and native gates](source-text-patching.md) | [Patch and hardening checks](../../../docs/VALIDATION.md#restricted-source-patches-and-cfb-hardening-2026-10-18) |

These profiles describe implementation contracts. Native text equality, local
CFB reparse, native application acceptance, layout fidelity, and save/reopen
remain separate evidence gates. Use [TODO](../../../TODO.md) for active work;
do not add competing task lists to the preserved records below.

## Numbered Research Records

| Original number | English record | 日本語記録 | Related shared RFCs |
| --- | --- | --- | --- |
| 0001 | [JTD Container Inventory](0001-container.md) | [JTD Container Inventory](0001-container.ja.md) | [OpenJTD RFC 0001](https://github.com/OpenJTD/spec/blob/main/rfc/0001-container.md) |
| 0002 | [Historical Ichitaro Filter Metadata](0002-ichitaro-openoffice-filter.md) | [Historical Ichitaro Filter Metadata](0002-ichitaro-openoffice-filter.ja.md) | Historical filter research |
| 0003 | [DocumentText Content and Associated Records](0003-document-text.md) | [DocumentText Content and Associated Records](0003-document-text.ja.md) | [OpenJTD RFC 0002](https://github.com/OpenJTD/spec/blob/main/rfc/0002-document-text.md) |
| 0004 | [Implementation Model Export Record](0004-document-model-export.md) | [Implementation Model Export Record](0004-document-model-export.ja.md) | rjtd implementation contracts |
| 0005 | [JTTC JustCompressedDocument Container](0005-jttc-just-compressed-document.md) | [JTTC JustCompressedDocument Container](0005-jttc-just-compressed-document.ja.md) | [OpenJTD RFC 0003](https://github.com/OpenJTD/spec/blob/main/rfc/0003-compressed-container.md) |
| 0006 | [DocumentText Position Tables and Bookmark Names](0006-document-text-position-tables.md) | [DocumentText Position Tables and Bookmark Names](0006-document-text-position-tables.ja.md) | [OpenJTD RFC 0004](https://github.com/OpenJTD/spec/blob/main/rfc/0004-position-tables-and-bookmarks.md) |
| 0007 | [Layout Marks and Page Instructions](0007-layout-mark-streams.md) | [Layout Marks and Page Instructions](0007-layout-mark-streams.ja.md) | [OpenJTD RFC 0005](https://github.com/OpenJTD/spec/blob/main/rfc/0005-layout-marks-and-pages.md) |
| 0008 | [Object Streams, Anchors, and Paint Candidates](0008-object-stream-candidates.md) | [Object Streams, Anchors, and Paint Candidates](0008-object-stream-candidates.ja.md) | [OpenJTD RFC 0006](https://github.com/OpenJTD/spec/blob/main/rfc/0006-object-streams-and-anchors.md) and [OpenJTD RFC 0009](https://github.com/OpenJTD/spec/blob/main/rfc/0009-embedded-payloads.md) |
| 0009 | [DocumentText Record Framing and Ruled-Line Flow](0009-document-text-paragraph-record.md) | [DocumentText Record Framing and Ruled-Line Flow](0009-document-text-paragraph-record.ja.md) | [OpenJTD RFC 0007](https://github.com/OpenJTD/spec/blob/main/rfc/0007-records-and-ruled-flow.md) |

A public comparison needs permitted inputs and sufficient reproduction steps.
Local filenames and historical sweep counts are not public fixture grants.
Read the preserved mixed records as research history; extract format claims
with their evidence, rights, and applicable scope before shared publication.

## Historical Reference Notes

[Historical external-reference record](legacy-office-reference.md). Superseded reference and compatibility policy with accumulated observations. It is historical material, not current development instructions.

## Development Guides and Archives

- [CLI diagnostics](../CLI-DIAGNOSTICS.md): selected current investigation commands and output limits.
- [Complete historical backlog](legacy-backlog.md): original M1–M6 experiments, open tasks, and counterexamples; current order is in the root TODO.
- [Recorded implementation development](legacy-implementation-overview.md): the detailed narrative moved from the workspace README.
- [Initial release procedure](legacy-release-0.0.1.md): historical first-publication instructions, superseded by current release preparation.

Current capabilities and evidence are maintained in [feature status](../../../docs/FEATURE-STATUS.md)
and [validation](../../../docs/VALIDATION.md). Historical numbers and instructions are not refreshed by a document move.
