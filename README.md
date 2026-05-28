# obsvm

`obsvm` is a small Rust CLI for managing downloaded Obsidian `obsidian-*.asar`
builds and Linux `.AppImage` installer versions.

It stores downloaded builds in `~/.local/share/obsvm`, stores configured install
targets in `~/.config/obsvm/config.toml`, and switches versions by copying a
cataloged `.asar` over the active `obsidian-*.asar` file in each target folder.
AppImages are cataloged separately and the active AppImage controls the managed
`obsidian` command.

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
obsvm targets add linux ~/.config/obsidian
obsvm targets add windows-wsl /mnt/c/Users/<user>/AppData/Roaming/obsidian
```

Each target folder must contain exactly one `obsidian-*.asar` file. Existing
configs that point directly at an `.asar` file are still supported only when the
configured filename already matches the version being switched to.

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

Install and activate an AppImage installer independently from the `.asar` build:

```sh
obsvm appimage install ~/Downloads/Obsidian-1.8.10.AppImage --alias stable-installer
obsvm appimage install v1.12.7
obsvm appimage install 'https://discord.com/api/download/Obsidian-1.12.7.AppImage'
obsvm appimage use stable-installer
```

AppImage release tags and release page URLs also resolve from
`obsidianmd/obsidian-releases`; the release must contain exactly one `.AppImage`
asset. The active AppImage is linked through `~/.local/share/obsvm/current` and
registered as `~/.local/bin/obsidian`. If that command already exists and is not
managed by `obsvm`, activation fails instead of overwriting it.

List and inspect builds:

```sh
obsvm list
obsvm info latest
obsvm current --target linux
obsvm check
obsvm appimage list
obsvm appimage current
obsvm appimage info stable-installer
```

Switch one or all configured targets:

```sh
obsvm switch latest --target linux
obsvm switch 1.8.10-build.2 --all-targets
```

Manage aliases:

```sh
obsvm alias list
obsvm alias set 1.8.10-build.2 latest
obsvm alias clear latest
```

Remove stored builds and clean up unreferenced files:

```sh
obsvm remove 1.8.10-build.1
obsvm remove latest --keep-file
obsvm remove latest --force
obsvm prune --dry-run
obsvm prune
obsvm appimage remove stable-installer
obsvm appimage prune --dry-run
```

`remove` deletes the catalog entry and its stored `.asar` file by default. It
refuses to remove a build that is currently active at a configured target unless
`--force` is passed. `targets remove` only removes an install target; it does not
delete a cataloged build.
`appimage remove` follows the same pattern for the active AppImage and requires
`--force` before removing it.

## Duplicate versions

Version numbers are not treated as unique. Every distinct file is identified by
its SHA-256 hash and receives a sequence ID such as `1.8.10-build.1`,
`1.8.10-build.2`, or `unknown-build.1`.

If the active Obsidian `.asar` in a target folder is not already cataloged,
`obsvm switch` preserves it in the catalog before replacing it.
Switched builds are written as `obsidian-VERSION.asar`, using the cataloged
version of the selected build. Builds with an unknown version are not switched
to folder targets because there is no accurate versioned filename to use.
If an active AppImage exists and the selected `.asar` version is older than the
AppImage version, `obsvm switch` prints a warning but still switches. The
`.AppImage` determines the Electron/installer version; the `.asar` determines
the Obsidian app version.

When run interactively, `obsvm install` asks for the version, defaulting to the
version inferred from the filename or GitHub release tag. GitHub release
installs automatically use that version as the alias unless `--alias` is passed.
After an install, `obsvm` asks whether to switch the configured target
immediately. If multiple targets are configured, it asks whether to switch all
of them.

Downloads are streamed to disk with a 512 MiB compressed limit. Cataloged
`.asar` files are capped at 1 GiB after decompression, and cataloged AppImages
are capped at 512 MiB.

For testing or portable use, set `OBSVM_HOME` to keep catalog, config, and builds
under a single directory.
