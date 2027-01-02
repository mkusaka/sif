# Releasing

1. Set the version in `Cargo.toml` (the workspace package and its path
   dependencies), run `cargo check` to update `Cargo.lock`, and push to `main`.
2. Wait for CI, and run the `Release` workflow by hand to build and package every
   target without publishing.
3. Push the tag `vX.Y.Z`. It has to match the version in `Cargo.toml`.

The workflow tests the tag, builds the four targets with `scripts/pgo-build.py`
(a profile-guided build, trained on the commands of `scripts/instructions.py`),
publishes an immutable release with checksums and build attestations, and sends
the formula rendered from `packaging/homebrew/sif.rb` to `mkusaka/homebrew-tap`.

The last step needs the secret `HOMEBREW_TAP_TOKEN` in the `release` environment:
a fine-grained token for the tap repository with write access to its contents.

`sif --version` prints the version of sif only. The fzf version and revision that
the port follows are in the [porting guide](porting.md).

The Linux binaries are linked statically with musl, and the workflow fails if they
need a shared library. These builds use mimalloc, as the allocator of musl takes up
to 1.9 times the instructions in `scripts/instructions.py`.

Searching a million lines on the CI runners, they took 1–5% (Arm) and 17–56% (x86-64)
less time than the glibc builds, and about 30% more memory (200 instead of 160 MB).
