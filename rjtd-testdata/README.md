# rjtd-testdata

This space manages fixtures, expected outputs, and regression test data for verifying the rjtd implementation.

Track original sample documents separately from derived expected results.

`local-samples/` is available for personal files used during local manual checks.
[OpenJTD/corpus](https://github.com/OpenJTD/corpus) maintains redistributable
inputs for shared format research. Keep implementation-specific regression
fixtures and expected results with the rjtd tests that use them.

## Verification Tiers

The [portable interpretation guide](INTERPRETATION.md) provides a hashed synthetic
minimum set, source-only checks, explicit native/skipped reporting, and bounded
malformed-input targets. It does not require the private inputs below.

Run these commands from `rjtd/`:

```sh
# Workspace checks, including local tests when their inputs are available.
cargo test --workspace --locked --no-fail-fast

# Subset excluding test names that contain local_.
cargo test --workspace --locked --no-fail-fast -- --skip local_

# Explicit controlled-probe tests; requires the local source-y corpus.
cargo test -p rjtd-cli --test source_y_probe --locked -- --ignored
```

Synthetic fixtures are constructed in Rust tests. Many real-document tests use
untracked `local-samples/` files and return early if the source or reference PDF
is absent; some are explicitly ignored. Consequently, an `ok` result does not
always mean the sample assertions ran. Record the command, available input set,
and skipped cases when reporting results. Ensure cloud-placeholder files are
downloaded before a local run.

The source-y probe tests expect `local-samples/ichitaro-source-y-probe/`, including
its manifest and `corpus/baseline-sweep/` and `corpus/page01-grid/` directories.
Its local provenance notes distinguish native-authored documents from
RTF-import surrogates. Keep that distinction when promoting a decoding rule.
The obsolete top-level directory of the same name was only a manual guide;
the regression corpus remains under this local-samples path.
Native fixtures and source-y surrogate probes are different input sets.
The native CLI fixtures currently also reside under ignored
`local-samples/native-fixtures/`; their tests are explicitly ignored by default.
Project-authored text alone does not place the input or reference PDF in a
public checkout.
See [validation](../docs/VALIDATION.md) for the recorded 67-pair native batch.

The [regeneration script](../scripts/regenerate-pdf-output.sh) reads top-level
JTD-family files from `local-samples/` and writes same-stem PDFs to the ignored
`rjtd-testdata/pdf-output/` directory by default. Artifact tests use those
outputs. Fidelity checks also need trusted reference PDFs. The exporter tests
retain known pagination and orientation divergences. See the
[roadmap](../docs/ROADMAP.md#next-priorities) for expansion of public validation.

## Rights Boundary

Before committing a fixture or expected result, verify its provenance and
redistribution permission and retain any applicable notices. The root
Apache-2.0 license does not independently grant rights in test-input content or
in generated results that represent it. Local samples must remain local unless
their rights permit publication.
