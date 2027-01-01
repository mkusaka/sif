#!/usr/bin/env bash
# Translate fzf and its Go tests to Rust with go2rust, as a local reference.
#
# The output links go2rust's GPL-3.0 runtime. It goes to ./bootstrap, which is
# ignored by git, and must not be committed. See docs/porting.md.
#
# Needs: git, go, cargo, perl, and the Boehm collector (bdw-gc / libgc-dev, pkg-config).
set -euo pipefail

FZF_COMMIT=f344eab223f217f3ab2bad8005c4eedb19a96634
GO2RUST_COMMIT=eb74b727a4908fa9a8eadcdfade913ec719d3f6a
export GOTOOLCHAIN=go1.27.0

root=$(cd "$(dirname "$0")/.." && pwd)
work=$root/bootstrap
mkdir -p "$work"

fetch() { # url commit directory
  if [[ ! -d $3/.git ]]; then
    git init -q "$3"
    git -C "$3" remote add origin "$1"
  fi
  git -C "$3" fetch -q --depth 1 origin "$2"
  git -C "$3" checkout -q --force "$2"
}

fetch https://github.com/junegunn/fzf "$FZF_COMMIT" "$work/fzf" &
fetch https://github.com/tylerlaprade/go2rust "$GO2RUST_COMMIT" "$work/go2rust" &
wait

(cd "$work/go2rust" && go build -o ../go2rust-bin ./cmd/go2rust)

# go2rust has no assembly: use fzf's portable byte scanners on every target.
algo=$work/fzf/src/algo
rm -f "$algo"/indexbyte2_{arm64,amd64}.{go,s}
sed '/^\/\/go:build/d' "$algo/indexbyte2_other.go" > "$algo/indexbyte2_portable.go"
rm "$algo/indexbyte2_other.go"

"$work/go2rust-bin" -force -targets darwin/arm64,linux/amd64,linux/arm64 "$work/fzf" "$work/out"

cd "$work/out"

# fzf has a Go package in src/, which Cargo would take for the root crate's library.
perl -pi -e 's/^autobins = false$/autobins = false\nautolib = false/' Cargo.toml

# The runtime lacks the Darwin trampolines that golang.org/x/sys/unix declares in assembly.
cat >> vendor/go/gort/src/native/mod.rs <<'RUST'

#[cfg(target_os = "macos")]
pub mod golang_org_x_sys_unix {
    pub use super::syscall_darwin::{
        rawSyscall as syscall_rawSyscall, syscall as syscall_syscall, syscall6 as syscall_syscall6,
    };
}
RUST
grep -rl --include='*.rs' 'trampoline_addr() -> Ptr<gort::Uintptr>' vendor | while read -r file; do
  perl -0pi -e 's/(pub fn (?:libc_)?(\w+)_trampoline_addr\(\) -> Ptr<gort::Uintptr> \{[^}]*?get_or_init\(\|\| )Ptr::<gort::Uintptr>::new_zero\(\)\)/$1\{ unsafe extern "C" { fn $2(); } let p = Ptr::<gort::Uintptr>::new_zero(); p.store(gort::Uintptr($2 as *const () as usize)); p })/sg' "$file"
done

echo "Translated. Build with: cd bootstrap/out && cargo build --release"
echo "Run the translated Go tests with: cargo test --release"
