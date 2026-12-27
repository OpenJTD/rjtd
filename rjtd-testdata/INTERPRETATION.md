# Reproducible interpretation checks

The local minimum set runs existing source-only model checks and three portable
regressions against self-authored synthetic bytes. It needs no private samples,
installed fonts, renderer, sibling corpus checkout, or native application.

From the repository root:

```sh
python3 scripts/test_check_interpretation.py
python3 scripts/check-interpretation.py --output /tmp/rjtd-interpretation.json
python3 scripts/check-malformed-inputs.py --output /tmp/rjtd-mutations.json
```

Use `--offline` after the locked Cargo dependencies have been cached. The fixture
[manifest](../rjtd/crates/rjtd-model/tests/fixtures/interpretation/manifest.json)
records exact input hashes, byte recipes, authoring kind, expected observations,
and counterexamples. Test-source hashes identify the inline recipes in the
existing style/query checks. The report records the source revision, dirty state,
Cargo version, command, and each executed, missing, skipped or failed assertion.
An ignored or absent selected test fails the portable tier. Missing or corrupted
fixture bytes also fail it. `unsupported` lists claims the set does not test.

For a source snapshot without `.git`, pass `--root PATH --revision SOURCE_ID`.
The revision must identify the exported source; test-source and input hashes
remain in the report. A successful local copy is reproducibility evidence for
these checks, not independent confirmation of format semantics.

## Meaning and limits

The two `.bin` files are logical DocumentText fragments, not native JTD files.
The CFB regression wraps a fragment and literal unknown `/Footnote` bytes using
the existing `cfb` test dependency. All fixture bytes and expected text are
self-authored under the repository's Apache-2.0 license. No font is embedded.

The set verifies UTF-16 source ranges including a surrogate pair, declared
content versus a style-tail counterexample, retained source flow and supported
auxiliary bytes, source font/style candidates, ambiguity rejection, and queries
that do not invent layout. It does not prove native layout, version coverage,
editing or round trips. The current parser retains selected source streams;
arbitrary unrecognized CFB streams are not all retained by this contract.
Complete container preservation remains a prerequisite for lossless saving.

## Optional private native text tier

No native input is silently discovered. Without `--native-manifest`, this tier
reports `skipped`. Add `--require-native` to fail when native cases are not all
executed successfully. A supplied missing input or hash/text mismatch fails the
run even without that flag. Imported or unversioned inputs report `unsupported`.

Use a **local**, implementation-specific manifest; this does not define a shared
OpenJTD schema. Paths are relative to the manifest directory and must stay inside
it. For example:

```json
{
  "scope": "rjtd-local-native-text-v1",
  "cases": [{
    "id": "native-minimum-001",
    "kind": "native-authored-document",
    "distribution": "private-local",
    "authoring_version": "exact native application version",
    "path": "native-minimum-001.jtd",
    "sha256": "SHA256_OF_ORIGINAL_BYTES",
    "expected_text_path": "native-minimum-001.cli.txt",
    "expected_text_sha256": "SHA256_OF_EXPECTED_CLI_STDOUT"
  }]
}
```

```sh
python3 scripts/check-interpretation.py --native-manifest /path/to/local/manifest.json --require-native
```

Expected text is exact UTF-8 CLI stdout, including final newlines; no whitespace
or CRLF normalization occurs. Record how that expectation was derived from the
authored text. SHA256 identity does not establish native authorship by itself.
Keep the application/version, settings, creation/reopen observations and reference
PDF alongside the private inputs. This tier checks text only, not PDF fidelity.
Reports contain hashes/status, not the actual private text. Publication rights
and native authoring must be established separately.

## Bounded malformed-input targets

`fuzz_interpretation` is an executable stdin/file target with `document` and
`document-text` modes. It uses existing dependencies and a source-only model.
Expected parser rejection exits successfully; assertions, process failures and
timeouts fail the mutation runner and preserve the failing synthetic input.

```sh
cd rjtd
cargo build -p rjtd-model --example fuzz_interpretation --no-default-features --locked
target/debug/examples/fuzz_interpretation document /path/to/input.jtd
target/debug/examples/fuzz_interpretation document-text /path/to/stream.bin
```

The Python runner uses five public synthetic seeds (mini/regular CFB and three text
streams), six fixed boundary inputs and a reproducible mutation sequence for each
seed. The row-frame seed includes embedded markers, a cell and an excessive item count. Each input gets its own
process timeout. Generated CFB seeds are replayed and must be byte-identical;
storage timestamps are excluded from these seeds. `--root` and `--revision` allow
a recorded physical source snapshot. Parsing is capped at 128 KiB input and 256 KiB total decompressed
and stream bytes, with additional record/image limits. Text-map targets assert
ordered, bounded byte/UTF-16 ranges, record boundaries and agreement with extracted text. Rendering
and fonts are not initialized. Accepted document inputs also check original-byte
retention and bounded directory-ID reads; eligible ASCII patches must reparse and
preserve every byte outside their physical patch ranges. This smoke check is not coverage-guided fuzzing,
an exhaustive robustness proof, or validation of native layout.
