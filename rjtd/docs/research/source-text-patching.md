# Experimental original-source text patches

This page covers the fixed-size ASCII operation. The separate
[variable-length writer](../JTD-SAVE.md) has different preservation guarantees.
General editing and
saving for use in Ichitaro remain unverified.

## Supported local operation

`Document::prepare_original_ascii_replacement` accepts an exact `TextSourceSpan`,
expected original text, replacement text and output byte limit. The profile is:

- One direct, uncompressed `/DocumentText` stream in an archived original CFB.
- A range wholly inside one original `DocumentTextFlowKind::Text` event.
- Nonempty ASCII alphanumerics with equal UTF-16 length; byte/unit coordinates
  must agree, and both the flow and original stream must match the expectation.
- Strict CFB acceptance, complete exactly sized sector chains, and no shared
  stream allocations or overlap with container metadata/root mini-stream storage.

The operation maps mini/regular logical bytes to original physical sectors. It
changes only the returned physical ranges; all directory bytes, unknown streams,
padding and trailers outside those ranges remain identical. It returns a candidate
without modifying the original archive or application model. It does not serialize
current fallback edits, update layout/cached text, reallocate streams, change
lengths, support arbitrary Unicode substitution, or recompress JTTC.

The low-level core byte-patch API provides container mechanics only. Passing its
checks does not establish JTD field semantics. No viewer/CLI Save command uses
these experimental operations.

## Evidence so far

Synthetic regressions cover mini/regular sector crossings, expected-byte mismatch,
invalid spans and overflow, output limits, shared/cyclic allocations, unknown
streams/tails, regular text streams and ASCII ranges after a surrogate pair.
Accepted mutation inputs exercise original retention, directory-ID recovery and
eligible patch/reparse invariants. These are bounded tests, not exhaustive fuzzing.

Three private native JTD/JTT inputs each produced a candidate differing in exactly
one file byte. Local parsing recovered the changed text while every other logical
stream and directory entry remained equal. The fourth, compressed JTTC input was
explicitly rejected for patching. The native application has not reopened these
candidates; cached layout and application acceptance therefore remain unverified.

## Native gates and additional documents

| Next gate | Required observation | Why local parsing is insufficient |
| --- | --- | --- |
| Existing candidate acceptance | Recreate each fixed patch from the already-held original; verify source/candidate hashes, open without repair, save separately and reopen with exact expected text | A parser can accept bytes that the native application rejects or repairs |
| Equal-length reference edit | Native-authored `ALPHA` baseline and a native `BRAVO` replacement, same font/paragraph/settings; retain original bytes and independently recorded text | Reveals which saved caches, widths or other records the native application changes |
| Length-changing edit | A separate native `ALPHA` → `BRAVOX` pair with fixed surrounding paragraphs | Stream allocation, content counts, style runs and source addresses may need updates |
| Unicode expansion | Separately controlled Japanese/supplementary-character variants, recording UTF-16/scalar positions | Equal visible character counts do not imply equal source-unit lengths |
| Fields/objects | Isolated bookmark/note/inline-object contrasts with exact native selection/setting provenance | Addresses, cached text and placement semantics remain undecoded |

Do not combine multiple changes into one contrast or substitute reference-PDF
coordinate fitting for source evidence. Record authoring application/version,
settings, exact original/candidate hashes, text derivation, warnings/repairs and
native save/reopen results. Native acceptance alone does not prove full layout
fidelity, unrelated-version support or lossless regeneration.

Private candidate files and exact patch recipes remain outside tracked fixtures.
Their preservation or local testing does not establish redistribution rights.
