# rjtd Release Preparation

The five public packages listed [below](#package-boundary-and-order) were
published as **0.0.3** on 2026-12-27 from
[`rjtd-v0.0.3`](https://github.com/OpenJTD/rjtd/tree/rjtd-v0.0.3).
The [unreleased changes](CHANGELOG.md#unreleased) still use that version in
the workspace. Choose a new version and align the manifests and lockfile
before checking the next candidate. Preflight rejects a published version.

The [changelog](CHANGELOG.md) preserves earlier releases. The
[first-release procedure](docs/research/legacy-release-0.0.1.md) describes
the original 0.0.1 publication.

## Version-aware Preflight

The [preflight script](../scripts/release-preflight.sh) reads the target
version and each internal dependency version from locked Cargo package IDs.
It checks that crates.io has no entry for the target version and that each
required dependency version is already indexed. The check does not reserve
a name, verify ownership or authorize publication.

The script inspects the package contents and runs `cargo publish --dry-run`
against `crates-io` using a fresh temporary Cargo home without registry tokens.
It never uploads. It rejects `rjtd-testkit` and dirty checkouts. Use
`--allow-dirty` only to inspect a local candidate. The script removes the
temporary Cargo home and build directory on exit.

From the repository root, run the offline test to check the script itself.

```sh
python3 scripts/ci-test-release-preflight.py
```

It substitutes Cargo, curl and Git to test version checks, credential
isolation and failure handling. It makes no registry requests.

Once the next version is set, start the registry check and packaging dry
run with the first package from the repository root.

```sh
bash scripts/release-preflight.sh --package rjtd-core
```

Repeat for each dependent package when its exact dependencies are indexed.
Registry ownership and publication require separate checks.

## Branch and Source Invariants

Integrate development work on `dev`. Release from a clean checkout of a
reviewed `main` commit after its required quality checks pass. Preserve
unrelated checkouts and user commits.
The source tag, dated changelog, manifests, lockfile, and uploaded package
contents must identify the same release. Once a version is published, do not
move its source tag or try to overwrite the version.

## Package Boundary and Order

The public packages are `rjtd-core`, `rjtd-model`, `rjtd-export`, `rjtd-wasm`,
and `rjtd-cli`. `rjtd-testkit` remains internal with `publish = false`.
Use the dependency order core, model, export, WASM, CLI and confirm each exact
predecessor version is indexed before verifying/uploading a dependent.
Confirm the graph again if the implementation split changes crate boundaries.

## Candidate Verification

Run the following commands from `rjtd/` on the selected candidate.

```sh
cargo fmt --all --check
cargo check --workspace --locked
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked
cargo check -p rjtd-wasm --target wasm32-unknown-unknown --locked
```

Use the quality workflow and repository scripts to review LICENSE copies,
package contents, distribution notices and locked dependencies. Then run
preflight for each package. Record private inputs and skipped tests
separately. Passing these checks does not certify native layout fidelity.
After any local inspection, verify the clean release candidate.

## Publication Record

Date the reviewed changelog and create the immutable source tag before the
first upload. Keep all package uploads on that commit. Confirm the registry
outcome before retrying an ambiguous response or proceeding to a dependent.
If only some packages publish, keep the source tag and record which packages
succeeded and what blocked the others. Use a new version for any correction.

Use supported secret storage or interactive prompts. Keep credentials out
of commands, files and logs. Verify each package page, documentation build
and distribution notice. Check the [viewer deployment](../openjtd.github.io/README.md#build-and-deployment)
separately. Publishing a crate does not deploy the viewer.
