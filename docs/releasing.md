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

`sif --version` prints the fzf version that the port follows, then its own:
`0.77 (sif 0.1.0)`. The Linux binaries are built on the oldest runner image; the
workflow fails if they need a glibc newer than 2.35.
