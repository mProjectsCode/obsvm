# obsvm

`obsvm` is a small Rust CLI for managing downloaded Obsidian `obsidian-*.asar`
builds.

It stores downloaded builds in `~/.local/share/obsvm`, stores configured install
targets in `~/.config/obsvm/config.toml`, and switches versions by copying a
cataloged `.asar` over the active Obsidian `.asar` path.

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

Add one or more install targets:

```sh
obsvm targets add linux ~/.config/obsidian/obsidian-1.xx.xx.asar
obsvm targets add windows-wsl /mnt/c/Users/<user>/AppData/Roaming/obsidian/obsidian-1.xx.xx.asar
```

Install a build from a local file, direct asset URL, Obsidian release tag, or
Obsidian release page URL:

```sh
obsvm install ~/Downloads/obsidian-1.8.10.asar.gz --alias latest
obsvm install 'https://example.com/obsidian-1.8.10.asar.gz'
obsvm install v1.12.7
obsvm install 'https://github.com/obsidianmd/obsidian-releases/releases/tag/v1.12.7'
```

Release tags and release page URLs are resolved from
`obsidianmd/obsidian-releases`; the release must contain exactly one `.asar` or
`.asar.gz` asset. Bare versions such as `1.12.7` are treated as `v1.12.7`.

List and inspect builds:

```sh
obsvm list
obsvm info latest
obsvm current --target linux
obsvm check
```

Switch one or all configured targets:

```sh
obsvm switch latest --target linux
obsvm switch 1.8.10-alpha.2 --all-targets
```

Manage aliases:

```sh
obsvm alias list
obsvm alias set 1.8.10-alpha.2 latest
obsvm alias clear latest
```

Remove stored builds and clean up unreferenced files:

```sh
obsvm remove 1.8.10-alpha.1
obsvm remove latest --keep-file
obsvm remove latest --force
obsvm prune --dry-run
obsvm prune
```

`remove` deletes the catalog entry and its stored `.asar` file by default. It
refuses to remove a build that is currently active at a configured target unless
`--force` is passed. `targets remove` only removes an install target; it does not
delete a cataloged build.

## Duplicate versions

Version numbers are not treated as unique. Every distinct file is identified by
its SHA-256 hash and receives a sequence ID such as `1.8.10-alpha.1`,
`1.8.10-alpha.2`, or `unknown-alpha.1`.

If the active Obsidian `.asar` at a target path is not already cataloged,
`obsvm switch` preserves it in the catalog before replacing it.

When run interactively after an install, `obsvm` asks whether to switch the
configured target immediately. If multiple targets are configured, it asks
whether to switch all of them.

Downloads are streamed to disk with a 512 MiB compressed limit, and cataloged
`.asar` files are capped at 1 GiB after decompression.

For testing or portable use, set `OBSVM_HOME` to keep catalog, config, and builds
under a single directory.
