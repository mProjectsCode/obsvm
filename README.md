# obsvm

`obsvm` is a small Rust CLI for managing downloaded Obsidian `obsidian-*.asar`
builds and Linux AppImage installers.

By default it stores catalogs and files under `~/.local/share/obsvm`, keeps
targets in `~/.config/obsvm/config.toml`, and switches versions by copying a
cataloged `.asar` into each target folder. Installers are cataloged separately,
and the active installer is linked as `~/.local/bin/obsidian`.

## Notice

Vibe coded, so use at your own risk.

## Installation

Requirements:

- Rust and Cargo, installed from <https://rustup.rs/> or your system package
  manager.

From the repository checkout, run:

```sh
./scripts/install.sh
```

The installer builds the release binary and copies it to `~/.local/bin/obsvm`.
If `~/.local/bin` is not on your `PATH`, add it to your shell profile:

```sh
export PATH="$HOME/.local/bin:$PATH"
```

To install somewhere else:

```sh
OBSVM_INSTALL_PREFIX=/usr/local ./scripts/install.sh
```

You can also set `OBSVM_INSTALL_BIN_DIR` to choose the exact destination
directory. Verify the install with:

```sh
obsvm --help
```

## Basic usage

Add one or more install targets (each target is a folder containing exactly one
`obsidian-*.asar` file):

```sh
obsvm target add linux ~/.config/obsidian
obsvm target add windows-wsl /mnt/c/Users/<user>/AppData/Roaming/obsidian
```

Each target path must be a folder containing exactly one `obsidian-*.asar` file.

Add a build from a local file, direct URL, Obsidian release tag, or release page
URL (tags and URLs resolve from `obsidianmd/obsidian-releases`):

```sh
obsvm build add ~/Downloads/obsidian-1.8.10.asar.gz --alias latest
obsvm build add 'https://example.com/obsidian-1.8.10.asar.gz'
obsvm build add v1.12.7
obsvm build add 'https://github.com/obsidianmd/obsidian-releases/releases/tag/v1.12.7'
obsvm build add v1.12.8 --use --target linux
```

Install and activate an installer independently from the `.asar` build:

```sh
obsvm installer add ~/Downloads/Obsidian-1.8.10.AppImage --alias stable-installer
obsvm installer add v1.12.7
obsvm installer use stable-installer
obsvm installer add v1.12.8 --use
```

Installer tags and release page URLs also resolve from
`obsidianmd/obsidian-releases`. If a release has multiple `.AppImage` assets,
`obsvm` selects the one matching the host CPU architecture. If the `obsidian`
command already exists and is not managed by `obsvm`, activation fails instead
of overwriting it.

List and inspect state:

```sh
obsvm status
obsvm build list
obsvm build info latest
obsvm target current linux
obsvm doctor
obsvm installer list
obsvm installer current
obsvm installer info stable-installer
obsvm target list
```

Switch one or all configured targets:

```sh
obsvm build use latest --target linux
obsvm build use 1.8.10-build.2 --all
```

Manage aliases:

```sh
obsvm build alias list
obsvm build alias set 1.8.10-build.2 latest
obsvm build alias remove latest
obsvm installer alias list
obsvm installer alias set 1.8.10-installer.1 stable-installer
obsvm installer alias remove stable-installer
```

Remove stored builds and clean up unreferenced files:

```sh
obsvm build delete 1.8.10-build.1
obsvm build delete latest --keep-store
obsvm build delete latest --force
obsvm build prune --dry-run
obsvm build prune
obsvm installer delete stable-installer
obsvm installer prune --dry-run
```

`build delete` removes the catalog entry and stored `.asar` by default, and it
refuses to remove a build that is active at a target unless `--force` is used. 
`installer delete` works the same way for installers. `target remove` only removes
the target configuration.

## Notes

Version numbers are not unique; builds/installers are identified by SHA-256 and
get IDs like `1.8.10-build.1` or `1.8.10-installer.1`. If the active `.asar` in a
target is not in the catalog, `obsvm build use` preserves it first.

Interactive `build add` prompts for the version and offers to switch targets.
Use `--use` to activate immediately without prompts. Downloads are limited to
512 MiB compressed, cataloged `.asar` files to 1 GiB, and cataloged installers
to 512 MiB.

Set `OBSVM_HOME` to keep catalog, config, and storage under a single directory.
