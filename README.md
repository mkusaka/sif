# sif

`sif` is a native Rust port of [fzf](https://github.com/junegunn/fzf), the
command-line fuzzy finder. Pipe in candidates, narrow the list interactively,
and send the selection to stdout. With no pipe, sif can walk the current
directory. It also supports non-interactive filtering, previews, reloads,
key bindings, and tmux and Zellij popups.

```sh
printf '%s\n' apple banana cherry | sif --prompt='fruit> '
find . -type f | sif --filter readme
```

## Install

With [Homebrew](https://brew.sh) on macOS or Linux:

```sh
brew install mkusaka/tap/sif
```

The [releases](https://github.com/mkusaka/sif/releases) have the same binaries for
Apple Silicon, Intel Macs, and x86-64 and Arm Linux. The Linux binaries are static and
run on any distribution, including Alpine.

## Build and install from source

Use Rust 1.96 or later on macOS or Linux. The build does not require Go.
From the checkout:

```sh
cargo build --release --locked
./target/release/sif --help
cargo install --path crates/sif --locked --root "$HOME/.local"
```

The last command is optional. Put `$HOME/.local/bin` on `PATH` to use the
installed binary, or keep invoking the build by path. `sif --man` shows the
bundled fzf manual; `sif --help` lists the options.

## Compatibility with fzf

sif targets the command line and terminal behavior of fzf 0.77 (v0.77.0-4, commit
`f344eab2`; see the [porting guide](docs/porting.md)). `sif --version` prints the
version of sif instead, so a script or editor plugin that requires a minimum fzf
version can reject sif when it is installed under the name `fzf`. It uses fzf's environment
variable names, not `SIF_*`: `FZF_DEFAULT_COMMAND` supplies candidates on a
TTY, `FZF_DEFAULT_OPTS_FILE` and `FZF_DEFAULT_OPTS` set defaults, and
`FZF_API_KEY` configures the optional HTTP listener. Child commands see the
usual `FZF_*` state variables. The bundled shell scripts also honor their fzf
settings, such as `FZF_CTRL_T_OPTS`, `FZF_CTRL_R_OPTS` and `FZF_ALT_C_OPTS`.

`sif --bash`, `--zsh`, `--fish`, and `--nushell` emit the corresponding bindings
and completion scripts. These scripts still invoke a program named `fzf`.
If you want sif to handle those invocations, put a **private** directory on
`PATH` containing a symlink named `fzf` to `sif`. For example, from the checkout:

```sh
mkdir -p target/sif-path
ln -s "$PWD/target/release/sif" target/sif-path/fzf
export PATH="$PWD/target/sif-path:$PWD/target/release:$PATH"
eval "$(sif --bash)" # use --zsh in Zsh; in Fish, use `sif --fish | source`
```

For Nushell, save `sif --nushell` to a file and source that file from your
configuration. The legacy `fzf-tmux` shell wrapper is not installed by sif.
Use the native `--tmux` option, or supply that wrapper separately if your
integration uses `FZF_TMUX` or `FZF_TMUX_OPTS`.

sif uses fzf's light renderer model, not tcell. Windows is not supported.
Terminal timing and some OS-dependent diagnostics can differ from the Go
binary; see the [porting guide](docs/porting.md) for the boundaries and tests.

## License and credits

MIT; see [LICENSE](LICENSE). sif is derived from fzf by Junegunn Choi and
contributors; see [LICENSE-fzf](LICENSE-fzf). Unicode segmentation and widths
derive from [uniseg](https://github.com/rivo/uniseg), and shell option parsing
from [go-shellwords](https://github.com/junegunn/go-shellwords), both MIT.
